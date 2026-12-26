#[cfg_attr(test, allow(dead_code))]
mod drm;

use self::drm::DrmProvider;
#[cfg(feature = "mock")]
use self::drm::mock::MockDrmProvider;
use self::drm::{i915::I915DrmProvider, xe::XeDrmProvider};
use super::{CommonControllerInfo, GpuController};
use crate::{
    bindings::intel::IntelDrm,
    server::gpu_controller::common::fdinfo::{self, DrmUtilMap},
};
use amdgpu_sysfs::{gpu_handle::power_profile_mode::PowerProfileModesTable, hw_mon::Temperature};
use anyhow::{Context, Error, anyhow, bail, ensure};
use futures::future::LocalBoxFuture;
use indexmap::IndexMap;
use lact_schema::TemperatureKey;
use lact_schema::{
    ClocksInfo, ClocksTable, ClockspeedStats, DeviceApiInfo, DeviceFlag, DeviceInfo, DeviceStats,
    DeviceType, DrmInfo, FanControlMode, FanStats, IntelClocksTable, LinkInfo, PowerState,
    PowerStates, PowerStats, ProcessList, ProcessUtilizationType, TemperatureEntry, VoltageStats,
    VramStats, config::GpuConfig,
};
use lact_schema::{FanCurveMap, config::FanCurve};
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap},
    fmt::{self, Display},
    fs,
    io::{BufRead, BufReader, ErrorKind},
    path::{Path, PathBuf},
    str::FromStr,
    time::Instant,
};
use tracing::{debug, error, info, trace, warn};

const DRM_VRAM_KEYS: &[&str] = &["drm-total-vram0", "drm-total-local0", "drm-total-system0"];
const DRM_ENGINES: &[(&str, ProcessUtilizationType)] = &[
    ("render", ProcessUtilizationType::Graphics),
    ("compute", ProcessUtilizationType::Compute),
    ("video", ProcessUtilizationType::Decode),
];
const FALLBACK_MAX_POWER_CAP: f64 = 400.0;
const POWER_CAP_NAMES: &[&str] = &["power1_cap", "power2_cap", "power1_max", "power2_max"];
const MAX_POWER_CAP_NAMES: &[&str] = &[
    "power1_rated_max",
    "power2_rated_max",
    "power1_crit",
    "power2_crit",
];
const PRIMARY_TEMP_LABELS: &[&str] = &["gpu", "pkg", "vram"];

#[derive(Clone, Copy)]
enum DriverType {
    I915,
    Xe,
}

pub struct IntelGpuController {
    driver_type: DriverType,
    common: CommonControllerInfo,
    tile_gts: Vec<PathBuf>,
    hwmon_path: Option<PathBuf>,
    drm: Box<dyn DrmProvider>,
    last_drm_util: RefCell<Option<DrmUtilMap>>,
    last_gpu_busy: Cell<Option<(Instant, u64)>>,
    #[allow(dead_code)]
    last_energy_value: Cell<Option<(Instant, u64)>>,
    initial_power_cap: Option<f64>,
}

impl IntelGpuController {
    pub fn new(common: CommonControllerInfo, drm: &'static IntelDrm) -> anyhow::Result<Self> {
        let driver_type = match common.driver.as_str() {
            "xe" => DriverType::Xe,
            "i915" => DriverType::I915,
            _ => unreachable!(),
        };

        let mut tile_gts = vec![];

        for entry in fs::read_dir(&common.sysfs_path)
            .into_iter()
            .flatten()
            .flatten()
        {
            if let Some(name) = entry.file_name().to_str()
                && name.starts_with("tile")
            {
                for gt_entry in fs::read_dir(entry.path()).into_iter().flatten().flatten() {
                    if let Some(gt_name) = gt_entry.file_name().to_str()
                        && gt_name.starts_with("gt")
                    {
                        let gt_path = gt_entry
                            .path()
                            .strip_prefix(&common.sysfs_path)
                            .unwrap()
                            .to_owned();
                        debug!("initialized GT at '{}'", gt_path.display());
                        tile_gts.push(gt_path);
                    }
                }
            }
        }

        if !tile_gts.is_empty() {
            info!(
                "initialized {} gt at '{}'",
                tile_gts.len(),
                common.sysfs_path.display()
            );
            tile_gts.sort();
        }

        #[allow(unused_labels)]
        let drm: Box<dyn DrmProvider> = 'drm: {
            #[cfg(feature = "mock")]
            if let Some(mock) = MockDrmProvider::new(&common.sysfs_path) {
                break 'drm Box::new(mock) as Box<dyn DrmProvider>;
            }

            let drm_fd = common
                .open_drm_render()
                .context("Could not open DRM file")?;

            match driver_type {
                DriverType::I915 => Box::new(I915DrmProvider::new(drm, drm_fd)),
                DriverType::Xe => Box::new(XeDrmProvider::new(drm_fd)),
            }
        };

        let hwmon_path = fs::read_dir(common.sysfs_path.join("hwmon"))
            .ok()
            .and_then(|mut read_dir| read_dir.next())
            .and_then(Result::ok)
            .map(|entry| entry.path());
        debug!("Initialized hwmon: {hwmon_path:?}");

        let mut controller = Self {
            common,
            driver_type,
            tile_gts,
            hwmon_path,
            drm,
            last_drm_util: RefCell::new(None),
            last_gpu_busy: Cell::new(None),
            last_energy_value: Cell::new(None),
            initial_power_cap: None,
        };

        let stats = controller.get_stats(None);
        controller.initial_power_cap = stats.power.cap_current.filter(|cap| *cap != 0.0);

        Ok(controller)
    }

    #[allow(clippy::unused_self)]
    fn debugfs_path(&self) -> PathBuf {
        #[cfg(test)]
        return PathBuf::from("/dev/null");

        #[cfg(not(test))]
        Path::new("/sys/kernel/debug/dri").join(&self.common.pci_slot_name)
    }

    fn first_tile_gt(&self) -> Option<&Path> {
        self.tile_gts.first().map(PathBuf::as_ref)
    }

    fn read_file<T>(&self, path: impl AsRef<Path>) -> Option<T>
    where
        T: FromStr,
        T::Err: Display,
    {
        let file_path = if path.as_ref().is_absolute() {
            Cow::Borrowed(path.as_ref())
        } else {
            Cow::Owned(self.common.sysfs_path.join(path))
        };

        trace!("reading file from '{}'", file_path.display());

        match fs::read_to_string(&file_path) {
            Ok(contents) => match contents.trim().parse() {
                Ok(value) => return Some(value),
                Err(err) => {
                    error!(
                        "could not parse value from '{}': {err}",
                        file_path.display()
                    );
                }
            },

            Err(err) if err.kind() != ErrorKind::NotFound => {
                error!("could not read file at '{}': {err}", file_path.display());
            }
            Err(_) => {}
        }
        None
    }

    fn write_file(&self, path: impl AsRef<Path>, contents: &str) -> anyhow::Result<()> {
        let file_path = if path.as_ref().is_absolute() {
            Cow::Borrowed(path.as_ref())
        } else {
            Cow::Owned(self.common.sysfs_path.join(path))
        };

        if file_path.exists() {
            fs::write(&file_path, contents)
                .with_context(|| format!("Could not write to '{}'", file_path.display()))?;
            Ok(())
        } else {
            Err(anyhow!("File '{}' does not exist", file_path.display()))
        }
    }

    fn read_hwmon_files<T>(
        &self,
        file_prefix: &str,
        file_suffix: &str,
    ) -> impl Iterator<Item = (T, PathBuf)> + '_
    where
        T: FromStr,
        T::Err: Display,
    {
        let mut files = Vec::with_capacity(1);
        self.hwmon_path
            .as_ref()
            .and_then(|hwmon_path| {
                let entries = fs::read_dir(hwmon_path).ok()?;
                for entry in entries.flatten() {
                    if let Some(name) = entry.file_name().to_str()
                        && let Some(_infix) = name
                            .strip_prefix(file_prefix)
                            .and_then(|name| name.strip_suffix(file_suffix))
                    // && !infix.contains('_')
                    {
                        files.push(entry.path());
                    }
                }
                files.sort_unstable();

                Some(files.into_iter().filter_map(|path| {
                    let contents = self.read_file(&path)?;
                    Some((contents, path))
                }))
            })
            .into_iter()
            .flatten()
    }

    fn match_hwmon_files<'a>(
        &'a self,
        possible_names: &'a [&str],
    ) -> impl Iterator<Item = PathBuf> + 'a {
        self.hwmon_path
            .iter()
            .flat_map(|hwmon| possible_names.iter().map(|file| hwmon.join(file)))
            .filter(|path| path.exists())
    }

    fn read_hwmon_file(&self, possible_names: &[&str], filter_zero: bool) -> Option<u64> {
        self.match_hwmon_files(possible_names)
            .filter_map(|path| self.read_file::<u64>(path))
            .find(|value| !filter_zero || *value != 0)
    }

    fn write_hwmon_file(&self, possible_names: &[&str], contents: &str) -> anyhow::Result<()> {
        let path = self
            .match_hwmon_files(possible_names)
            .next()
            .context("Cap file not found")?;

        debug!("writing value '{contents}' to '{}'", path.display());

        self.write_file(path, contents)
    }

    // copied from read_hwmon_files
    fn count_hwmon_files(&self, prefix: &str, suffix: &str) -> u32 {
        let mut files: u32 = 0;
        self.hwmon_path.as_ref().and_then(|hwmon_path| {
            let entries = fs::read_dir(hwmon_path).ok()?;
            for entry in entries.flatten() {
                if let Some(name) = entry.file_name().to_str()
                    && name.starts_with(prefix)
                    && name.ends_with(suffix)
                {
                    files += 1;
                }
            }
            Some(hwmon_path)
        });
        files
    }

    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        clippy::cast_possible_truncation
    )]
    fn get_busy_percent(&self) -> Option<u8> {
        let path = self.debugfs_path().join("gt0/rps_boost");
        let file = fs::File::open(path).ok()?;
        let mut lines = BufReader::new(file).lines();

        while let Some(Ok(line)) = lines.next() {
            if let Some(contents) = line.strip_prefix("GPU busy?") {
                let raw_value = contents
                    .split_ascii_whitespace()
                    .last()?
                    .strip_suffix("ms")?;
                let gpu_busy: u64 = raw_value.parse().ok()?;
                let timestamp = Instant::now();

                if let Some((last_timestamp, last_gpu_busy)) =
                    self.last_gpu_busy.replace(Some((timestamp, gpu_busy)))
                {
                    let time_delta = timestamp - last_timestamp;
                    let gpu_busy_delta = gpu_busy - last_gpu_busy;

                    let percentage =
                        (gpu_busy_delta as f64 / time_delta.as_millis() as f64) * 100.0;
                    return Some(percentage as u8);
                }
            }
        }

        None
    }

    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    fn get_power_usage(&self) -> Option<f64> {
        // Use first non-zero energy reading
        let energy = self.read_hwmon_file(&["energy1_input", "energy2_input"], true)?;
        let timestamp = Instant::now();

        #[cfg(not(test))]
        let last_value = self.last_energy_value.replace(Some((timestamp, energy)));
        #[cfg(test)]
        let last_value: Option<(Instant, u64)> = None;

        match last_value {
            Some((last_timestamp, last_energy)) => {
                let time_delta = timestamp - last_timestamp;
                let energy_delta = energy - last_energy;

                energy_delta
                    .checked_div(time_delta.as_millis() as u64)
                    .map(|value| value / 1000)
                    .map(|value| value as f64)
            }
            None => None,
        }
    }

    fn get_temperatures(&self) -> IndexMap<TemperatureKey, TemperatureEntry> {
        self.read_hwmon_files::<f32>("temp", "_input")
            .map(|(temp, file)| {
                let mut key: Option<String> = None;
                if let Some(filename) = file.to_str()
                    && let Some(base_filename) = filename.strip_suffix("_input")
                {
                    let label_filename = format!("{base_filename}_label");

                    if let Some(label) = self.read_file(&label_filename) {
                        key = Some(label);
                    }
                }

                let value = Temperature {
                    current: Some(temp / 1000.0),
                    crit: None,
                    crit_hyst: None,
                };
                let entry = TemperatureEntry {
                    value,
                    primary: key
                        .as_deref()
                        .is_none_or(|key| PRIMARY_TEMP_LABELS.contains(&key)),
                    display_only: true,
                };
                let key = match key {
                    Some(value) => TemperatureKey::Other(value),
                    None => TemperatureKey::Edge,
                };
                (key, entry)
            })
            .collect()
    }

    fn read_freq(&self, freq: FrequencyType) -> Option<u64> {
        self.freq_path(freq).and_then(|path| self.read_file(&path))
    }

    fn write_freq(&self, freq: FrequencyType, value: i32) -> anyhow::Result<()> {
        let path = self.freq_path(freq).context("Frequency info not found")?;
        self.write_file(path, &value.to_string())
            .context("Could not write frequency")?;
        Ok(())
    }

    fn freq_path(&self, freq: FrequencyType) -> Option<PathBuf> {
        let path = &self.common.sysfs_path;

        match self.driver_type {
            DriverType::I915 => {
                let card_path = path.parent().expect("Device has no parent path");

                let infix = match freq {
                    FrequencyType::Cur => "cur",
                    FrequencyType::Act => "act",
                    FrequencyType::Boost => "boost",
                    FrequencyType::Min => "min",
                    FrequencyType::Max => "max",
                    FrequencyType::Rp0 => "RP0",
                    FrequencyType::Rpe => "RP1",
                    FrequencyType::Rpn => "RPn",
                };
                Some(card_path.join(format!("gt_{infix}_freq_mhz")))
            }
            DriverType::Xe => match self.first_tile_gt() {
                Some(gt_path) => {
                    let prefix = match freq {
                        FrequencyType::Cur => "cur",
                        FrequencyType::Act => "act",
                        FrequencyType::Boost => return None,
                        FrequencyType::Min => "min",
                        FrequencyType::Max => "max",
                        FrequencyType::Rp0 => "rp0",
                        FrequencyType::Rpe => "rpe",
                        FrequencyType::Rpn => "rpn",
                    };
                    Some(gt_path.join("freq0").join(format!("{prefix}_freq")))
                }
                None => None,
            },
        }
    }

    fn get_throttle_info(&self) -> Option<BTreeMap<String, Vec<String>>> {
        let mut reasons = BTreeMap::new();

        match self.driver_type {
            DriverType::I915 => {
                let card_path = self
                    .common
                    .sysfs_path
                    .parent()
                    .expect("Device has no parent path");
                let gt_path = card_path.join("gt").join("gt0");
                let gt_files = fs::read_dir(gt_path).ok()?;
                for file in gt_files.flatten() {
                    if let Some(name) = file.file_name().to_str()
                        && let Some(reason) = name.strip_prefix("throttle_reason_")
                    {
                        if reason == "status" {
                            continue;
                        }

                        if let Some(value) = self.read_file::<i32>(file.path())
                            && value != 0
                        {
                            reasons.insert(reason.to_owned(), vec![]);
                        }
                    }
                }
            }
            DriverType::Xe => {
                if let Some(tile) = self.first_tile_gt() {
                    let path = self.common.sysfs_path.join(tile).join("freq0/throttle");

                    let throttle_files = fs::read_dir(path).ok()?;
                    for file in throttle_files.flatten() {
                        if let Some(name) = file.file_name().to_str()
                            && let Some(reason) = name.strip_prefix("reason_")
                            && let Some(value) = self.read_file::<i32>(file.path())
                            && value != 0
                        {
                            reasons.insert(reason.to_owned(), vec![]);
                        }
                    }
                }
            }
        }
        Some(reasons)
    }

    #[allow(clippy::cast_precision_loss)]
    fn get_power_cap(&self) -> Option<f64> {
        self.read_hwmon_file(POWER_CAP_NAMES, true)
            .map(|value| value / 1_000_000)
            .map(|value| value as f64)
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn set_power_cap(&self, cap: f64) -> anyhow::Result<()> {
        self.write_hwmon_file(POWER_CAP_NAMES, &((cap * 1_000_000.0) as u64).to_string())
    }

    #[allow(clippy::cast_precision_loss)]
    fn get_power_cap_max(&self) -> Option<f64> {
        self.read_hwmon_file(MAX_POWER_CAP_NAMES, true)
            .map(|cap| cap / 1_000_000)
            .map(|value| value as f64)
            .or_else(|| self.get_power_cap().map(|_| FALLBACK_MAX_POWER_CAP))
    }

    fn has_fan_control(&self) -> bool {
        self.match_hwmon_files(&["pwm1"]).next().is_some()
    }

    #[allow(clippy::cast_possible_truncation)]
    fn get_hwmon_controllable_points_amount(&self) -> u8 {
        self.count_hwmon_files("pwm1_", "_pwm") as u8
    }

    // if we need the exact fan curve in the future
    /* fn get_hwmon_fan_curve(&self) -> Option<FanCurveMap> {
        let points: Vec<(i32, f32)> = self.get_hwmon_fan_curve_points()?;
        Some(points.into_iter().collect())
    } */

    fn get_hwmon_fan_curve_points(&self) -> Option<Vec<(i32, f32)>> {
        let amount: u8 = self.get_hwmon_controllable_points_amount();

        if amount == 0 {
            return None;
        }

        let mut points: Vec<(i32, f32)> = Vec::new();

        for point in 1..=amount {
            let pwm_file: String = format!("pwm1_auto_point{point}_pwm");
            let temp_file: String = format!("pwm1_auto_point{point}_temp");

            #[allow(clippy::cast_precision_loss)]
            let pwm: f32 = self
                .read_hwmon_file(&[&*pwm_file], false)
                .map(|value: u64| value as f32)
                .context("Could not read the curve")
                .unwrap();

            #[allow(clippy::cast_possible_truncation)]
            let temp: i32 = self
                .read_hwmon_file(&[&*temp_file], false)
                .map(|value: u64| value as i32)
                .context("Could not read the curve")
                .unwrap();

            points.push((temp / 1000, pwm / 255.0));
        }

        Some(points)
    }

    fn get_truncated_hwmon_fan_curve(&self, gpu_config: Option<&GpuConfig>) -> Option<FanCurveMap> {
        let mut points: Vec<(i32, f32)> = self.get_hwmon_fan_curve_points()?;
        points = truncate_effective_curve(points, gpu_config);
        Some(points.into_iter().collect())
    }

    #[allow(clippy::cast_precision_loss)]
    fn get_hwmon_fan_static_speed(&self) -> Option<f32> {
        self.read_hwmon_file(&["pwm1"], false)
            .map(|speed: u64| speed as f32 / 255.0)
    }

    fn get_hwmon_fan_control_mode(&self, gpu_config: Option<&GpuConfig>) -> Option<FanControlMode> {
        let mode: u64 = self.read_hwmon_file(&["pwm1_enable"], false)?;
        match mode {
            0 => Some(FanControlMode::Static),
            1 => {
                let curve: Option<FanCurveMap> = self.get_truncated_hwmon_fan_curve(gpu_config);
                if curve?.len() == 1 {
                    return Some(FanControlMode::Static);
                }
                Some(FanControlMode::Curve)
            }
            _ => None,
        }
    }

    #[allow(clippy::cast_possible_truncation)]
    fn get_hwmon_fans_amount(&self) -> u8 {
        self.count_hwmon_files("fan", "_input") as u8
    }

    #[allow(clippy::cast_possible_truncation)]
    fn apply_fan_curve(&self, curve: &FanCurve) -> Result<(), Error> {
        ensure!(
            self.has_fan_control(),
            "Tried to control the fan curve when there is no fan control"
        );

        self.is_valid_fan_curve(curve)?;

        let fans: u8 = self.get_hwmon_fans_amount();

        for fan_index in 1..=fans {
            let pwm_enable = format!("pwm{fan_index}_enable");
            self.write_hwmon_file(&[&pwm_enable], "1")
                .context("Could not enable manual fan control")?;
        }

        for (point, (temperature, speed)) in curve.0.iter().enumerate() {
            self.set_hwmon_fan_curve_point((point + 1) as u8, *temperature, *speed, fans)?;
        }

        let last_point: Option<(&i32, &f32)> = curve.0.iter().last();

        if let Some(last_point) = last_point
            && curve.0.len() < 2
        {
            // the xe driver needs at least 2 points
            self.set_hwmon_fan_curve_point(2, (*last_point.0) + 1, *last_point.1, fans)?;
            self.set_hwmon_fan_curve_point(3, 0, 0.0, fans)?;
        } else if (curve.0.len() as u8) < self.get_hwmon_controllable_points_amount() {
            // setting a point's speed and temperature to 0 disables all points after that
            self.set_hwmon_fan_curve_point((curve.0.len() + 1) as u8, 0, 0.0, fans)?;
        }

        Ok(())
    }

    /// A frontend method to set a fan curve point.
    /// The inputs are in the LACT form.
    ///
    /// The `point` is the point index;
    /// the `temperature` is the temperature to set, in degrees Celsius;
    /// the `speed` is a float from 0 to 1, where 1 mean full speed;
    /// the `fans` is for how many fans you want to apply the curve
    #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
    fn set_hwmon_fan_curve_point(
        &self,
        point: u8,
        temperature: i32,
        speed: f32,
        fans: u8,
    ) -> Result<(), Error> {
        if point < 1 {
            bail!("The point must be higher than 0");
        }
        if temperature < 0 {
            bail!("The temperature can not be negative");
        }
        if speed < 0.0 {
            bail!("The speed can not be negative");
        }

        let temp: u32 = (temperature * 1000) as u32;
        let pwm: u8 = (speed * 255.0) as u8;

        for fan_index in 1..=fans {
            debug!(
                "Writing speed {}, temperature {}, to fan index {}, curve point {}",
                pwm, temp, fan_index, point
            );

            self.write_hwmon_file(
                &[&format!("pwm{fan_index}_auto_point{point}_temp")],
                &temp.to_string(),
            )
            .context("Could not set the temperature for a point in the curve")?;
            self.write_hwmon_file(
                &[&format!("pwm{fan_index}_auto_point{point}_pwm")],
                &pwm.to_string(),
            )
            .context("Could not set the RPM for a point in the curve")?;
        }

        Ok(())
    }

    // if we need to set specific points in the future
    // #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
    // fn set_hwmon_fan_curve_point(
    //     &self,
    //     point: u8,
    //     temperature: i32,
    //     speed: f32,
    // ) -> Result<(), Error> {
    //     if point < 1 {
    //         bail!("The point must be higher than 0");
    //     }
    //     if temperature < 0 {
    //         bail!("The temperature can not be negative");
    //     }
    //     if speed < 0.0 {
    //         bail!("The speed can not be negative");
    //     }
    //
    //     let temp: u32 = (temperature * 1000) as u32;
    //     let pwm: u8 = (speed * 255.0) as u8;
    //
    //     let fans: u8 = self.get_hwmon_fans_amount();
    //
    //     for fan_index in 1..=fans {
    //         debug!(
    //             "Writing speed {}, temperature {}, to fan index {}, curve point {}",
    //             pwm, temp, fan_index, point
    //         );
    //
    //         self.write_hwmon_file(
    //             &[&format!("pwm{fan_index}_auto_point{point}_temp")],
    //             &temp.to_string(),
    //         )
    //         .context("Could not set the temperature for a point in the curve")?;
    //         self.write_hwmon_file(
    //             &[&format!("pwm{fan_index}_auto_point{point}_pwm")],
    //             &pwm.to_string(),
    //         )
    //         .context("Could not set the RPM for a point in the curve")?;
    //     }
    //
    //     Ok(())
    // }

    fn is_valid_fan_curve(&self, curve: &FanCurve) -> anyhow::Result<(), Error> {
        if curve.0.is_empty()
            || curve.0.len() > self.get_hwmon_controllable_points_amount() as usize
        {
            return Err(anyhow!(
                "The fan curve needs at least 1 point and up to {} points",
                self.get_hwmon_controllable_points_amount()
            ));
        }

        let mut highest_temperature: i32 = 0;
        let mut highest_speed: f32 = 0.0;

        for (temperature, speed) in &curve.0 {
            if *temperature >= highest_temperature {
                highest_temperature = *temperature;
            } else {
                return Err(anyhow!(
                    "The fan curve temperatures must be in increasing order"
                ));
            }

            if *speed >= highest_speed {
                highest_speed = *speed;
            } else {
                return Err(anyhow!("The fan curve speeds must be in increasing order"));
            }
        }

        Ok(())
    }

    #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
    fn set_fans_static_speed(&self, speed: f32) -> Result<(), anyhow::Error> {
        if !self.has_fan_control() {
            return Result::Err(anyhow!(
                "Tried to set the fans static speed when there is no fan control"
            ));
        }

        let pwm_value: u8 = (speed * 255.0) as u8;

        let fans: u8 = self.get_hwmon_fans_amount();

        for fan_index in 1..=fans {
            let pwm = format!("pwm{fan_index}");
            let pwm_enable = format!("pwm{fan_index}_enable");

            self.write_hwmon_file(&[&pwm_enable], "1")
                .context("Could not enable manual fan control")?; //if it is 0 or 2, you wont be able to control the RPM
            self.write_hwmon_file(&[&pwm], &pwm_value.to_string())
                .context("Could not set fan RPM")?;
        }

        Ok(())
    }

    #[allow(clippy::cast_possible_truncation)]
    fn get_hwmon_fan_max_speed(&self) -> Option<u32> {
        self.read_hwmon_file(&["fan1_max"], false)
            .map(|speed| speed as u32)
    }
}

impl GpuController for IntelGpuController {
    fn controller_type(&self) -> &'static str {
        "intel"
    }

    fn controller_info(&self) -> &CommonControllerInfo {
        &self.common
    }

    fn device_type(&self) -> DeviceType {
        if self.drm.get_vram_info().total > 0 {
            DeviceType::Dedicated
        } else {
            DeviceType::Integrated
        }
    }

    fn friendly_name(&self) -> Option<String> {
        self.common.pci_info.device_pci_info.model.clone()
    }

    fn get_info(
        &self,
        unique_vendor: bool,
        include_api_info: bool,
    ) -> LocalBoxFuture<'_, DeviceInfo> {
        Box::pin(async move {
            let api_info = if include_api_info {
                self.get_api_info(unique_vendor).await
            } else {
                DeviceApiInfo::default()
            };

            let drm_info = DrmInfo {
                intel: self.drm.get_intel_info(),
                vram_clock_ratio: 1.0,
                memory_info: Some(self.drm.get_vram_info().mem_info),
                ..Default::default()
            };

            let vram_info = self.drm.get_vram_info();

            let mut flags = vec![];

            if self.has_fan_control() {
                flags.push(DeviceFlag::ConfigurableFanControl);
            }

            DeviceInfo {
                pci_info: Some(self.common.pci_info.clone()),
                api_info,
                driver: self.common.driver.clone(),
                vbios_version: None,
                link_info: LinkInfo::default(),
                drm_info: Some(drm_info),
                vram_size: if vram_info.total == 0 {
                    None
                } else {
                    Some(vram_info.total)
                },
                flags,
            }
        })
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn apply_config<'a>(&'a self, config: &'a GpuConfig) -> LocalBoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async {
            if let Some(max_clock) = config.clocks_configuration.max_core_clock {
                if self.read_freq(FrequencyType::Max).is_some() {
                    self.write_freq(FrequencyType::Max, max_clock)
                        .context("Could not set max clock")?;
                } else {
                    error!(
                        "could not apply configured maximum frequency {max_clock}, no maximum frequency file is present"
                    );
                }
            }

            if let Some(min_clock) = config.clocks_configuration.min_core_clock {
                if self.read_freq(FrequencyType::Min).is_some() {
                    self.write_freq(FrequencyType::Min, min_clock)
                        .context("Could not set min clock")?;
                } else {
                    error!(
                        "could not apply configured minimum frequency {min_clock}, no minimum frequency file is present"
                    );
                }
            }

            if let Some(cap) = config.power_cap {
                if self.get_power_cap().is_some() {
                    if let Some(max_cap) = self.get_power_cap_max()
                        && cap > max_cap
                    {
                        bail!("Specified cap {cap} is greated than maximum allowed {max_cap}");
                    }

                    self.set_power_cap(cap).context("Could not set power cap")?;
                } else {
                    error!("could not apply power cap, no power limit functionality available");
                }
            } else if let Some(default_cap) = self.initial_power_cap
                && self.get_power_cap() != Some(default_cap)
            {
                self.set_power_cap(default_cap).with_context(|| {
                    format!("Failed to set power cap to default cap: {default_cap}")
                })?;
            }

            if config.fan_control_enabled {
                if !self.has_fan_control() {
                    bail!("Tried to control the fans when there is no available fan control");
                }

                if let Some(ref settings) = config.fan_control_settings {
                    match settings.mode {
                        lact_schema::FanControlMode::Static => {
                            self.set_fans_static_speed(
                                settings
                                    .static_speed
                                    .context("Static fan speed not provided")?,
                            )?;
                        }
                        lact_schema::FanControlMode::Curve => {
                            self.apply_fan_curve(
                                settings.curve.as_ref().context("Fan curve not provided")?,
                            )?;
                        }
                    }
                }
            } else if self.has_fan_control()
                && self.get_hwmon_fan_control_mode(Some(config)).is_some()
            {
                let fans: u8 = self.get_hwmon_fans_amount();

                for fan_index in 1..=fans {
                    let pwm_enable = format!("pwm{fan_index}_enable");
                    self.write_hwmon_file(&[&pwm_enable], "2")
                        .context("Could not enable firmware fan control")?;
                }
            }

            Ok(())
        })
    }

    fn get_stats(&self, gpu_config: Option<&GpuConfig>) -> DeviceStats {
        let target_gpu_clockspeed = self.read_freq(FrequencyType::Cur);
        let gpu_clockspeed = self
            .read_freq(FrequencyType::Act)
            .filter(|value| *value != 0)
            .or(target_gpu_clockspeed);

        let clockspeed = ClockspeedStats {
            gpu_clockspeed,
            target_gpu_clockspeed,
            vram_clockspeed: None,
            sensors: IndexMap::new(),
        };

        let power = PowerStats {
            average: None,
            current: self.get_power_usage(),
            cap_current: self.get_power_cap(),
            cap_min: Some(0.0),
            cap_max: self.get_power_cap_max(),
            cap_default: self.initial_power_cap,
            sensors: HashMap::new(),
        };

        let voltage = VoltageStats {
            gpu: self.read_hwmon_file(&["in0_input", "in1_input"], true),
            ..Default::default()
        };

        let fan = FanStats {
            speed_current: self
                .read_hwmon_file(&["fan1_input", "fan2_input", "fan3_input"], false)
                .map(|value| u32::try_from(value).unwrap_or(u32::MAX)),
            curve: self.get_truncated_hwmon_fan_curve(gpu_config),
            static_speed: self.get_hwmon_fan_static_speed(),
            control_mode: self.get_hwmon_fan_control_mode(gpu_config),
            control_enabled: self.get_hwmon_fan_control_mode(gpu_config).is_some(),
            speed_max: self.get_hwmon_fan_max_speed(),
            ..Default::default()
        };

        let vram_info = self.drm.get_vram_info();
        let vram = VramStats {
            total: match vram_info.total {
                0 => None,
                total => Some(total),
            },
            used: match vram_info.used {
                0 => None,
                used => Some(used),
            },
            // TODO
            gtt_total_usable: None,
            gtt_used: None,
        };

        DeviceStats {
            clockspeed,
            vram,
            busy_percent: self.get_busy_percent(),
            power,
            temps: self.get_temperatures(),
            voltage,
            throttle_info: self.get_throttle_info(),
            fan,
            ..Default::default()
        }
    }

    fn get_clocks_info(&self, _gpu_config: Option<&GpuConfig>) -> anyhow::Result<ClocksInfo> {
        let clocks_table = IntelClocksTable {
            gt_freq: self
                .read_freq(FrequencyType::Min)
                .zip(self.read_freq(FrequencyType::Max)),
            rp0_freq: self.read_freq(FrequencyType::Rp0),
            rpe_freq: self.read_freq(FrequencyType::Rpe),
            rpn_freq: self.read_freq(FrequencyType::Rpn),
        };

        let table = if clocks_table == IntelClocksTable::default() {
            None
        } else {
            Some(ClocksTable::Intel(clocks_table))
        };

        Ok(ClocksInfo {
            table,
            ..Default::default()
        })
    }

    fn get_power_states(&self, _gpu_config: Option<&GpuConfig>) -> PowerStates {
        let core = [
            FrequencyType::Rpn,
            FrequencyType::Rpe,
            FrequencyType::Rp0,
            FrequencyType::Boost,
        ]
        .into_iter()
        .filter_map(|freq_type| {
            let value = self.read_freq(freq_type)?;
            Some(PowerState {
                enabled: true,
                min_value: None,
                value,
                id: None,
            })
        })
        .collect();

        PowerStates { core, vram: vec![] }
    }

    #[allow(clippy::cast_possible_truncation)]
    fn reset_clocks(&self) -> anyhow::Result<()> {
        if let Some(rp0) = self.read_freq(FrequencyType::Rp0)
            && let Err(err) = self.write_freq(FrequencyType::Max, rp0 as i32)
        {
            warn!("could not reset max clock: {err:#}");
        }

        if let Some(rpn) = self.read_freq(FrequencyType::Rpn)
            && let Err(err) = self.write_freq(FrequencyType::Min, rpn as i32)
        {
            warn!("could not reset min clock: {err:#}");
        }

        Ok(())
    }

    fn get_power_profile_modes(&self) -> anyhow::Result<PowerProfileModesTable> {
        Err(anyhow!("Not supported"))
    }

    fn vbios_dump(&self) -> anyhow::Result<Vec<u8>> {
        Err(anyhow!("Not supported"))
    }

    fn process_list(&self) -> anyhow::Result<ProcessList> {
        let mut last_total_time_map = self.last_drm_util.borrow_mut();
        fdinfo::read_process_list(
            &self.common,
            DRM_VRAM_KEYS,
            DRM_ENGINES,
            &mut last_total_time_map,
        )
    }
}

/// Truncates the given fan curve into a more readable curve.
///
/// If the hwmon has 2 effective points
/// - and they are the same speed and 1C and 2C, we return only the first point;
/// - and they are the same speed, 1C from each other, the user specified only one point and that
///   point matches the first point of hwmon, then we return only the first point.
///   Examples:
///     <ul>
///         <li>hwmon curve: (10, 0.2) (11, 0.2); user curve: (10, 0.2); output: (10, 0.2)</li>
///         <li>hwmon curve: (20, 0.3) (21, 0.3); user curve: (20, 0.3); output: (20, 0.3)</li>
///         <li>hwmon curve: (30, 0.4) (31, 0.5); user curve: (30, 0.4); output: (30, 0.3) (31, 0.5)</li>
///     </ul>
///
/// We also remove disabled points (points that the speed and temperature are both 0).
///
/// Examples (temperature, speed):
///
/// | Input | Output |
/// | --- | --- |
/// | (0, 0) (0, 0) (0, 0) | (0, 0) |
/// | (1, 0.5) (2, 0.5) (0, 0) (0, 0) | (1, 0.5) |
/// | (20, 0.3) (30, 0.4) (35, 0.5) (0, 0) | (20, 0.3) (30, 0.4) (35, 0.5) |
/// | (30, 0.3) (31, 0.3) (0, 0) | (30, 0.3) |
#[allow(clippy::float_cmp)]
fn truncate_effective_curve(
    mut all_points: Vec<(i32, f32)>,
    gpu_config: Option<&GpuConfig>,
) -> Vec<(i32, f32)> {
    if let Some(first) = all_points.first()
        && let Some(second) = all_points.get(1)
        && let Some(third) = all_points.get(2)
        && first.0 == 1
        && second.0 == 2
        && first.1 == second.1
        && third.0 == 0
        && third.1 == 0.0
    {
        return vec![*first];
    }

    all_points = truncate_disabled_curve_points(all_points);

    if let Some(first) = all_points.first()
        && let Some(second) = all_points.get(1)
        && all_points.get(2).is_none() //only 2 points
        && let Some(config) = gpu_config
        && let Some(fan_settings) = &config.fan_control_settings
        && let Some(user_curve) = &fan_settings.curve
        && let Some(first_user) = user_curve.0.get(&first.0) //if the user does not have that temp, then the config is out of sync
        && !user_curve.0.contains_key(&second.0) //user configured only 1 point
        && second.0 - first.0 == 1 //same temp in practice
        && first.1 == second.1 //same speed
        && (*first_user - first.1).abs() <= 0.01
    //the hwmon pwm and the user speed is the same
    {
        return vec![*first];
    }

    all_points
}

fn truncate_disabled_curve_points(mut points: Vec<(i32, f32)>) -> Vec<(i32, f32)> {
    while let Some(&(temp, speed)) = points.last() {
        if temp == 0 && speed == 0.0 {
            points.pop();
        } else {
            break;
        }
    }
    points
}

#[derive(Clone, Copy)]
enum FrequencyType {
    Cur,
    Act,
    Boost,
    Min,
    Max,
    Rp0,
    Rpe,
    Rpn,
}

impl fmt::Display for FrequencyType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            FrequencyType::Cur => "Current",
            FrequencyType::Act => "Actual",
            FrequencyType::Boost => "Boost",
            FrequencyType::Min => "Minimum",
            FrequencyType::Max => "Maximum",
            FrequencyType::Rp0 => "Maximum (RP0)",
            FrequencyType::Rpe => "Efficient (RPe)",
            FrequencyType::Rpn => "Minimum (RPn)",
        };
        s.fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::{DRM_ENGINES, DRM_VRAM_KEYS};
    use crate::server::gpu_controller::{
        common::fdinfo::parse_fdinfo, intel::truncate_disabled_curve_points,
        intel::truncate_effective_curve,
    };
    use lact_schema::{
        ProcessUtilizationType,
        config::{FanControlSettings, FanCurve, GpuConfig},
    };
    use pretty_assertions::assert_eq;

    #[test]
    fn parse_dg2_fdinfo() {
        let data = "\
pos:    0
flags:  02100002
mnt_id: 29
ino:    446
drm-driver:     i915
drm-client-id:  1261
drm-pdev:       0000:0a:00.0
drm-total-system0:      272 KiB
drm-shared-system0:     0
drm-active-system0:     0
drm-resident-system0:   272 KiB
drm-purgeable-system0:  0
drm-total-local0:       21896 KiB
drm-shared-local0:      4 MiB
drm-active-local0:      0
drm-resident-local0:    19848 KiB
drm-purgeable-local0:   64 KiB
drm-total-stolen-local0:        0
drm-shared-stolen-local0:       0
drm-active-stolen-local0:       0
drm-resident-stolen-local0:     0
drm-purgeable-stolen-local0:    0
drm-engine-render:      371387589 ns
drm-engine-copy:        0 ns
drm-engine-video:       0 ns
drm-engine-capacity-video:      2
drm-engine-video-enhance:       0 ns
drm-engine-capacity-video-enhance:      2
drm-engine-compute:     0 ns\
        ";

        let util = parse_fdinfo(data, DRM_VRAM_KEYS, DRM_ENGINES).unwrap();
        assert_eq!(1261, util.client_id);
        assert_eq!(22_421_504, util.memory_used);
        assert_eq!(
            (ProcessUtilizationType::Graphics, 371_387_589),
            util.total_time[0]
        );
        assert_eq!((ProcessUtilizationType::Decode, 0), util.total_time[1]);
    }

    #[test]
    fn parse_xe_sample_fdinfo() {
        let data = "\
pos:    0
flags:  0100002
mnt_id: 26
ino:    685
drm-driver:     xe
drm-client-id:  3
drm-pdev:       0000:03:00.0
drm-total-system:       0
drm-shared-system:      0
drm-active-system:      0
drm-resident-system:    0
drm-purgeable-system:   0
drm-total-gtt:  192 KiB
drm-shared-gtt: 0
drm-active-gtt: 0
drm-resident-gtt:       192 KiB
drm-total-vram0:        23992 KiB
drm-shared-vram0:       16 MiB
drm-active-vram0:       0
drm-resident-vram0:     23992 KiB
drm-total-stolen:       0
drm-shared-stolen:      0
drm-active-stolen:      0
drm-resident-stolen:    0
drm-cycles-rcs: 28257900
drm-total-cycles-rcs:   7655183225
drm-cycles-bcs: 0
drm-total-cycles-bcs:   7655183225
drm-cycles-vcs: 0
drm-total-cycles-vcs:   7655183225
drm-engine-capacity-vcs:        2
drm-cycles-vecs:        0
drm-total-cycles-vecs:  7655183225
drm-engine-capacity-vecs:       2
drm-cycles-ccs: 0
drm-total-cycles-ccs:   7655183225
drm-engine-capacity-ccs:        4\
        ";
        let util = parse_fdinfo(data, DRM_VRAM_KEYS, DRM_ENGINES).unwrap();
        assert_eq!(3, util.client_id);
        assert_eq!(24_567_808, util.memory_used);
    }

    #[test]
    fn truncate_fan_curve() {
        assert_eq!(
            vec![(40, 0.0), (50, 0.2), (60, 0.7), (80, 1.0)],
            truncate_effective_curve(
                vec![
                    (40, 0.0),
                    (50, 0.2),
                    (60, 0.7),
                    (80, 1.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0)
                ],
                Some(&GpuConfig {
                    fan_control_settings: Some(FanControlSettings {
                        curve: Some(FanCurve(
                            [(40, 0.0), (50, 0.2), (60, 0.7), (80, 1.0)].into()
                        )),
                        ..Default::default()
                    }),
                    ..Default::default()
                })
            )
        );

        assert_eq!(
            vec![(1, 0.3)],
            truncate_effective_curve(
                vec![
                    (1, 0.3),
                    (2, 0.3),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                ],
                Some(&GpuConfig {
                    fan_control_settings: Some(FanControlSettings {
                        curve: Some(FanCurve([(30, 0.3)].into())),
                        ..Default::default()
                    }),
                    ..Default::default()
                })
            )
        );

        assert_eq!(
            vec![(1, 0.3), (2, 0.4)],
            truncate_effective_curve(
                vec![
                    (1, 0.3),
                    (2, 0.4),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                ],
                Some(&GpuConfig {
                    fan_control_settings: Some(FanControlSettings {
                        curve: Some(FanCurve([(1, 0.3), (2, 0.4)].into())),
                        ..Default::default()
                    }),
                    ..Default::default()
                })
            )
        );

        assert_eq!(
            vec![(20, 0.3), (21, 0.3)],
            truncate_effective_curve(
                vec![
                    (20, 0.3),
                    (21, 0.3),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                ],
                Some(&GpuConfig {
                    fan_control_settings: Some(FanControlSettings {
                        curve: Some(FanCurve([(20, 0.3), (21, 0.3)].into())),
                        ..Default::default()
                    }),
                    ..Default::default()
                })
            )
        );

        assert_eq!(
            vec![(40, 0.0), (50, 0.2), (60, 0.7), (80, 1.0), (81, 1.0)],
            truncate_effective_curve(
                vec![
                    (40, 0.0),
                    (50, 0.2),
                    (60, 0.7),
                    (80, 1.0),
                    (81, 1.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                    (0, 0.0),
                ],
                Some(&GpuConfig {
                    fan_control_settings: Some(FanControlSettings {
                        curve: Some(FanCurve(
                            [(40, 0.0), (50, 0.2), (60, 0.7), (80, 1.0), (81, 1.0)].into()
                        )),
                        ..Default::default()
                    }),
                    ..Default::default()
                })
            )
        );
    }

    #[test]
    fn truncate_disabled_points() {
        assert_eq!(
            Vec::<(i32, f32)>::new(),
            truncate_disabled_curve_points(vec![(0, 0.0), (0, 0.0), (0, 0.0), (0, 0.0), (0, 0.0)])
        );

        assert_eq!(
            vec![(0, 0.1), (1, 1.0)],
            truncate_disabled_curve_points(vec![(0, 0.1), (1, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)])
        );
    }
}
