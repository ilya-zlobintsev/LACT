mod driver;
pub mod nvapi;

use super::{CommonControllerInfo, DEFAULT_FAN_INTERVAL_MS, FanControlHandle, GpuController};
use crate::server::gpu_defaults::{GpuDefaults, RecordedDefaults};
use crate::{
    bindings::nvidia::NvPhysicalGpuHandle,
    server::gpu_controller::{
        common::{fan_control::FanCurveExt, resolve_process_name},
        nvidia::nvapi::{
            CLOCK_CLIENT_CLK_VF_POINT_TYPE_PROG, ClockClientClkVfPointInfoV1,
            ClockClientClkVfPointsControlV1, ClockClientClkVfPointsInfoV1,
            ClockClientClkVfPointsStatusV3, ClockClkDomainInfoV4, ClockClkDomainsControlV2,
            ClockClkDomainsInfoV4, NvApiThermChannelInfo, NvGpuClockDomainId,
        },
    },
};
use amdgpu_sysfs::{
    gpu_handle::{PowerLevelId, fan_control::FanInfo, power_profile_mode::PowerProfileModesTable},
    hw_mon::Temperature,
};
use anyhow::{Context, anyhow, bail, ensure};
use driver::DriverHandle;
use futures::{FutureExt, future::LocalBoxFuture};
use indexmap::IndexMap;
use lact_schema::{
    ActivePowerStates, CacheInfo, ClocksInfo, ClocksTable, ClockspeedStats, DeviceApiInfo,
    DeviceFlag, DeviceInfo, DeviceStats, DeviceType, DrmInfo, DrmMemoryInfo, FanControlMode,
    FanStats, IntelDrmInfo, LinkInfo, NvidiaClockDomains, NvidiaClockOffset, NvidiaClocksTable,
    NvidiaThermalInfo, NvidiaVfPoint, NvidiaVoltageBoost, NvidiaVoltageOffset, PmfwInfo,
    PowerState, PowerStates, PowerStats, ProcessInfo, ProcessList, ProcessType,
    ProcessUtilizationType, TemperatureEntry, TemperatureKey, VoltageStats, VramStats,
    config::{FanControlSettings, FanCurve, GpuConfig, NvidiaClockDomainsConfig, NvidiaCurvePoint},
};
use nvapi::NvApi;
use nvml_wrapper::{
    Device, Nvml,
    bitmasks::device::{PowerMizerModes, ThrottleReasons},
    enum_wrappers::device::{Clock, PerformanceState, TemperatureSensor, TemperatureThreshold},
    enums::device::{DeviceArchitecture, GpuLockedClocksSetting, PowerMizerMode, UsedGpuMemory},
    error::NvmlError,
};
use std::{
    cell::{Cell, RefCell},
    cmp,
    collections::{BTreeMap, HashMap, btree_map::Entry},
    fmt::Write,
    ops::RangeInclusive,
    rc::Rc,
    time::{Duration, Instant},
};
use tokio::{select, sync::Notify, time::sleep};
use tracing::{debug, error, trace, warn};

const SUPPORTED_UTIL_TYPES: &[ProcessUtilizationType] = &[
    ProcessUtilizationType::Graphics,
    ProcessUtilizationType::Memory,
    ProcessUtilizationType::Encode,
    ProcessUtilizationType::Decode,
];

const VOLTAGE_BOOST_RANGE: RangeInclusive<i32> = 0..=100;
// the driver doesn't report an allowed voltage offset range, should be more than enough
const DOMAIN_VOLTAGE_OFFSET_RANGE_MV: RangeInclusive<i32> = -250..=250;

pub struct NvidiaGpuController {
    nvml: Rc<Nvml>,
    common: CommonControllerInfo,
    fan_control_handle: RefCell<Option<FanControlHandle>>,
    initial_target_temp: Option<u32>,

    nvapi: Option<(Rc<NvApi>, NvPhysicalGpuHandle)>,
    driver_handle: Option<DriverHandle>,
    nvapi_thermals_info: Option<NvApiThermChannelInfo>,

    last_util_timestamp: Cell<Option<u64>>,
    // Store last applied offsets as a workaround when the driver doesn't tell us the current offset
    last_applied_offsets: RefCell<HashMap<Clock, HashMap<PerformanceState, i32>>>,
    last_applied_gpu_locked_clocks: RefCell<Option<(u32, u32)>>,
    last_applied_vram_locked_clocks: RefCell<Option<(u32, u32)>>,
    // Check if reset is needed to avoid unnecessarily going to nvapi
    vf_curve_written: Cell<bool>,
    voltage_boost_written: Cell<bool>,
    clock_domain_offsets_written: Cell<bool>,
}

impl NvidiaGpuController {
    pub fn new(
        common: CommonControllerInfo,
        nvml: Rc<Nvml>,
        nvapi: Option<Rc<NvApi>>,
        recorded_defaults: &mut RecordedDefaults,
    ) -> anyhow::Result<Self> {
        let device = nvml
            .device_by_pci_bus_id(common.pci_slot_name.as_str())
            .with_context(|| {
                format!(
                    "Could not get PCI device '{}' from NVML",
                    common.pci_slot_name
                )
            })?;

        let (nvapi_handle, nvapi_thermals_info) = match nvapi.as_ref() {
            Some(nvapi) => {
                let bus_id = common.get_slot_info()?.bus;
                let gpu_handle = nvapi
                    .find_matching_gpu(u32::from(bus_id))
                    .inspect_err(|err| error!("Could not get NvAPI GPU handle: {err}"))
                    .ok()
                    .flatten();

                let thermals_info = gpu_handle.and_then(|handle| unsafe {
                    nvapi
                        .therm_channel_get_info(handle)
                        .inspect(|info| {
                            debug!(
                                "NvAPI therm channel mask {:x}, hotspot channel {:?}, vram channel {:?}",
                                info.mask(),
                                info.hotspot_channel(),
                                info.vram_channel()
                            );
                        })
                        .inspect_err(|err| {
                            error!("could not get NvAPI therm channel info: {err:#}");
                        })
                        .ok()
                });

                (gpu_handle, thermals_info)
            }
            None => (None, None),
        };
        debug!("initialized NvAPI device handle {nvapi_handle:?}");

        let minor_number = device.minor_number()?;

        let driver_handle = match DriverHandle::open(minor_number, &common.get_slot_info()?) {
            Ok(handle) => {
                debug!("opened Nvidia driver handle");
                Some(handle)
            }
            Err(err) => {
                error!("could not get Nvidia driver handle: {err:#}");
                None
            }
        };

        let initial_target_temp = recorded_defaults
            .get_or_record(&common.build_id(), || {
                device
                    .temperature_threshold(TemperatureThreshold::AcousticCurr)
                    .ok()
                    .map(|target_temp| GpuDefaults {
                        target_temp: Some(target_temp),
                        ..Default::default()
                    })
            })
            .and_then(|defaults| defaults.target_temp);

        Ok(Self {
            nvml,
            nvapi: nvapi.zip(nvapi_handle),
            common,
            driver_handle,
            nvapi_thermals_info,
            initial_target_temp,
            last_util_timestamp: Cell::new(None),
            fan_control_handle: RefCell::new(None),
            last_applied_offsets: RefCell::new(HashMap::new()),
            last_applied_gpu_locked_clocks: RefCell::new(None),
            last_applied_vram_locked_clocks: RefCell::new(None),
            vf_curve_written: Cell::new(false),
            voltage_boost_written: Cell::new(false),
            clock_domain_offsets_written: Cell::new(false),
        })
    }

    fn device(&self) -> Device<'_> {
        self.nvml
            .device_by_pci_bus_id(self.common.pci_slot_name.as_str())
            .expect("Can no longer get device")
    }

    fn get_nvidia_thermal_info(&self) -> NvidiaThermalInfo {
        NvidiaThermalInfo {
            target_temp: self.get_target_temp(),
            target_temp_default: self.initial_target_temp,
        }
    }

    fn get_target_temp(&self) -> Option<FanInfo> {
        let device = self.device();
        let current = device
            .temperature_threshold(TemperatureThreshold::AcousticCurr)
            .ok()?;
        let min = device
            .temperature_threshold(TemperatureThreshold::AcousticMin)
            .ok()?;
        let max = device
            .temperature_threshold(TemperatureThreshold::AcousticMax)
            .ok()?;

        Some(FanInfo {
            current,
            allowed_range: Some((min, max)),
        })
    }

    async fn start_curve_fan_control_task(
        &self,
        curve: FanCurve,
        settings: FanControlSettings,
    ) -> anyhow::Result<()> {
        // Stop existing task to re-apply new curve
        self.stop_fan_control().await?;

        let key = settings.temperature_key.unwrap_or_default();
        let device = self.device();
        let arch = device.architecture()?;

        let nvapi = self.nvapi.clone().context("NvApi is not available")?;
        let nvapi_thermals = self.nvapi_thermals_info;

        unsafe {
            read_curve_temp(&nvapi, nvapi_thermals.as_ref(), &device, &arch, &key)
                .context("Could not read temperature")?;
        }

        let fan_count = device.num_fans().context("Could not read fan count")?;
        if fan_count == 0 {
            return Err(anyhow!("Device has no fans"));
        }

        let mut notify_guard = self
            .fan_control_handle
            .try_borrow_mut()
            .map_err(|err| anyhow!("Lock error: {err}"))?;

        let notify = Rc::new(Notify::new());
        let task_notify = notify.clone();

        let interval_ms = settings.interval_ms.unwrap_or(DEFAULT_FAN_INTERVAL_MS);
        let nvml = self.nvml.clone();
        let pci_slot_id = self.common.pci_slot_name.clone();
        debug!("spawning new fan control task");

        let handle = tokio::task::spawn_local(async move {
            let mut device = nvml
                .device_by_pci_bus_id(pci_slot_id.as_str())
                .expect("Can no longer get device");

            let mut last_pwm = (None, Instant::now());
            let mut last_temp = 0;

            let interval = Duration::from_millis(interval_ms);
            let spindown_delay = Duration::from_millis(settings.spindown_delay_ms.unwrap_or(0));
            #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
            let change_threshold = settings.change_threshold.unwrap_or(0) as i32;
            #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
            let auto_threshold = settings.auto_threshold.unwrap_or(0) as i32;

            let mut manual_mode = true;

            loop {
                select! {
                    () = sleep(interval) => (),
                    () = task_notify.notified() => break,
                }

                let started_at = Instant::now();
                #[allow(clippy::cast_possible_wrap)]
                let result = unsafe {
                    read_curve_temp(&nvapi, nvapi_thermals.as_ref(), &device, &arch, &key)
                };
                let current_temp = match result {
                    Ok(value) => value,
                    Err(err) => {
                        error!("temperature could not be read: {err}, disabling fan control");
                        break;
                    }
                };
                trace!(
                    "read sensor {key} in {}us",
                    started_at.elapsed().as_micros()
                );

                if (last_temp - current_temp).abs() < change_threshold {
                    trace!(
                        "temperature changed from {last_temp}°C to {current_temp}°C, which is less than the {change_threshold}°C threshold, skipping speed adjustment"
                    );
                    continue;
                }

                if current_temp < auto_threshold {
                    if manual_mode {
                        trace!("temperature below auto threshold, setting fan policy to auto");
                        for fan in 0..fan_count {
                            if let Err(err) = device.set_default_fan_speed(fan) {
                                error!(
                                    "could not set fan speed to auto: {err}, disabling fan control"
                                );
                                break;
                            }
                        }

                        manual_mode = false;
                    } else {
                        trace!("temperature below auto threshold, skipping control");
                    }
                    continue;
                }

                let target_pwm = curve.pwm_at_temp(Temperature {
                    #[allow(clippy::cast_precision_loss)]
                    current: Some(current_temp as f32),
                    crit: None,
                    crit_hyst: None,
                });
                let now = Instant::now();

                if let (Some(previous_pwm), previous_timestamp) = last_pwm {
                    let diff = now - previous_timestamp;
                    if target_pwm < previous_pwm && diff < spindown_delay {
                        trace!(
                            "delaying fan spindown ({}ms left)",
                            spindown_delay.checked_sub(diff).unwrap().as_millis()
                        );
                        continue;
                    }
                }

                last_pwm = (Some(target_pwm), now);
                last_temp = current_temp;

                trace!("fan control tick: setting pwm to {target_pwm}");

                for fan in 0..fan_count {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    if let Err(err) =
                        device.set_fan_speed(fan, (f64::from(target_pwm) / 2.55) as u32)
                    {
                        error!("could not set fan speed: {err}, disabling fan control");
                        break;
                    }
                }
                manual_mode = true;
            }
            debug!("exited fan control task");
        });

        *notify_guard = Some((notify, handle));

        debug!("started fan control with interval {interval_ms}ms");

        Ok(())
    }

    async fn stop_fan_control(&self) -> anyhow::Result<()> {
        let mut fail_on_error = false;

        let maybe_notify = self
            .fan_control_handle
            .try_borrow_mut()
            .map_err(|err| anyhow!("Lock error: {err}"))?
            .take();
        if let Some((notify, handle)) = maybe_notify {
            notify.notify_one();
            handle.await?;
            fail_on_error = true;
        }

        let mut device = self.device();
        let fan_count = device.num_fans().context("Could not get fan count")?;
        for i in 0..fan_count {
            if let Err(err) = device
                .set_default_fan_speed(i)
                .context("Could not reset fan control to default")
            {
                if fail_on_error {
                    return Err(err);
                }
                error!("{err:#?}");
            }
        }

        Ok(())
    }

    fn try_get_power_states(&self) -> anyhow::Result<PowerStates> {
        let device = self.device();

        let supported_states = device
            .supported_performance_states()
            .context("Could not get supported pstates")?;

        let mut power_states = PowerStates::default();

        for pstate in supported_states {
            let (gpu_min, gpu_max) = device
                .min_max_clock_of_pstate(Clock::Graphics, pstate)
                .context("Could not read GPU pstates")?;

            power_states.core.push(PowerState {
                enabled: true,
                min_value: Some(u64::from(gpu_min)),
                value: u64::from(gpu_max),
                id: Some(PowerLevelId::Index(
                    pstate
                        .as_c()
                        .try_into()
                        .expect("Power state always fits in u8"),
                )),
            });

            let (mem_min, mem_max) = device
                .min_max_clock_of_pstate(Clock::Memory, pstate)
                .context("Could not read memory pstates")?;

            power_states.vram.push(PowerState {
                enabled: true,
                min_value: Some(u64::from(mem_min)),
                value: u64::from(mem_max),
                id: Some(PowerLevelId::Index(
                    pstate
                        .as_c()
                        .try_into()
                        .expect("Power state always fits in u8"),
                )),
            });
        }

        Ok(power_states)
    }

    fn get_vf_curve(&self) -> anyhow::Result<Vec<NvidiaVfPoint>> {
        let (nvapi, handle) = self.nvapi.as_ref().context("NvAPI not available")?;

        let info;
        let status;
        let control;

        unsafe {
            info = nvapi.clock_client_clk_vf_points_get_info(*handle)?;
            status = nvapi.clock_client_clk_vf_points_get_status(*handle, info.vf_points_mask)?;
            control = nvapi.clock_client_clk_vf_points_get_control(*handle, info.vf_points_mask)?;
        }

        Ok(build_vf_curve(&info, &status, &control))
    }

    fn apply_vf_curve(&self, curve: &IndexMap<u8, NvidiaCurvePoint>) -> anyhow::Result<()> {
        let (nvapi, handle) = self.nvapi.as_ref().context("NvAPI not available")?;

        debug!("applying curve with {} points", curve.len());

        let offset_info = self
            .device()
            .clock_offset(Clock::Graphics, PerformanceState::Zero)
            .context("Could not get offset info")?;

        let info;
        let status;
        let control;

        unsafe {
            info = nvapi.clock_client_clk_vf_points_get_info(*handle)?;
            status = nvapi.clock_client_clk_vf_points_get_status(*handle, info.vf_points_mask)?;
            control = nvapi.clock_client_clk_vf_points_get_control(*handle, info.vf_points_mask)?;
        }

        let control = build_curve_control(
            curve,
            &info,
            &status,
            control,
            (
                offset_info.min_clock_offset_mhz,
                offset_info.max_clock_offset_mhz,
            ),
        )?;

        unsafe {
            nvapi.clock_client_clk_vf_points_set_control(*handle, control)?;
        }

        self.vf_curve_written.set(true);

        Ok(())
    }

    fn reset_vf_curve(&self) -> anyhow::Result<()> {
        let (nvapi, handle) = self.nvapi.as_ref().context("NvAPI not available")?;

        let info = unsafe { nvapi.clock_client_clk_vf_points_get_info(*handle)? };
        let mut curve_control =
            unsafe { nvapi.clock_client_clk_vf_points_get_control(*handle, info.vf_points_mask)? };

        for i in 0..point_count_from_mask(info.vf_points_mask) {
            let point_info = info.vf_points[i];
            if vf_curve_point_is_editable(point_info) {
                curve_control.vf_points[i].data.prog.freq_offset_khz = 0;
            }
        }

        unsafe {
            nvapi.clock_client_clk_vf_points_set_control(*handle, curve_control)?;
        }

        Ok(())
    }

    fn get_voltage_boost(&self) -> anyhow::Result<NvidiaVoltageBoost> {
        let (nvapi, handle) = self.nvapi.as_ref().context("NvAPI not available")?;

        let current = unsafe { nvapi.client_volt_rails_get_control(*handle)? };

        Ok(NvidiaVoltageBoost {
            current: current.into(),
            default: 0,
            min: *VOLTAGE_BOOST_RANGE.start(),
            max: *VOLTAGE_BOOST_RANGE.end(),
        })
    }

    fn apply_voltage_boost(&self, percent: i32) -> anyhow::Result<()> {
        let (nvapi, handle) = self.nvapi.as_ref().context("NvAPI not available")?;

        if !VOLTAGE_BOOST_RANGE.contains(&percent) {
            bail!("Configured voltage boost {percent}% is outside of the allowed range");
        }
        let percent = u8::try_from(percent).expect("Validated value fits into u8");

        debug!("applying voltage boost {percent}%");

        unsafe {
            nvapi.client_volt_rails_set_control(*handle, percent)?;
        }
        self.voltage_boost_written.set(true);

        let applied = unsafe { nvapi.client_volt_rails_get_control(*handle) }
            .context("Could not verify voltage boost")?;
        ensure!(
            applied == percent,
            "Voltage boost was not applied: requested {percent}%, driver reports {applied}%"
        );

        Ok(())
    }

    fn reset_voltage_boost(&self) -> anyhow::Result<()> {
        let (nvapi, handle) = self.nvapi.as_ref().context("NvAPI not available")?;

        unsafe {
            nvapi.client_volt_rails_set_control(*handle, 0)?;
        }
        self.voltage_boost_written.set(false);

        Ok(())
    }

    fn get_clock_domain_offsets(
        &self,
        nvapi: &nvapi::NvApi,
        handle: NvPhysicalGpuHandle,
    ) -> anyhow::Result<
        Option<(
            ClockClkDomainsInfoV4,
            ClockClkDomainsControlV2,
            NvidiaClockDomains,
        )>,
    > {
        let arch = self.device().architecture()?;
        if arch.as_c() < DeviceArchitecture::Ampere.as_c() {
            return Ok(None);
        }

        let info = unsafe { nvapi.clock_clk_domains_get_info(handle)? };
        let control = unsafe { nvapi.clock_clk_domains_get_control(handle, info.domain_mask)? };

        Ok(build_clock_domain_offsets(&info, &control, &arch)
            .map(|domains| (info, control, domains)))
    }

    fn apply_clock_domain_offsets(&self, domains: NvidiaClockDomainsConfig) -> anyhow::Result<()> {
        let (nvapi, handle) = self.nvapi.as_ref().context("NvAPI not available")?;
        let (info, control, available) = self
            .get_clock_domain_offsets(nvapi, *handle)?
            .context("XBAR/SYS clock domain offsets are not supported on this GPU")?;
        let request = build_clock_domains_control(&info, control, &available, domains)?;

        debug!(
            "applying clock domain offsets (mask {:#x}): xbar_clock={:?}, xbar_voltage={:?}, sys_clock={:?}, sys_voltage={:?}",
            request.domain_mask,
            domains.xbar_clock_offset,
            domains.xbar_voltage_offset,
            domains.sys_clock_offset,
            domains.sys_voltage_offset,
        );

        unsafe {
            nvapi.clock_clk_domains_set_control(*handle, request)?;
        }
        self.clock_domain_offsets_written.set(true);

        verify_clock_domains_control(
            &info,
            &unsafe { nvapi.clock_clk_domains_get_control(*handle, info.domain_mask) }
                .context("Could not verify clock domain offsets")?,
            domains,
        )?;

        Ok(())
    }

    fn reset_clock_domain_offsets(&self) -> anyhow::Result<()> {
        let (nvapi, handle) = self.nvapi.as_ref().context("NvAPI not available")?;
        if let Some((info, control, available)) = self.get_clock_domain_offsets(nvapi, *handle)?
            && let Some(request) = build_clock_domains_reset_control(&info, control, &available)
        {
            debug!(
                "resetting clock domain offsets (mask {:#x})",
                request.domain_mask
            );
            unsafe {
                nvapi.clock_clk_domains_set_control(*handle, request)?;
            }
        }
        self.clock_domain_offsets_written.set(false);

        Ok(())
    }

    fn reset_target_temp(&self) -> anyhow::Result<()> {
        if let Some(initial) = self.initial_target_temp {
            let device = self.device();

            let current = device.temperature_threshold(TemperatureThreshold::AcousticCurr)?;

            if current != initial {
                debug!("resetting target temperature to {initial}");
                device.set_temperature_threshold(
                    TemperatureThreshold::AcousticCurr,
                    initial.cast_signed(),
                )?;
            }
        } else {
            debug!("no initial target temperature was read, skipping reset");
        }

        Ok(())
    }
}

unsafe fn read_curve_temp(
    (nvapi, handle): &(Rc<NvApi>, NvPhysicalGpuHandle),
    thermals_info: Option<&NvApiThermChannelInfo>,
    device: &Device<'_>,
    arch: &DeviceArchitecture,
    key: &TemperatureKey,
) -> anyhow::Result<i32> {
    match key {
        TemperatureKey::Edge => Ok(device.temperature(TemperatureSensor::Gpu)?.try_into()?),
        TemperatureKey::Junction => unsafe {
            let thermals_info = thermals_info
                .as_ref()
                .context("No NvApi thermals info found")?;
            let thermals = nvapi.therm_channel_get_status(*handle, thermals_info.mask())?;

            nvapi
                .read_hotspot(
                    &thermals,
                    thermals_info.hotspot_channel(),
                    *handle,
                    Some(arch),
                )
                .context("Could not read hotspot")
        },
        TemperatureKey::Mem => unsafe {
            let thermals_info = thermals_info
                .as_ref()
                .context("No NvApi thermals info found")?;
            let thermals = nvapi.therm_channel_get_status(*handle, thermals_info.mask())?;

            thermals_info
                .vram_channel()
                .and_then(|channel| thermals.get_value(channel))
                .context("Could not read memory temp")
        },
        TemperatureKey::Other(name) => bail!("Sensor '{name}' is not supported for fan control"),
    }
}

fn vf_curve_point_is_editable(point: ClockClientClkVfPointInfoV1) -> bool {
    point.b_voltage_based == 1 && point.type_ == CLOCK_CLIENT_CLK_VF_POINT_TYPE_PROG
}

/// The base curve for a point. Changes with GPU state(load,temps, e.tc), so it may only be used for display and validation
fn vf_curve_point_base_freq_khz(
    status: &ClockClientClkVfPointsStatusV3,
    control: &ClockClientClkVfPointsControlV1,
    i: usize,
) -> i32 {
    if status.b_vf_tuple_base_supported == 0 {
        // Cards without the base tuple (Turing) only expose the resulting curve
        status.vf_points[i].freq_khz.cast_signed()
            - unsafe { control.vf_points[i].data.prog.freq_offset_khz }
    } else {
        status.vf_points[i].vf_tuple_base.freq_khz.cast_signed()
    }
}

fn build_vf_curve(
    info: &ClockClientClkVfPointsInfoV1,
    status: &ClockClientClkVfPointsStatusV3,
    control: &ClockClientClkVfPointsControlV1,
) -> Vec<NvidiaVfPoint> {
    let point_count = point_count_from_mask(info.vf_points_mask);
    let mut curve = Vec::with_capacity(point_count);

    for i in 0..point_count {
        // Only report configurable and voltage-based points
        if !vf_curve_point_is_editable(info.vf_points[i]) {
            continue;
        }

        let point = status.vf_points[i];
        let offset_khz = unsafe { control.vf_points[i].data.prog.freq_offset_khz };

        let base_freq_khz = vf_curve_point_base_freq_khz(status, control, i);
        let base_voltage_uv = if status.b_vf_tuple_base_supported == 0 {
            point.voltage_uv
        } else {
            point.vf_tuple_base.voltage_uv
        };

        curve.push(NvidiaVfPoint {
            index: u8::try_from(i).expect("max 255 points"),
            freq: point.freq_khz / 1000,
            voltage: point.voltage_uv / 1000,
            base_freq: base_freq_khz.max(0).cast_unsigned() / 1000,
            base_voltage: base_voltage_uv / 1000,
            freq_offset: offset_khz / 1000,
        });
    }

    curve
}

fn build_curve_control(
    curve: &IndexMap<u8, NvidiaCurvePoint>,
    info: &ClockClientClkVfPointsInfoV1,
    status: &ClockClientClkVfPointsStatusV3,
    mut control: ClockClientClkVfPointsControlV1,
    (min_offset_mhz, max_offset_mhz): (i32, i32),
) -> anyhow::Result<ClockClientClkVfPointsControlV1> {
    let point_count = point_count_from_mask(info.vf_points_mask);

    for (index, configured_point) in curve {
        let i = usize::from(*index);

        if i >= point_count || !vf_curve_point_is_editable(info.vf_points[i]) {
            bail!("Point {i} is not configurable on this device");
        }

        if let Some(configured_mv) = configured_point.voltage {
            let current_mv = status.vf_points[i].voltage_uv / 1000;
            ensure!(
                configured_mv == current_mv,
                "Voltage is immutable - point {i} is at {current_mv}mV but was configured as {configured_mv}mV"
            );
        }

        let offset_mhz = configured_point.clockspeed_offset;
        let base_freq_mhz = vf_curve_point_base_freq_khz(status, &control, i) / 1000;

        let point_min_offset_mhz = cmp::min(min_offset_mhz, -base_freq_mhz);
        ensure!(
            (point_min_offset_mhz..=max_offset_mhz).contains(&offset_mhz),
            "Configured offset {offset_mhz}MHz for point {i} is outside of the allowed range {point_min_offset_mhz}..={max_offset_mhz}"
        );
        let offset_mhz = offset_mhz.max(1 - base_freq_mhz);

        trace!("writing offset {offset_mhz}MHz to point {i}");

        control.vf_points[i].data.prog.freq_offset_khz = offset_mhz * 1000;
    }

    Ok(control)
}

fn point_count_from_mask(mask: [u32; 8]) -> usize {
    let count: usize = mask.iter().map(|i| i.count_ones() as usize).sum();
    assert!(u8::try_from(count).is_ok());
    count
}

fn find_clock_domain(
    info: &ClockClkDomainsInfoV4,
    domain_id: NvGpuClockDomainId,
) -> Option<(usize, &ClockClkDomainInfoV4)> {
    (0..32).find_map(|index| {
        if info.domain_mask & (1 << index) == 0 {
            return None;
        }
        let domain = &info.domains[index];
        (domain.domain_id == domain_id as u32).then_some((index, domain))
    })
}

fn build_clock_domain_offsets(
    info: &ClockClkDomainsInfoV4,
    control: &ClockClkDomainsControlV2,
    arch: &DeviceArchitecture,
) -> Option<NvidiaClockDomains> {
    let mut domains = NvidiaClockDomains::default();

    for domain_id in [NvGpuClockDomainId::Xbar, NvGpuClockDomainId::Sys] {
        let Some((index, domain)) = find_clock_domain(info, domain_id) else {
            continue;
        };

        let Some((min_mhz, max_mhz)) = domain.freq_offset_range_mhz() else {
            debug!(
                "unsupported {domain_id} clock domain type {:#x}",
                domain.type_
            );
            continue;
        };

        let Some(freq_offset_khz) = control.domains[index].freq_offset_khz(domain.type_) else {
            continue;
        };

        let clock_offset = NvidiaClockOffset {
            current: freq_offset_khz / 1000,
            default: 0,
            min: min_mhz,
            max: max_mhz,
        };
        let voltage_offset = (arch.as_c() >= DeviceArchitecture::Blackwell.as_c())
            .then(|| control.domains[index].rail1_voltage_offset_uv(domain.type_))
            .flatten()
            .map(|voltage_offset_uv| NvidiaVoltageOffset {
                current: voltage_offset_uv / 1000,
                default: 0,
                min: *DOMAIN_VOLTAGE_OFFSET_RANGE_MV.start(),
                max: *DOMAIN_VOLTAGE_OFFSET_RANGE_MV.end(),
            });

        match domain_id {
            NvGpuClockDomainId::Xbar => {
                domains.xbar_clock_offset = Some(clock_offset);
                domains.xbar_voltage_offset = voltage_offset;
            }
            NvGpuClockDomainId::Sys => {
                domains.sys_clock_offset = Some(clock_offset);
                domains.sys_voltage_offset = voltage_offset;
            }
            _ => unreachable!(),
        }
    }

    (domains != NvidiaClockDomains::default()).then_some(domains)
}

fn clock_domain_offsets(
    domains: NvidiaClockDomainsConfig,
) -> [(NvGpuClockDomainId, Option<i32>, Option<i32>); 2] {
    [
        (
            NvGpuClockDomainId::Xbar,
            domains.xbar_clock_offset,
            domains.xbar_voltage_offset,
        ),
        (
            NvGpuClockDomainId::Sys,
            domains.sys_clock_offset,
            domains.sys_voltage_offset,
        ),
    ]
}

fn available_domain_offsets(
    available: &NvidiaClockDomains,
    domain_id: NvGpuClockDomainId,
) -> (Option<NvidiaClockOffset>, Option<NvidiaVoltageOffset>) {
    match domain_id {
        NvGpuClockDomainId::Xbar => (available.xbar_clock_offset, available.xbar_voltage_offset),
        NvGpuClockDomainId::Sys => (available.sys_clock_offset, available.sys_voltage_offset),
        _ => unreachable!(),
    }
}

fn build_clock_domains_control(
    info: &ClockClkDomainsInfoV4,
    mut control: ClockClkDomainsControlV2,
    available: &NvidiaClockDomains,
    domains: NvidiaClockDomainsConfig,
) -> anyhow::Result<ClockClkDomainsControlV2> {
    // SetControl's mask only selects modified entries, because fixed domains may reject SetControl
    let mut set_mask = 0;

    for (domain_id, freq_offset_mhz, voltage_offset_mv) in clock_domain_offsets(domains) {
        if freq_offset_mhz.is_none() && voltage_offset_mv.is_none() {
            continue;
        }

        let (index, domain) = find_clock_domain(info, domain_id)
            .ok_or_else(|| anyhow!("{domain_id} clock domain is not available on this GPU"))?;
        let (available_clock, available_voltage) = available_domain_offsets(available, domain_id);

        if let Some(freq_mhz) = freq_offset_mhz {
            let available_clock = available_clock
                .ok_or_else(|| anyhow!("{domain_id} clock offset is not supported on this GPU"))?;
            ensure!(
                (available_clock.min..=available_clock.max).contains(&freq_mhz),
                "Configured {domain_id} clock offset {freq_mhz}MHz is outside of the allowed range {}..={}",
                available_clock.min,
                available_clock.max
            );
            control.domains[index].set_freq_offset_khz(domain.type_, freq_mhz * 1000);
        }

        if let Some(voltage_mv) = voltage_offset_mv {
            let available_voltage = available_voltage.ok_or_else(|| {
                anyhow!("{domain_id} voltage offset is not supported on this GPU")
            })?;
            ensure!(
                (available_voltage.min..=available_voltage.max).contains(&voltage_mv),
                "Configured {domain_id} voltage offset {voltage_mv}mV is outside of the allowed range {}..={}",
                available_voltage.min,
                available_voltage.max
            );
            control.domains[index].set_rail1_voltage_offset_uv(domain.type_, voltage_mv * 1000);
        }

        set_mask |= 1 << index;
    }

    control.domain_mask = set_mask;
    Ok(control)
}

fn verify_clock_domains_control(
    info: &ClockClkDomainsInfoV4,
    actual: &ClockClkDomainsControlV2,
    domains: NvidiaClockDomainsConfig,
) -> anyhow::Result<()> {
    for (domain_id, freq_offset_mhz, voltage_offset_mv) in clock_domain_offsets(domains) {
        if freq_offset_mhz.is_none() && voltage_offset_mv.is_none() {
            continue;
        }

        let (index, domain) = find_clock_domain(info, domain_id)
            .ok_or_else(|| anyhow!("{domain_id} clock domain is not available on this GPU"))?;

        if let Some(freq_mhz) = freq_offset_mhz {
            let actual_khz = actual.domains[index]
                .freq_offset_khz(domain.type_)
                .ok_or_else(|| {
                    anyhow!(
                        "Unsupported {domain_id} clock domain type {:#x}",
                        domain.type_
                    )
                })?;
            ensure!(
                actual_khz == freq_mhz * 1000,
                "{domain_id} clock offset was not applied: requested {freq_mhz}MHz, driver reports {}MHz",
                actual_khz / 1000
            );
        }

        if let Some(voltage_mv) = voltage_offset_mv {
            let actual_uv = actual.domains[index]
                .rail1_voltage_offset_uv(domain.type_)
                .ok_or_else(|| {
                    anyhow!(
                        "Unsupported {domain_id} clock domain type {:#x}",
                        domain.type_
                    )
                })?;
            ensure!(
                actual_uv == voltage_mv * 1000,
                "{domain_id} voltage offset was not applied: requested {voltage_mv}mV, driver reports {}mV",
                actual_uv / 1000
            );
        }
    }

    Ok(())
}

fn build_clock_domains_reset_control(
    info: &ClockClkDomainsInfoV4,
    mut control: ClockClkDomainsControlV2,
    available: &NvidiaClockDomains,
) -> Option<ClockClkDomainsControlV2> {
    let mut set_mask = 0;

    for domain_id in [NvGpuClockDomainId::Xbar, NvGpuClockDomainId::Sys] {
        let Some((index, domain)) = find_clock_domain(info, domain_id) else {
            continue;
        };
        let (available_clock, available_voltage) = available_domain_offsets(available, domain_id);

        let mut modified = false;
        if available_clock.is_some()
            && control.domains[index]
                .freq_offset_khz(domain.type_)
                .is_some_and(|freq| freq != 0)
        {
            control.domains[index].set_freq_offset_khz(domain.type_, 0);
            modified = true;
        }
        if available_voltage.is_some()
            && control.domains[index]
                .rail1_voltage_offset_uv(domain.type_)
                .is_some_and(|voltage| voltage != 0)
        {
            control.domains[index].set_rail1_voltage_offset_uv(domain.type_, 0);
            modified = true;
        }

        if modified {
            set_mask |= 1 << index;
        }
    }

    if set_mask == 0 {
        None
    } else {
        control.domain_mask = set_mask;
        Some(control)
    }
}

fn average_fan_value<E>(
    num_fans: u32,
    mut get_value: impl FnMut(u32) -> Result<u32, E>,
) -> Option<u32> {
    let mut sum: u32 = 0;
    let mut count: u32 = 0;

    for idx in 0..num_fans {
        if let Ok(value) = get_value(idx) {
            sum = sum.saturating_add(value);
            count += 1;
        }
    }

    (count > 0).then(|| sum / count)
}

fn apply_power_mizer_mode(
    device: &mut Device<'_>,
    configured_mode: Option<PowerMizerMode>,
) -> anyhow::Result<()> {
    let mode_info = match device.power_mizer_mode() {
        Ok(info) => info,
        Err(
            NvmlError::NotSupported
            | NvmlError::FunctionNotFound
            | NvmlError::FailedToLoadSymbol(_),
        ) if configured_mode.is_none() => return Ok(()),
        Err(err) => return Err(err).context("Could not get PowerMizer mode"),
    };
    let mode = configured_mode.unwrap_or(PowerMizerMode::Auto);
    let supported = supported_power_mizer_modes(mode_info.supported);

    if !supported.contains(&mode) {
        bail!("PowerMizer mode {mode:?} is not supported by this GPU");
    }

    if mode_info.current == mode {
        return Ok(());
    }

    debug!("setting PowerMizer mode to {mode:?}");
    device
        .set_power_mizer_mode(mode)
        .context("Could not set PowerMizer mode")?;

    Ok(())
}

fn supported_power_mizer_modes(modes: PowerMizerModes) -> Vec<PowerMizerMode> {
    [
        (PowerMizerMode::Auto, PowerMizerModes::AUTO),
        (PowerMizerMode::Adaptive, PowerMizerModes::ADAPTIVE),
        (
            PowerMizerMode::PreferMaximumPerformance,
            PowerMizerModes::PREFER_MAXIMUM_PERFORMANCE,
        ),
        (
            PowerMizerMode::PreferConsistentPerformance,
            PowerMizerModes::PREFER_CONSISTENT_PERFORMANCE,
        ),
    ]
    .into_iter()
    .filter_map(|(mode, flag)| modes.contains(flag).then_some(mode))
    .collect()
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn apply_power_cap(device: &mut Device<'_>, power_cap: Option<f64>) -> anyhow::Result<()> {
    if let Some(cap) = power_cap {
        let cap = (cap * 1000.0) as u32;

        let current_cap = device
            .power_management_limit()
            .context("Could not get current cap")?;

        if current_cap != cap {
            debug!("setting power cap to {cap}");
            device
                .set_power_management_limit(cap)
                .context("Could not set power cap")?;
        }
    } else {
        let current_cap = device.power_management_limit();
        let default_cap = device.power_management_limit_default();

        if let (Ok(current_cap), Ok(default_cap)) = (current_cap, default_cap)
            && current_cap != default_cap
        {
            debug!("resetting power cap to {default_cap}");
            device
                .set_power_management_limit(default_cap)
                .context("Could not reset power cap")?;
        }
    }

    Ok(())
}

fn active_pcie_link_speed(device: &Device<'_>) -> Option<String> {
    device
        .pcie_link_speed()
        .map(|v| {
            let mut output = format!("{} GT/s", v / 1000);
            if let Ok(link_gen) = device.current_pcie_link_gen() {
                let _ = write!(output, " Gen {link_gen}");
            }
            output
        })
        .ok()
}

impl GpuController for NvidiaGpuController {
    fn controller_type(&self) -> &'static str {
        "nvidia"
    }

    fn controller_info(&self) -> &CommonControllerInfo {
        &self.common
    }

    fn device_type(&self) -> DeviceType {
        // No clue what happens on Tegra chips
        DeviceType::Dedicated
    }

    fn friendly_name(&self) -> Option<String> {
        self.device()
            .name()
            .ok()
            .or_else(|| self.common.pci_info.device_pci_info.model.clone())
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

            let device = self.device();
            let driver_handle = self.driver_handle.as_ref();

            DeviceInfo {
                pci_info: Some(self.common.pci_info.clone()),
                api_info,
                driver: format!(
                    "nvidia {}",
                    self.nvml.sys_driver_version().unwrap_or_default()
                ), // NVML should always be "nvidia"
                vbios_version: device
                    .vbios_version()
                    .map_err(|err| error!("could not get VBIOS version: {err}"))
                    .ok(),
                link_info: LinkInfo {
                    current_width: device.current_pcie_link_width().map(|v| v.to_string()).ok(),
                    current_speed: active_pcie_link_speed(&device),
                    max_width: device.max_pcie_link_width().map(|v| v.to_string()).ok(),
                    max_speed: device
                        .max_pcie_link_speed()
                        .ok()
                        .and_then(|v| v.as_integer())
                        .map(|v| {
                            let mut output = format!("{} GT/s", v / 1000);
                            if let Ok(link_gen) = device.max_pcie_link_gen() {
                                let _ = write!(output, " Gen {link_gen}");
                            }
                            output
                        }),
                },
                drm_info: Some(DrmInfo {
                    device_name: device.name().ok(),
                    pci_revision_id: None,
                    family_name: device.architecture().map(|arch| arch.to_string()).ok(),
                    family_id: None,
                    asic_name: None,
                    chip_class: device.architecture().map(|arch| arch.to_string()).ok(),
                    compute_units: None,
                    streaming_multiprocessors: driver_handle.and_then(|handle| {
                        handle
                            .get_sm_count()
                            .inspect_err(|err| warn!("could not get SM count: {err:#}"))
                            .ok()
                    }),
                    cuda_cores: device.num_cores().ok(),
                    vram_type: driver_handle
                        .and_then(|handle| {
                            handle
                                .get_ram_type()
                                .inspect_err(|err| warn!("could not get VRAM type: {err:#}"))
                                .ok()
                        })
                        .map(str::to_owned),
                    vram_clock_ratio: 1.0,
                    isa: None,
                    vram_vendor: driver_handle
                        .and_then(|handle| {
                            handle
                                .get_ram_vendor()
                                .inspect_err(|err| warn!("could not get VRAM vendor: {err:#}"))
                                .ok()
                        })
                        .map(str::to_owned),
                    vram_bit_width: driver_handle.and_then(|handle| {
                        handle
                            .get_bus_width()
                            .inspect_err(|err| warn!("could not get VRAM bus width: {err:#}"))
                            .ok()
                    }),
                    vram_max_bw: None,
                    cache_info: driver_handle
                        .and_then(|handle| {
                            handle
                                .get_l2_cache_size()
                                .inspect_err(|err| warn!("could not get L2 cache size: {err:#}"))
                                .ok()
                        })
                        .map(|size| CacheInfo::Nvidia { l2: size }),
                    rop_info: driver_handle.as_ref().and_then(|handle| {
                        handle
                            .get_rop_info()
                            .inspect_err(|err| warn!("could not get ROP info: {err:#}"))
                            .ok()
                    }),
                    memory_info: device
                        .bar1_memory_info()
                        .map(|bar_info| DrmMemoryInfo {
                            cpu_accessible_used: bar_info.used,
                            cpu_accessible_total: bar_info.total,
                            resizeable_bar: device
                                .memory_info()
                                .ok()
                                .map(|memory_info| bar_info.total >= memory_info.total),
                        })
                        .ok(),
                    amd_ip_info: vec![],
                    intel: IntelDrmInfo::default(),
                    ..Default::default()
                }),
                vram_size: device.memory_info().ok().map(|info| info.total),
                flags: vec![
                    DeviceFlag::ConfigurableFanControl,
                    DeviceFlag::AutoFanThreshold,
                ],
            }
        })
    }

    #[allow(clippy::cast_precision_loss, clippy::too_many_lines)]
    fn get_stats(&self, gpu_config: Option<&GpuConfig>) -> DeviceStats {
        let device = self.device();

        let mut temps = IndexMap::new();

        if let Ok(temp) = device.temperature(TemperatureSensor::Gpu) {
            let crit = device
                .temperature_threshold(TemperatureThreshold::Shutdown)
                .map(|value| value as f32)
                .ok();

            let value = Temperature {
                current: Some(temp as f32),
                crit,
                crit_hyst: None,
            };

            temps.insert(
                TemperatureKey::Edge,
                TemperatureEntry {
                    value,
                    primary: true,
                    display_only: false,
                },
            );
        }

        let mut extra_clocks = [
            ("SM", device.clock_info(Clock::SM)),
            ("Video", device.clock_info(Clock::Video)),
        ]
        .into_iter()
        .filter_map(|(name, value)| Some((name.to_owned(), u64::from(value.ok()?))))
        .collect::<IndexMap<String, u64>>();

        let mut voltage = None;

        if let Some((nvapi, handle)) = self.nvapi.as_ref() {
            let arch = device.architecture().ok();

            unsafe {
                if let Some(thermals_info) = &self.nvapi_thermals_info
                    && let Ok(thermals) =
                        nvapi.therm_channel_get_status(*handle, thermals_info.mask())
                {
                    if let Some(hotspot) = nvapi.read_hotspot(
                        &thermals,
                        thermals_info.hotspot_channel(),
                        *handle,
                        arch.as_ref(),
                    ) {
                        temps.insert(
                            TemperatureKey::Junction,
                            TemperatureEntry {
                                value: Temperature {
                                    current: Some(hotspot as f32),
                                    crit: None,
                                    crit_hyst: None,
                                },
                                primary: true,
                                display_only: false,
                            },
                        );
                    }

                    let vram_type = self
                        .driver_handle
                        .as_ref()
                        .and_then(|driver| driver.get_ram_type().ok());

                    if let Some(vram) = thermals_info
                        .vram_channel()
                        .and_then(|channel| thermals.get_value(channel))
                    {
                        temps.insert(
                            TemperatureKey::Mem,
                            TemperatureEntry {
                                value: Temperature {
                                    current: Some(vram as f32),
                                    crit: None,
                                    crit_hyst: None,
                                },
                                primary: true,
                                display_only: false,
                            },
                        );
                    }

                    match nvapi.read_vram_temps(*handle, vram_type) {
                        Ok(sensors) => {
                            for (label, value) in sensors {
                                temps.insert(
                                    TemperatureKey::Other(format!("VRAM Chip {label}")),
                                    TemperatureEntry {
                                        value: Temperature {
                                            current: Some(value as f32),
                                            crit: None,
                                            crit_hyst: None,
                                        },
                                        primary: false,
                                        display_only: true,
                                    },
                                );
                            }
                        }
                        Err(err) => {
                            warn!("could not read VRAM sensors: {err:#}");
                        }
                    }
                }

                if let Ok(value) = nvapi.client_volt_rails_get_status(*handle) {
                    voltage = Some(u64::from(value) / 1000);
                }

                if let Ok(clocks) = nvapi.get_all_clocks(*handle) {
                    for domain in NvGpuClockDomainId::EXTRA {
                        if let Some(info) = clocks.get_domain(domain) {
                            extra_clocks
                                .insert(domain.to_string(), u64::from(info.frequency) / 1000);
                        }
                    }
                }
            }
        }

        let fan_settings = gpu_config.and_then(|config| config.fan_control_settings.as_ref());

        let num_fans = device.num_fans().unwrap_or(0);

        let (pwm_current, speed_current) = if num_fans == 0 {
            (None, None)
        } else {
            let pwm_current = average_fan_value(num_fans, |idx| device.fan_speed(idx))
                .map(|avg_speed| (avg_speed as f32 / 100.0).min(1.0));

            let speed_current = average_fan_value(num_fans, |idx| device.fan_speed_rpm(idx));

            (pwm_current, speed_current)
        };

        let vram = device
            .memory_info()
            .map(|info| VramStats {
                total: Some(info.total),
                used: Some(info.used),
                gtt_total_usable: None,
                gtt_used: None,
            })
            .unwrap_or_default();

        let active_pstate = device
            .performance_state()
            .map(|pstate| {
                PowerLevelId::Index(
                    pstate
                        .as_c()
                        .try_into()
                        .expect("Power state always fits in u8"),
                )
            })
            .ok();

        let fan_range = device.min_max_fan_speed().ok();
        let power_mizer_info = device.power_mizer_mode().ok();
        let power_constraints = device.power_management_limit_constraints().ok();

        DeviceStats {
            temps,
            fan: FanStats {
                control_enabled: gpu_config.is_some_and(|config| config.fan_control_enabled),
                control_mode: fan_settings.map(|settings| settings.mode),
                static_speed: fan_settings.and_then(|settings| settings.static_speed),
                curve: fan_settings
                    .and_then(|settings| settings.curve.as_ref().map(|curve| curve.0.clone())),
                spindown_delay_ms: fan_settings.and_then(|settings| settings.spindown_delay_ms),
                change_threshold: fan_settings.and_then(|settings| settings.change_threshold),
                auto_threshold: fan_settings.and_then(|settings| settings.auto_threshold),
                temperature_key: fan_settings.and_then(|settings| settings.temperature_key.clone()),
                speed_current,
                speed_max: None,
                speed_min: None,
                pwm_current,
                pwm_max: fan_range.map(|(_, max)| max as f32 / 100.0),
                pwm_min: fan_range.map(|(min, _)| min as f32 / 100.0),
                temperature_range: None,
                pmfw_info: PmfwInfo::default(),
            },
            nvidia_thermal_info: self.get_nvidia_thermal_info(),
            active_power_mizer_mode: power_mizer_info.as_ref().map(|info| info.current),
            supported_power_mizer_modes: power_mizer_info
                .map(|info| supported_power_mizer_modes(info.supported)),
            power: PowerStats {
                average: None,
                current: device.power_usage().map(|mw| f64::from(mw) / 1000.0).ok(),
                cap_current: device
                    .power_management_limit()
                    .map(|mw| f64::from(mw) / 1000.0)
                    .ok(),
                cap_max: power_constraints
                    .as_ref()
                    .map(|constraints| f64::from(constraints.max_limit) / 1000.0),
                cap_min: power_constraints
                    .as_ref()
                    .map(|constraints| f64::from(constraints.min_limit) / 1000.0),
                cap_default: device
                    .power_management_limit_default()
                    .map(|mw| f64::from(mw) / 1000.0)
                    .ok(),
                sensors: HashMap::new(),
            },
            busy_percent: device
                .utilization_rates()
                .map(|utilization| u8::try_from(utilization.gpu).expect("Invalid percentage"))
                .ok(),
            vram,
            clockspeed: ClockspeedStats {
                gpu_clockspeed: device.clock_info(Clock::Graphics).map(Into::into).ok(),
                vram_clockspeed: device.clock_info(Clock::Memory).map(Into::into).ok(),
                target_gpu_clockspeed: None,
                sensors: extra_clocks,
            },
            throttle_info: device.current_throttle_reasons().ok().map(|reasons| {
                reasons
                    .iter()
                    .filter(|reason| *reason != ThrottleReasons::GPU_IDLE)
                    .map(|reason| {
                        let mut name = String::new();
                        bitflags::parser::to_writer(&reason, &mut name).unwrap();
                        (name, vec![])
                    })
                    .collect()
            }),
            voltage: VoltageStats {
                gpu: voltage,
                ..Default::default()
            },
            performance_level: None,
            active_power_states: active_pstate.map(|active_pstate| ActivePowerStates {
                core: Some(active_pstate),
                memory: Some(active_pstate),
                pcie: None,
            }),
            active_pcie_link_speed: active_pcie_link_speed(&device),
        }
    }

    #[allow(clippy::cast_possible_wrap)]
    fn get_clocks_info(&self, _gpu_config: Option<&GpuConfig>) -> anyhow::Result<ClocksInfo> {
        let device = self.device();

        let mut gpu_offsets = IndexMap::new();
        let mut mem_offsets = IndexMap::new();
        let mut gpu_clock_range = None;
        let mut vram_clock_range = None;

        let supported_pstates = device.supported_performance_states()?;

        let mut clock_types = [
            (Clock::Graphics, &mut gpu_offsets, &mut gpu_clock_range),
            (Clock::Memory, &mut mem_offsets, &mut vram_clock_range),
        ];

        for pstate in supported_pstates.iter().rev() {
            for (clock_type, offsets, clock_range) in &mut clock_types {
                if let Ok(offset) = device.clock_offset(*clock_type, *pstate) {
                    let mut offset = NvidiaClockOffset {
                        current: offset.clock_offset_mhz,
                        default: 0,
                        min: offset.min_clock_offset_mhz,
                        max: offset.max_clock_offset_mhz,
                    };

                    // On some driver versions, the applied offset values are not reported.
                    // In these scenarios we must store them manually for reporting.
                    if offset.current == 0
                        && let Some(applied_offsets) =
                            self.last_applied_offsets.borrow().get(clock_type)
                        && let Some(applied_offset) = applied_offsets.get(pstate)
                    {
                        offset.current = *applied_offset;
                    }

                    offsets.insert(pstate.as_c(), offset);
                }

                // Find min and max clockspeeds from any pstate
                if let Ok((pstate_min, pstate_max)) =
                    device.min_max_clock_of_pstate(*clock_type, *pstate)
                {
                    match clock_range {
                        Some((current_min, current_max)) => {
                            *current_min = cmp::min(*current_min, pstate_min);
                            *current_max = cmp::max(*current_max, pstate_max);
                        }
                        None => {
                            **clock_range = Some((pstate_min, pstate_max));
                        }
                    }
                }
            }
        }

        let gpu_vf_curve = self
            .get_vf_curve()
            .inspect_err(|err| warn!("could not get VF curve: {err:#}"))
            .unwrap_or_default();

        let voltage_boost = self
            .get_voltage_boost()
            .inspect_err(|err| warn!("could not get voltage boost: {err:#}"))
            .ok();

        let clock_domains = self.nvapi.as_ref().and_then(|(nvapi, handle)| {
            self.get_clock_domain_offsets(nvapi, *handle)
                .inspect_err(|err| warn!("could not get clock domain offsets: {err:#}"))
                .ok()
                .flatten()
                .map(|(_, _, domains)| domains)
        });

        let table = NvidiaClocksTable {
            gpu_offsets,
            mem_offsets,
            clock_domains,
            gpu_locked_clocks: *self.last_applied_gpu_locked_clocks.borrow(),
            vram_locked_clocks: *self.last_applied_vram_locked_clocks.borrow(),
            gpu_clock_range,
            vram_clock_range,
            gpu_vf_curve,
            voltage_boost,
        };

        Ok(ClocksInfo {
            table: Some(ClocksTable::Nvidia(table)),
            ..Default::default()
        })
    }

    fn get_power_states(&self, _gpu_config: Option<&GpuConfig>) -> PowerStates {
        self.try_get_power_states().unwrap_or_else(|err| {
            warn!("could not get pstates info: {err:#}");
            PowerStates::default()
        })
    }

    fn get_power_profile_modes(&self) -> anyhow::Result<PowerProfileModesTable> {
        Err(anyhow!("Not supported on Nvidia"))
    }

    fn vbios_dump(&self) -> anyhow::Result<Vec<u8>> {
        Err(anyhow!("Not supported on Nvidia"))
    }

    #[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
    fn apply_config<'a>(&'a self, config: &'a GpuConfig) -> LocalBoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async {
            let mut device = self.device();

            apply_power_cap(&mut device, config.power_cap)?;
            apply_power_mizer_mode(&mut device, config.power_mizer_mode)?;

            self.reset_clocks()?;

            let clocks = &config.clocks_configuration;

            match (clocks.min_core_clock, clocks.max_core_clock) {
                (Some(min), Some(max)) => {
                    debug!("applying GPU locked clocks: {min}..{max}");
                    device
                        .set_gpu_locked_clocks(GpuLockedClocksSetting::Numeric {
                            min_clock_mhz: min as u32,
                            max_clock_mhz: max as u32,
                        })
                        .context("Could not apply GPU locked clocks")?;
                    self.last_applied_gpu_locked_clocks
                        .replace(Some((min as u32, max as u32)));
                }
                (None, None) => (),
                _ => bail!("Min and max GPU clock must be set together"),
            }

            match (clocks.min_memory_clock, clocks.max_memory_clock) {
                (Some(min), Some(max)) => {
                    debug!("applying VRAM locked clocks: {min}..{max}");
                    device
                        .set_mem_locked_clocks(min as u32, max as u32)
                        .context("Could not apply VRAM locked clocks")?;
                    self.last_applied_vram_locked_clocks
                        .replace(Some((min as u32, max as u32)));
                }
                (None, None) => (),
                _ => bail!("Min and max VRAM clock must be set together"),
            }

            for (pstate, offset) in &clocks.gpu_clock_offsets {
                let pstate = PerformanceState::try_from(*pstate)
                    .map_err(|_| anyhow!("Invalid pstate '{pstate}'"))?;
                debug!("applying offset {offset} for GPU pstate {pstate:?}");
                device
                    .set_clock_offset(Clock::Graphics, pstate, *offset)
                    .with_context(|| {
                        format!("Could not set clock offset {offset} for GPU pstate {pstate:?}")
                    })?;

                self.last_applied_offsets
                    .borrow_mut()
                    .entry(Clock::Graphics)
                    .or_default()
                    .insert(pstate, *offset);
            }

            for (pstate, offset) in &clocks.mem_clock_offsets {
                let pstate = PerformanceState::try_from(*pstate)
                    .map_err(|_| anyhow!("Invalid pstate '{pstate}'"))?;
                debug!("applying offset {offset} for VRAM pstate {pstate:?}");
                device
                    .set_clock_offset(Clock::Memory, pstate, *offset)
                    .with_context(|| {
                        format!("Could not set clock offset {offset} for VRAM pstate {pstate:?}")
                    })?;

                self.last_applied_offsets
                    .borrow_mut()
                    .entry(Clock::Memory)
                    .or_default()
                    .insert(pstate, *offset);
            }

            if !clocks.nvidia_gpu_vf_curve.is_empty() {
                self.apply_vf_curve(&clocks.nvidia_gpu_vf_curve)
                    .context("Could not apply VF curve")?;
            }

            if !clocks.nvidia_clock_domains.is_empty()
                && let Err(err) = self.apply_clock_domain_offsets(clocks.nvidia_clock_domains)
            {
                warn!("could not apply clock domain offsets: {err:#}");

                if self.clock_domain_offsets_written.get()
                    && let Err(err) = self.reset_clock_domain_offsets()
                {
                    warn!("could not reset clock domain offsets: {err:#}");
                }
            }

            if let Some(percent) = clocks.voltage_boost
                && let Err(err) = self.apply_voltage_boost(percent)
            {
                warn!("could not apply voltage boost: {err:#}");

                if self.voltage_boost_written.get()
                    && let Err(err) = self.reset_voltage_boost()
                {
                    warn!("could not reset voltage boost: {err:#}");
                }
            }

            if config.fan_control_enabled {
                let settings = config
                    .fan_control_settings
                    .as_ref()
                    .context("Fan control enabled with no settings")?;
                match settings.mode {
                    FanControlMode::Static => {
                        self.stop_fan_control()
                            .await
                            .context("Could not reset fan control")?;

                        #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
                        let speed = (settings
                            .static_speed
                            .context("Static fan speed not provided")?
                            * 100.0) as u32;

                        let fan_count = device.num_fans().context("Could not get fan count")?;
                        for fan in 0..fan_count {
                            device
                                .set_fan_speed(fan, speed)
                                .context("Could not reset fan speed to default")?;
                        }
                    }

                    FanControlMode::Curve => {
                        let curve = settings.curve.as_ref().context("Fan curve not provided")?;
                        if curve.0.is_empty() {
                            bail!("Cannot use empty fan curve");
                        }
                        let (min_speed, max_speed) = device
                            .min_max_fan_speed()
                            .context("Could not get fan speed range")?;

                        for point in curve.0.values() {
                            #[allow(clippy::cast_possible_truncation)]
                            if !(min_speed..=max_speed).contains(&((*point * 100.0) as u32)) {
                                bail!(
                                    "Fan speed {}% outside of the allowed range {min_speed}% to {max_speed}%",
                                    point * 100.0
                                );
                            }
                        }

                        self.start_curve_fan_control_task(curve.clone(), settings.clone())
                            .await?;
                    }
                }
            } else {
                self.stop_fan_control()
                    .await
                    .context("Could not reset fan control")?;
            }

            if let Some(target_temp_info) = self.get_target_temp()
                && let Some((min, max)) = target_temp_info.allowed_range
            {
                if let Some(target_temp) = config.nvidia_thermal_options.target_temperature {
                    let target_temp = target_temp.clamp(min, max);

                    if target_temp_info.current != target_temp {
                        debug!("setting target temperature to {target_temp}");
                        if let Err(err) = device.set_temperature_threshold(
                            TemperatureThreshold::AcousticCurr,
                            target_temp.cast_signed(),
                        ) {
                            warn!("Could not set target temperature: {err:#}");
                        }
                    }
                } else if let Err(err) = self.reset_target_temp() {
                    warn!("could not reset target temperature: {err:#}");
                }
            }

            Ok(())
        })
    }

    fn reset_clocks(&self) -> anyhow::Result<()> {
        let mut device = self.device();

        if let Ok(supported_pstates) = device.supported_performance_states() {
            for pstate in supported_pstates {
                for clock_type in [Clock::Graphics, Clock::Memory] {
                    if let Ok(current_offset) = device.clock_offset(clock_type, pstate)
                        && (current_offset.clock_offset_mhz != 0
                            || self
                                .last_applied_offsets
                                .borrow()
                                .get(&clock_type)
                                .and_then(|applied_offsets| applied_offsets.get(&pstate))
                                .is_some_and(|offset| *offset != 0))
                    {
                        debug!("resetting clock offset for {clock_type:?} pstate {pstate:?}");
                        if let Err(err) = device.set_clock_offset(clock_type, pstate, 0) {
                            warn!("could not reset {clock_type:?} pstate {pstate:?}: {err:#}");
                        }
                    }

                    if let Some(applied_offsets) =
                        self.last_applied_offsets.borrow_mut().get_mut(&clock_type)
                    {
                        applied_offsets.remove(&pstate);
                    }
                }
            }
        }

        if self.last_applied_gpu_locked_clocks.borrow().is_some() {
            device
                .reset_gpu_locked_clocks()
                .context("Could not reset locked GPU clocks")?;
            self.last_applied_gpu_locked_clocks.take();
        }

        if self.last_applied_vram_locked_clocks.borrow().is_some() {
            device
                .reset_mem_locked_clocks()
                .context("Could not reset locked GPU clocks")?;
            self.last_applied_vram_locked_clocks.take();
        }

        if self.vf_curve_written.get() {
            self.reset_vf_curve().context("Could not reset VF curve")?;
        }

        if self.voltage_boost_written.get() {
            self.reset_voltage_boost()
                .context("Could not reset voltage boost")?;
        }

        if self.clock_domain_offsets_written.get() {
            self.reset_clock_domain_offsets()
                .context("Could not reset clock domain offsets")?;
        }

        Ok(())
    }

    fn cleanup(&self) -> LocalBoxFuture<'_, ()> {
        async {
            if let Some((fan_notify, fan_handle)) = self.fan_control_handle.take() {
                debug!("sending stop notification to old fan control task");
                fan_notify.notify_one();
                fan_handle.await.unwrap();
                debug!("finished controller cleanup");
            }
        }
        .boxed_local()
    }

    fn process_list(&self) -> anyhow::Result<ProcessList> {
        fn map_process(
            process: &nvml_wrapper::struct_wrappers::device::ProcessInfo,
            process_type: ProcessType,
        ) -> ProcessInfo {
            #[allow(clippy::cast_possible_wrap)]
            let (name, args) = resolve_process_name((process.pid as i32).into())
                .unwrap_or_else(|_| ("<Unknown>".to_owned(), String::new()));

            ProcessInfo {
                name,
                args,
                memory_used: match process.used_gpu_memory {
                    UsedGpuMemory::Used(size) => size,
                    UsedGpuMemory::Unavailable => 0,
                },
                types: vec![process_type],
                util: SUPPORTED_UTIL_TYPES.iter().map(|util| (*util, 0)).collect(),
            }
        }

        let device = self.device();

        let mut processes = BTreeMap::new();

        for process in device
            .running_graphics_processes()
            .context("Could not get graphics processes")?
        {
            processes.insert(process.pid, map_process(&process, ProcessType::Graphics));
        }

        for process in device
            .running_compute_processes()
            .context("Could not get compute processes")?
        {
            match processes.entry(process.pid) {
                Entry::Vacant(entry) => {
                    entry.insert(map_process(&process, ProcessType::Compute));
                }
                Entry::Occupied(mut entry) => {
                    entry.get_mut().types.push(ProcessType::Compute);
                }
            }
        }

        match device.process_utilization_stats(self.last_util_timestamp.get()) {
            Ok(stats) => {
                if let Some(stat) = stats.first() {
                    self.last_util_timestamp.set(Some(stat.timestamp));
                }

                for stat in stats {
                    if let Some(info) = processes.get_mut(&stat.pid) {
                        info.util
                            .insert(ProcessUtilizationType::Graphics, stat.sm_util);
                        info.util
                            .insert(ProcessUtilizationType::Memory, stat.mem_util);
                        info.util
                            .insert(ProcessUtilizationType::Encode, stat.enc_util);
                        info.util
                            .insert(ProcessUtilizationType::Decode, stat.dec_util);
                    }
                }
            }
            Err(NvmlError::NotFound) => (),
            Err(err) => {
                error!("could not get process util stats: {err}");
            }
        }
        Ok(ProcessList {
            processes,
            supported_util_types: SUPPORTED_UTIL_TYPES.iter().copied().collect(),
        })
    }

    #[cfg(feature = "display-info")]
    fn populate_displays_info(&self, info: &mut lact_schema::DisplaysInfo) -> anyhow::Result<()> {
        use lact_schema::DisplayConnector;
        use std::os::fd::AsRawFd as _;

        if let Some(handle) = &self.driver_handle {
            let drm_file = self
                .common
                .open_drm_render()
                .context("Could not open DRM file")?;

            for (key, display_info) in &mut info.displays {
                match driver::connector_id_to_display_id(
                    display_info.connector_id,
                    drm_file.as_raw_fd(),
                ) {
                    Ok(display_id) => {
                        if let DisplayConnector::DisplayPort {
                            lanes, bandwidth, ..
                        } = &mut display_info.connector_type
                        {
                            match handle.get_dp_link_config(display_id) {
                                Ok(params) => {
                                    *lanes = Some(params.laneCount.try_into()?);
                                    *bandwidth = Some(if params.linkBW != 0 {
                                        crate::server::display::dp1_rate_to_bandwidth(params.linkBW)
                                    } else {
                                        crate::server::display::dp2_rate_to_bandwidth(
                                            params.dp2LinkBW,
                                        )
                                    });
                                }
                                Err(err) => {
                                    warn!("could not fetch DP info for display {key}: {err:#}");
                                }
                            }
                        }
                    }
                    Err(err) => {
                        warn!(
                            "could not resolve display '{key}' into the driver display id: {err:#}"
                        );
                    }
                }
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CLOCK_CLIENT_CLK_VF_POINT_TYPE_PROG, ClockClientClkVfPointInfoV1,
        ClockClientClkVfPointsControlV1, ClockClientClkVfPointsInfoV1,
        ClockClientClkVfPointsStatusV3, build_curve_control, build_vf_curve,
    };
    use indexmap::IndexMap;
    use lact_schema::config::NvidiaCurvePoint;

    const OFFSET_RANGE: (i32, i32) = (-1000, 1000);

    #[derive(Clone, Copy)]
    struct TestPoint {
        voltage_mv: u32,
        base_freq_mhz: u32,
        offset_mhz: i32,
        /// Difference between the materialized frequency and `base + offset`
        correction_mhz: i32,
    }

    impl TestPoint {
        fn new(voltage_mv: u32, base_freq_mhz: u32, offset_mhz: i32) -> Self {
            Self {
                voltage_mv,
                base_freq_mhz,
                offset_mhz,
                correction_mhz: 0,
            }
        }

        fn with_correction(mut self, correction_mhz: i32) -> Self {
            self.correction_mhz = correction_mhz;
            self
        }
    }

    fn tables(
        points: &[TestPoint],
        base_tuple_supported: bool,
    ) -> (
        ClockClientClkVfPointsInfoV1,
        ClockClientClkVfPointsStatusV3,
        ClockClientClkVfPointsControlV1,
    ) {
        let mut info = ClockClientClkVfPointsInfoV1::default();
        let mut status = ClockClientClkVfPointsStatusV3::default();
        let mut control = ClockClientClkVfPointsControlV1::default();

        status.b_vf_tuple_base_supported = u8::from(base_tuple_supported);

        for (i, point) in points.iter().enumerate() {
            info.vf_points_mask[i / 32] |= 1 << (i % 32);

            info.vf_points[i] = ClockClientClkVfPointInfoV1 {
                type_: CLOCK_CLIENT_CLK_VF_POINT_TYPE_PROG,
                b_voltage_based: 1,
                rsvd: [0; 16],
            };

            let materialized_mhz =
                point.base_freq_mhz.cast_signed() + point.offset_mhz + point.correction_mhz;

            status.vf_points[i].voltage_uv = point.voltage_mv * 1000;
            status.vf_points[i].freq_khz = (materialized_mhz * 1000).cast_unsigned();
            status.vf_points[i].vf_tuple_base.voltage_uv = point.voltage_mv * 1000;
            status.vf_points[i].vf_tuple_base.freq_khz = point.base_freq_mhz * 1000;

            control.vf_points[i].data.prog.freq_offset_khz = point.offset_mhz * 1000;
        }

        (info, status, control)
    }

    fn written_offsets(control: &ClockClientClkVfPointsControlV1, count: usize) -> Vec<i32> {
        (0..count)
            .map(|i| unsafe { control.vf_points[i].data.prog.freq_offset_khz })
            .collect()
    }

    fn offset_curve(points: &[(u8, i32)]) -> IndexMap<u8, NvidiaCurvePoint> {
        points
            .iter()
            .map(|(index, offset)| {
                (
                    *index,
                    NvidiaCurvePoint {
                        clockspeed_offset: *offset,
                        voltage: None,
                    },
                )
            })
            .collect()
    }

    #[test]
    fn reports_offset_and_base_from_the_tables() {
        let points = [
            TestPoint::new(450, 270, 90),
            TestPoint::new(1195, 2880, -60).with_correction(15),
        ];
        let (info, status, control) = tables(&points, true);

        let curve = build_vf_curve(&info, &status, &control);

        assert_eq!(2, curve.len());

        assert_eq!(0, curve[0].index);
        assert_eq!(450, curve[0].voltage);
        assert_eq!(270, curve[0].base_freq);
        assert_eq!(90, curve[0].freq_offset);
        assert_eq!(360, curve[0].freq);

        assert_eq!(2880, curve[1].base_freq);
        assert_eq!(-60, curve[1].freq_offset);
        assert_eq!(2835, curve[1].freq);
    }

    #[test]
    fn derives_base_from_the_offset_without_the_base_tuple() {
        let points = [TestPoint::new(450, 270, 90), TestPoint::new(600, 1000, -45)];
        let (info, status, control) = tables(&points, false);

        let curve = build_vf_curve(&info, &status, &control);

        assert_eq!(270, curve[0].base_freq);
        assert_eq!(90, curve[0].freq_offset);
        assert_eq!(1000, curve[1].base_freq);
        assert_eq!(-45, curve[1].freq_offset);
    }

    #[test]
    fn skips_non_editable_points() {
        let points = [TestPoint::new(450, 270, 90), TestPoint::new(600, 1000, 0)];
        let (mut info, status, control) = tables(&points, true);
        info.vf_points[0].b_voltage_based = 0;

        let curve = build_vf_curve(&info, &status, &control);

        assert_eq!(1, curve.len());
        assert_eq!(1, curve[0].index);
    }

    #[test]
    fn keeps_the_offsets_of_unconfigured_points() {
        let points = [TestPoint::new(450, 270, 90), TestPoint::new(600, 1000, 45)];
        let (info, status, control) = tables(&points, true);

        let result = build_curve_control(
            &offset_curve(&[(0, -15)]),
            &info,
            &status,
            control,
            OFFSET_RANGE,
        )
        .expect("apply failed");

        assert_eq!(vec![-15_000, 45_000], written_offsets(&result, 2));
    }

    #[test]
    fn rejects_an_offset_outside_of_the_range() {
        let points = [TestPoint::new(450, 270, 0)];
        let (info, status, control) = tables(&points, true);

        let err = build_curve_control(
            &offset_curve(&[(0, 1500)]),
            &info,
            &status,
            control,
            OFFSET_RANGE,
        )
        .map(|_| ())
        .expect_err("out of range offset was accepted");
        assert!(
            err.to_string().contains("outside of the allowed range"),
            "{err}"
        );
    }

    #[test]
    fn clamps_an_offset_that_would_reduce_the_frequency_to_zero() {
        let points = [TestPoint::new(450, 270, 0)];
        let (info, status, control) = tables(&points, true);

        // Below the reported minimum and equal to `-base`, so clamp to a 1 MHz frequency
        let result = build_curve_control(
            &offset_curve(&[(0, -270)]),
            &info,
            &status,
            control,
            (-100, 1000),
        )
        .expect("apply failed");
        assert_eq!(vec![-269_000], written_offsets(&result, 1));
    }

    #[test]
    fn rejects_points_that_do_not_exist_or_do_not_match() {
        let points = [TestPoint::new(450, 270, 0)];

        let invalid_curves = [
            IndexMap::from([(
                0,
                NvidiaCurvePoint {
                    clockspeed_offset: 90,
                    // Stale voltage, the point layout changed under the configuration
                    voltage: Some(500),
                },
            )]),
            offset_curve(&[(7, 45)]),
            // The point arrays hold 255 entries, so this index cannot be used to index them
            offset_curve(&[(u8::MAX, 30)]),
        ];

        for curve in invalid_curves {
            let (info, status, control) = tables(&points, true);

            build_curve_control(&curve, &info, &status, control, OFFSET_RANGE)
                .map(|_| ())
                .expect_err("an invalid point was accepted");
        }
    }
}
