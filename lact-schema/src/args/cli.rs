use crate::{
    FanControlMode, NvidiaClocksTable, ProcessProfileRule, ProfileRule, TemperatureKey,
    config::{ClocksConfiguration, FanCurve, GpuConfig, NvidiaCurvePoint},
    request::ProfileBase,
};
use amdgpu_sysfs::gpu_handle::PerformanceLevel;
use anyhow::Context;
use clap::{Parser, Subcommand, ValueEnum};
use indexmap::IndexMap;
use nvml_wrapper::enums::device::PowerMizerMode;
use serde::de::DeserializeOwned;
use std::{
    fs,
    path::{Path, PathBuf},
    str::FromStr,
};

#[derive(Parser)]
#[command(author, version, about)]
pub struct CliArgs {
    #[arg(short, long)]
    pub gpu_id: Option<String>,
    /// Output machine-readable JSON
    #[arg(long, global = true)]
    pub json: bool,
    #[command(subcommand)]
    pub subcommand: CliCommand,
}

#[derive(Subcommand)]
pub enum CliCommand {
    /// List GPUs
    #[clap(alias = "list-gpus")]
    List,
    /// Show GPU info
    Info,
    /// Show GPU stats
    Stats(StatsArgs),
    /// Run a command while logging GPU stats, killing it if the GPU stops responding
    Bench(BenchArgs),
    /// Dump or edit the NVIDIA per-point V/F curve
    Curve(CurveArgs),
    /// Show available P-states, clock ranges and offset limits
    Pstates,
    /// Pin the NVIDIA core clock via nvidia-smi -lgc (LACT's own clock lock wedges some cards)
    Lock(LockArgs),
    /// Generate debug snapshot
    Snapshot,
    /// Set GPU settings (clocks, voltages, power limit, fan, performance level, clock offsets); with no options, shows current settings
    Set(Box<SetArgs>),
    /// Manage GPU power limit
    PowerLimit {
        #[command(subcommand)]
        cmd: Option<PowerLimitCmd>,
    },
    /// Manage profiles
    Profile(ProfileArgs),
    /// Detach the GPU from LACT (temporarily ignore it)
    Detach,
    /// Reattach a previously detached GPU
    Reattach,
}

#[derive(Parser, Clone, Default, PartialEq)]
#[command(group = clap::ArgGroup::new("edit").args(["offset", "flat"]).multiple(true))]
pub struct CurveArgs {
    /// Per-point clock offset in MHz to set on the points in --start..--stop
    #[arg(long, allow_hyphen_values = true, conflicts_with_all = ["flat", "clear"])]
    pub offset: Option<i32>,
    /// Set all points from --start upwards to this absolute core clock in MHz
    #[arg(long, conflicts_with_all = ["offset", "clear"], requires = "start")]
    pub flat: Option<u32>,
    /// Remove the per-point curve
    #[arg(long)]
    pub clear: bool,
    /// First point index to edit
    #[arg(long, requires = "edit", conflicts_with = "clear")]
    pub start: Option<u8>,
    /// Last point index to edit, exclusive (defaults to start + 28)
    #[arg(long, requires = "edit", conflicts_with = "clear")]
    pub stop: Option<u8>,
    /// Print every point when dumping the curve
    #[arg(long, conflicts_with_all = ["offset", "flat", "clear"])]
    pub full: bool,
}

impl CurveArgs {
    pub fn is_dump(&self) -> bool {
        self.offset.is_none() && self.flat.is_none() && !self.clear
    }

    /// Curve to write, or `None` when the arguments mean a dump.
    ///
    /// # Errors
    ///
    /// Returns an error if `--stop` is not after `--start`.
    pub fn build_curve(
        &self,
        table: &NvidiaClocksTable,
    ) -> anyhow::Result<Option<IndexMap<u8, NvidiaCurvePoint>>> {
        if self.is_dump() {
            return Ok(None);
        }
        if self.clear {
            return Ok(Some(IndexMap::new()));
        }
        if let Some(offset) = self.offset {
            let start = self.start.unwrap_or(52);
            let stop = self
                .stop
                .unwrap_or_else(|| start.saturating_add(28).min(127));
            if stop <= start {
                anyhow::bail!("--stop ({stop}) must be greater than --start ({start})");
            }
            return Ok(Some(
                (start..stop)
                    .map(|index| {
                        (
                            index,
                            NvidiaCurvePoint {
                                clockspeed_offset: offset,
                                voltage: None,
                            },
                        )
                    })
                    .collect(),
            ));
        }
        let Some(target) = self.flat else {
            return Ok(None);
        };
        let start = self.start.context("--flat requires --start")?;
        let target = i32::try_from(target).context("target clock out of range")?;
        let (min, max) = table
            .gpu_offsets
            .get(&0)
            .map_or((i32::MIN, i32::MAX), |offset| (offset.min, offset.max));
        let curve = table
            .gpu_vf_curve
            .iter()
            .map(|point| {
                let offset = if point.index >= start {
                    let base = i32::try_from(point.base_freq).unwrap_or(i32::MAX);
                    (target - base).clamp(min, max)
                } else {
                    0
                };
                (
                    point.index,
                    NvidiaCurvePoint {
                        clockspeed_offset: offset,
                        voltage: None,
                    },
                )
            })
            .collect();
        Ok(Some(curve))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LockLimit {
    Off,
    Mhz(u32),
}

impl FromStr for LockLimit {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value == "off" {
            return Ok(Self::Off);
        }
        value
            .parse()
            .map(Self::Mhz)
            .map_err(|_| format!("expected a clock limit in MHz or 'off', got '{value}'"))
    }
}

#[derive(Parser)]
pub struct LockArgs {
    /// Core clock limit in MHz, or `off`
    #[arg(value_name = "MHZ|off", value_parser = LockLimit::from_str)]
    pub limit: LockLimit,
}

#[derive(Parser)]
pub struct StatsArgs {
    /// Refresh stats every SECS seconds
    #[arg(long, value_name = "SECS", value_parser = clap::value_parser!(u64).range(1..))]
    pub watch: Option<u64>,
}

#[derive(Parser, Clone)]
pub struct BenchArgs {
    /// Log GPU stats every SECS seconds
    #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u64).range(1..))]
    pub interval: u64,
    /// Timeout in milliseconds for a single GPU liveness probe
    #[arg(long, default_value_t = 2000, value_parser = clap::value_parser!(u64).range(1..))]
    pub watchdog_timeout: u64,
    /// Number of consecutive timed-out probes before the command is killed
    #[arg(long, default_value_t = 2, value_parser = clap::value_parser!(u32).range(1..))]
    pub max_failures: u32,
    /// Command to run; everything after `--` is passed to it
    #[arg(last = true, required = true, value_name = "COMMAND")]
    pub command: Vec<String>,
}

fn parse_pstate_offset(value: &str) -> Result<(u32, i32), String> {
    let (pstate, offset) = value
        .split_once('=')
        .ok_or_else(|| "expected PSTATE=OFFSET".to_owned())?;
    let pstate = pstate
        .parse()
        .map_err(|_| format!("invalid pstate '{pstate}'"))?;
    let offset = offset
        .parse()
        .map_err(|_| format!("invalid offset '{offset}'"))?;
    Ok((pstate, offset))
}

#[derive(Clone, Parser, Default, PartialEq)]
pub struct SetArgs {
    /// Power limit in watts
    #[arg(long)]
    pub power_cap: Option<f64>,
    /// Maximum core clock in MHz
    #[arg(long)]
    pub max_core_clock: Option<i32>,
    /// Minimum core clock in MHz
    #[arg(long)]
    pub min_core_clock: Option<i32>,
    /// Maximum memory clock in MHz
    #[arg(long)]
    pub max_mem_clock: Option<i32>,
    /// Minimum memory clock in MHz
    #[arg(long)]
    pub min_mem_clock: Option<i32>,
    /// Maximum core voltage in mV
    #[arg(long)]
    pub max_voltage: Option<i32>,
    /// Minimum core voltage in mV
    #[arg(long)]
    pub min_voltage: Option<i32>,
    /// Static fan speed in percent, enables LACT fan control
    #[arg(long, value_name = "PERCENT", value_parser = clap::value_parser!(u8).range(1..=100), conflicts_with_all = ["auto_fan", "fan_curve"])]
    pub fan_speed: Option<u8>,
    /// Disable LACT fan control and hand the fan back to the GPU
    #[arg(long)]
    pub auto_fan: bool,
    /// Performance level
    #[arg(long, value_enum)]
    pub performance_level: Option<PerformanceLevelArg>,
    /// Core clock offset per pstate, e.g. `0=100` (repeatable)
    #[arg(long = "core-offset", value_name = "PSTATE=OFFSET", value_parser = parse_pstate_offset)]
    pub core_offsets: Vec<(u32, i32)>,
    /// Memory clock offset per pstate, e.g. `0=500` (repeatable)
    #[arg(long = "mem-offset", value_name = "PSTATE=OFFSET", value_parser = parse_pstate_offset)]
    pub mem_offsets: Vec<(u32, i32)>,
    /// NVIDIA `PowerMizer` mode
    #[arg(long, value_enum)]
    pub power_mizer: Option<PowerMizerArg>,
    /// Target GPU temperature in degrees Celsius (NVIDIA)
    #[arg(long)]
    pub target_temperature: Option<u32>,
    /// NVIDIA voltage boost in percent
    #[arg(long, value_parser = clap::value_parser!(i32).range(0..=100))]
    pub voltage_boost: Option<i32>,
    /// Core voltage offset in mV (AMD)
    #[arg(long, allow_hyphen_values = true)]
    pub voltage_offset: Option<i32>,
    /// NVIDIA XBAR clock offset in MHz
    #[arg(long, allow_hyphen_values = true)]
    pub xbar_clock_offset: Option<i32>,
    /// NVIDIA SYS clock offset in MHz
    #[arg(long, allow_hyphen_values = true)]
    pub sys_clock_offset: Option<i32>,
    /// NVIDIA XBAR voltage offset in mV
    #[arg(long, allow_hyphen_values = true)]
    pub xbar_voltage_offset: Option<i32>,
    /// NVIDIA SYS voltage offset in mV
    #[arg(long, allow_hyphen_values = true)]
    pub sys_voltage_offset: Option<i32>,
    /// AMD PMFW acoustic limit in RPM
    #[arg(long)]
    pub pmfw_acoustic_limit: Option<u32>,
    /// AMD PMFW acoustic target in RPM
    #[arg(long)]
    pub pmfw_acoustic_target: Option<u32>,
    /// AMD PMFW minimum fan PWM
    #[arg(long)]
    pub pmfw_min_pwm: Option<u32>,
    /// AMD PMFW target temperature in degrees Celsius
    #[arg(long)]
    pub pmfw_target_temperature: Option<u32>,
    /// AMD zero RPM fan mode
    #[arg(long, value_name = "BOOL")]
    pub zero_rpm: Option<bool>,
    /// AMD zero RPM stop temperature in degrees Celsius
    #[arg(long)]
    pub zero_rpm_threshold: Option<u32>,
    /// AMD power profile mode index
    #[arg(long)]
    pub power_profile_mode: Option<u16>,
    /// Power profile mode heuristics from a JSON file (array of arrays of integers, null for a disabled heuristic)
    #[arg(long, value_name = "FILE")]
    pub power_profile_heuristics: Option<PathBuf>,
    /// Enabled power states per level kind from a JSON file, e.g. `{"core_clock":[0,1]}`
    #[arg(long, value_name = "FILE")]
    pub power_states: Option<PathBuf>,
    /// Fan curve from a JSON file mapping temperature to speed fraction, e.g. {"40":0.3,"80":1.0}
    #[arg(long, value_name = "FILE", conflicts_with_all = ["fan_speed", "auto_fan"])]
    pub fan_curve: Option<PathBuf>,
    /// Temperature sensor used by the fan curve
    #[arg(long)]
    pub fan_temperature_key: Option<String>,
    /// Fan control update interval in ms
    #[arg(long)]
    pub fan_interval: Option<u64>,
    /// Fan spindown delay in ms
    #[arg(long)]
    pub fan_spindown_delay: Option<u64>,
    /// Fan curve change threshold
    #[arg(long)]
    pub fan_change_threshold: Option<u64>,
    /// Fan curve auto threshold
    #[arg(long)]
    pub fan_auto_threshold: Option<u64>,
    /// AMD GPU V/F curve from a JSON file mapping point index to {voltage, clockspeed}
    #[arg(long, value_name = "FILE")]
    pub gpu_vf_curve: Option<PathBuf>,
    /// AMD memory V/F curve from a JSON file mapping point index to {voltage, clockspeed}
    #[arg(long, value_name = "FILE")]
    pub mem_vf_curve: Option<PathBuf>,
    /// NVIDIA V/F curve from a JSON file mapping point index to `{"clockspeed_offset":0,"voltage":800}`
    #[arg(long, value_name = "FILE")]
    pub nvidia_vf_curve: Option<PathBuf>,
    /// Replace the whole config from a JSON file before applying other options
    #[arg(long, value_name = "FILE")]
    pub config: Option<PathBuf>,
    /// Clear all clock, voltage, V/F curve and power limit settings before applying other options
    #[arg(long)]
    pub reset: bool,
    /// Wait for Enter before keeping the settings; anything else reverts them
    #[arg(long)]
    pub confirm: bool,
}

impl SetArgs {
    pub fn is_empty(&self) -> bool {
        Self {
            confirm: false,
            ..self.clone()
        } == Self::default()
    }

    /// # Errors
    ///
    /// Returns an error if a curve or state file cannot be read or parsed.
    pub fn apply(&self, config: &mut GpuConfig) -> anyhow::Result<()> {
        if let Some(path) = &self.config {
            *config = read_json_file(path)?;
        }
        if self.reset {
            config.clocks_configuration = ClocksConfiguration::default();
            config.power_cap = None;
        }

        config.power_cap = self.power_cap.or(config.power_cap);

        let clocks = &mut config.clocks_configuration;
        clocks.max_core_clock = self.max_core_clock.or(clocks.max_core_clock);
        clocks.min_core_clock = self.min_core_clock.or(clocks.min_core_clock);
        clocks.max_memory_clock = self.max_mem_clock.or(clocks.max_memory_clock);
        clocks.min_memory_clock = self.min_mem_clock.or(clocks.min_memory_clock);
        clocks.max_voltage = self.max_voltage.or(clocks.max_voltage);
        clocks.min_voltage = self.min_voltage.or(clocks.min_voltage);
        clocks.voltage_offset = self.voltage_offset.or(clocks.voltage_offset);
        clocks.voltage_boost = self.voltage_boost.or(clocks.voltage_boost);
        clocks
            .gpu_clock_offsets
            .extend(self.core_offsets.iter().copied());
        clocks
            .mem_clock_offsets
            .extend(self.mem_offsets.iter().copied());
        if let Some(path) = &self.gpu_vf_curve {
            clocks.gpu_vf_curve = read_json_file(path)?;
        }
        if let Some(path) = &self.mem_vf_curve {
            clocks.mem_vf_curve = read_json_file(path)?;
        }
        if let Some(path) = &self.nvidia_vf_curve {
            clocks.nvidia_gpu_vf_curve = read_json_file(path)?;
        }

        let domains = &mut clocks.nvidia_clock_domains;
        domains.xbar_clock_offset = self.xbar_clock_offset.or(domains.xbar_clock_offset);
        domains.sys_clock_offset = self.sys_clock_offset.or(domains.sys_clock_offset);
        domains.xbar_voltage_offset = self.xbar_voltage_offset.or(domains.xbar_voltage_offset);
        domains.sys_voltage_offset = self.sys_voltage_offset.or(domains.sys_voltage_offset);

        if let Some(speed) = self.fan_speed {
            config.fan_control_enabled = true;
            let settings = config.fan_control_settings.get_or_insert_default();
            settings.mode = FanControlMode::Static;
            settings.static_speed = Some(f32::from(speed) / 100.0);
        }

        if let Some(path) = &self.fan_curve {
            config.fan_control_enabled = true;
            let settings = config.fan_control_settings.get_or_insert_default();
            settings.mode = FanControlMode::Curve;
            settings.curve = Some(FanCurve(read_json_file(path)?));
        }

        if let Some(key) = &self.fan_temperature_key {
            config
                .fan_control_settings
                .get_or_insert_default()
                .temperature_key = Some(TemperatureKey::from(key.as_str()));
        }

        if let Some(settings) = &mut config.fan_control_settings {
            settings.interval_ms = self.fan_interval.or(settings.interval_ms);
            settings.spindown_delay_ms = self.fan_spindown_delay.or(settings.spindown_delay_ms);
            settings.change_threshold = self.fan_change_threshold.or(settings.change_threshold);
            settings.auto_threshold = self.fan_auto_threshold.or(settings.auto_threshold);
        }

        if self.auto_fan {
            config.fan_control_enabled = false;
        }

        if let Some(level) = self.performance_level {
            config.performance_level = Some(level.into());
        }

        if let Some(mizer) = self.power_mizer {
            config.power_mizer_mode = Some(mizer.into());
        }

        if let Some(temperature) = self.target_temperature {
            config.nvidia_thermal_options.target_temperature = Some(temperature);
        }

        let pmfw = &mut config.pmfw_options;
        pmfw.acoustic_limit = self.pmfw_acoustic_limit.or(pmfw.acoustic_limit);
        pmfw.acoustic_target = self.pmfw_acoustic_target.or(pmfw.acoustic_target);
        pmfw.minimum_pwm = self.pmfw_min_pwm.or(pmfw.minimum_pwm);
        pmfw.target_temperature = self.pmfw_target_temperature.or(pmfw.target_temperature);
        pmfw.zero_rpm = self.zero_rpm.or(pmfw.zero_rpm);
        pmfw.zero_rpm_threshold = self.zero_rpm_threshold.or(pmfw.zero_rpm_threshold);

        config.power_profile_mode_index =
            self.power_profile_mode.or(config.power_profile_mode_index);
        if let Some(path) = &self.power_profile_heuristics {
            config.custom_power_profile_mode_hueristics = read_json_file(path)?;
        }
        if let Some(path) = &self.power_states {
            config.power_states = read_json_file(path)?;
        }

        Ok(())
    }
}

fn read_json_file<T: DeserializeOwned>(path: &Path) -> anyhow::Result<T> {
    let contents =
        fs::read_to_string(path).with_context(|| format!("Could not read {}", path.display()))?;
    serde_json::from_str(&contents).with_context(|| format!("Could not parse {}", path.display()))
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
pub enum PowerMizerArg {
    Auto,
    Adaptive,
    PreferMaximumPerformance,
    PreferConsistentPerformance,
}

impl From<PowerMizerArg> for PowerMizerMode {
    fn from(value: PowerMizerArg) -> Self {
        match value {
            PowerMizerArg::Auto => Self::Auto,
            PowerMizerArg::Adaptive => Self::Adaptive,
            PowerMizerArg::PreferMaximumPerformance => Self::PreferMaximumPerformance,
            PowerMizerArg::PreferConsistentPerformance => Self::PreferConsistentPerformance,
        }
    }
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
pub enum PerformanceLevelArg {
    Auto,
    High,
    Low,
    Manual,
    ProfileStandard,
    ProfileMinSclk,
    ProfileMinMclk,
    ProfilePeak,
}

impl From<PerformanceLevelArg> for PerformanceLevel {
    fn from(value: PerformanceLevelArg) -> Self {
        match value {
            PerformanceLevelArg::Auto => Self::Auto,
            PerformanceLevelArg::High => Self::High,
            PerformanceLevelArg::Low => Self::Low,
            PerformanceLevelArg::Manual => Self::Manual,
            PerformanceLevelArg::ProfileStandard => Self::ProfileStandard,
            PerformanceLevelArg::ProfileMinSclk => Self::ProfileMinSclk,
            PerformanceLevelArg::ProfileMinMclk => Self::ProfileMinMclk,
            PerformanceLevelArg::ProfilePeak => Self::ProfilePeak,
        }
    }
}

#[derive(Parser, Clone, Copy)]
pub enum PowerLimitCmd {
    /// Get current power limit and allowed range
    Get,
    /// Set power limit
    Set { limit: u32 },
}

#[derive(Parser)]
pub struct ProfileArgs {
    #[command(subcommand)]
    pub subcommand: Option<ProfileCommand>,
}

#[derive(Subcommand)]
pub enum ProfileCommand {
    /// List profiles
    List,
    /// Current profile
    Get,
    /// Set profile
    Set(SetProfileArgs),
    /// Create a profile from the default config, another profile, or empty
    Create(CreateProfileArgs),
    /// Delete a profile
    Delete(DeleteProfileArgs),
    /// Set or clear the auto-switch rule of a profile
    Rule(ProfileRuleArgs),
    /// Manage profile auto switching
    AutoSwitch(ProfileAutoSwitchArgs),
}

#[derive(Parser)]
pub struct SetProfileArgs {
    pub name: String,
}

#[derive(Parser)]
pub struct CreateProfileArgs {
    pub name: String,
    /// Source profile, `empty` or `default`
    #[arg(long, value_name = "SOURCE", default_value = "default")]
    pub from: String,
}

impl CreateProfileArgs {
    pub fn base(&self) -> ProfileBase {
        if self.from.eq_ignore_ascii_case("empty") {
            ProfileBase::Empty
        } else if self.from.eq_ignore_ascii_case("default") {
            ProfileBase::Default
        } else {
            ProfileBase::Profile(self.from.clone())
        }
    }
}

#[derive(Parser)]
pub struct DeleteProfileArgs {
    pub name: String,
}

#[derive(Parser)]
#[command(group = clap::ArgGroup::new("rule").required(true).multiple(false).args(["process", "gamemode", "clear"]))]
pub struct ProfileRuleArgs {
    pub name: String,
    /// Match when this process is running
    #[arg(long)]
    pub process: Option<String>,
    /// Only match when the process arguments contain this substring
    #[arg(long, requires = "process")]
    pub args: Option<String>,
    /// Match when gamemode is active
    #[arg(long)]
    pub gamemode: bool,
    /// Remove the profile rule
    #[arg(long)]
    pub clear: bool,
}

impl ProfileRuleArgs {
    pub fn rule(&self) -> Option<ProfileRule> {
        if let Some(process) = &self.process {
            return Some(ProfileRule::Process(ProcessProfileRule {
                name: process.as_str().into(),
                args: self.args.clone(),
            }));
        }
        if self.gamemode {
            return Some(ProfileRule::Gamemode(None));
        }
        None
    }
}

#[derive(Parser)]
pub struct ProfileAutoSwitchArgs {
    #[command(subcommand)]
    pub subcommand: Option<ProfileAutoSwitchCommand>,
}

#[derive(Subcommand)]
pub enum ProfileAutoSwitchCommand {
    /// Current auto switch state
    Get,
    /// Enable auto switching
    Enable,
    /// Disable auto switching
    Disable,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NvidiaClockOffset, NvidiaVfPoint};
    use amdgpu_sysfs::gpu_handle::PowerLevelKind;

    fn parse_sub<T>(
        command: &str,
        args: &[&str],
        extract: impl FnOnce(CliCommand) -> Option<T>,
    ) -> Result<T, clap::Error> {
        let parsed =
            CliArgs::try_parse_from(["cli", command].into_iter().chain(args.iter().copied()))?;
        Ok(extract(parsed.subcommand).expect("unexpected subcommand"))
    }

    fn parse(args: &[&str]) -> Result<SetArgs, clap::Error> {
        parse_sub("set", args, |cmd| match cmd {
            CliCommand::Set(args) => Some(*args),
            _ => None,
        })
    }

    fn parse_stats(args: &[&str]) -> Result<StatsArgs, clap::Error> {
        parse_sub("stats", args, |cmd| match cmd {
            CliCommand::Stats(args) => Some(args),
            _ => None,
        })
    }

    fn parse_bench(args: &[&str]) -> Result<BenchArgs, clap::Error> {
        parse_sub("bench", args, |cmd| match cmd {
            CliCommand::Bench(args) => Some(args),
            _ => None,
        })
    }

    fn parse_curve(args: &[&str]) -> Result<CurveArgs, clap::Error> {
        parse_sub("curve", args, |cmd| match cmd {
            CliCommand::Curve(args) => Some(args),
            _ => None,
        })
    }

    fn parse_lock(args: &[&str]) -> Result<LockArgs, clap::Error> {
        parse_sub("lock", args, |cmd| match cmd {
            CliCommand::Lock(args) => Some(args),
            _ => None,
        })
    }

    fn parse_profile(args: &[&str]) -> Result<ProfileCommand, clap::Error> {
        parse_sub("profile", args, |cmd| match cmd {
            CliCommand::Profile(args) => args.subcommand,
            _ => None,
        })
    }

    #[test]
    fn global_json_flag_parses_before_subcommand() {
        for argv in [
            vec!["cli", "--json", "set"],
            vec!["cli", "set", "--json"],
            vec!["cli", "--json", "-g", "1", "stats"],
        ] {
            let parsed = CliArgs::try_parse_from(&argv).unwrap();
            assert!(parsed.json, "{argv:?}");
        }
        assert!(!CliArgs::try_parse_from(["cli", "set"]).unwrap().json);
    }

    #[test]
    fn set_parses_all_options() {
        let args = parse(&[
            "--power-cap",
            "220.5",
            "--max-core-clock",
            "2700",
            "--min-core-clock",
            "500",
            "--max-mem-clock",
            "10000",
            "--min-mem-clock",
            "400",
            "--max-voltage",
            "1100",
            "--min-voltage",
            "800",
            "--fan-speed",
            "65",
            "--performance-level",
            "profile-min-sclk",
            "--core-offset",
            "0=100",
            "--core-offset",
            "1=-50",
            "--mem-offset",
            "0=500",
            "--power-mizer",
            "prefer-maximum-performance",
            "--target-temperature",
            "83",
            "--voltage-boost",
            "25",
            "--voltage-offset",
            "-50",
            "--xbar-clock-offset",
            "100",
            "--sys-clock-offset",
            "-100",
            "--xbar-voltage-offset",
            "50",
            "--sys-voltage-offset",
            "-50",
            "--pmfw-acoustic-limit",
            "3000",
            "--pmfw-acoustic-target",
            "1100",
            "--pmfw-min-pwm",
            "30",
            "--pmfw-target-temperature",
            "82",
            "--zero-rpm",
            "true",
            "--zero-rpm-threshold",
            "55",
            "--power-profile-mode",
            "5",
            "--fan-temperature-key",
            "junction",
            "--fan-interval",
            "1000",
            "--fan-spindown-delay",
            "2000",
            "--fan-change-threshold",
            "3",
            "--fan-auto-threshold",
            "4",
            "--config",
            "/tmp/lact-config.json",
            "--reset",
        ])
        .unwrap();

        assert_eq!(args.power_cap, Some(220.5));
        assert_eq!(args.max_core_clock, Some(2700));
        assert_eq!(args.min_core_clock, Some(500));
        assert_eq!(args.max_mem_clock, Some(10_000));
        assert_eq!(args.min_mem_clock, Some(400));
        assert_eq!(args.max_voltage, Some(1100));
        assert_eq!(args.min_voltage, Some(800));
        assert_eq!(args.fan_speed, Some(65));
        assert!(matches!(
            args.performance_level,
            Some(PerformanceLevelArg::ProfileMinSclk)
        ));
        assert_eq!(args.core_offsets, vec![(0, 100), (1, -50)]);
        assert_eq!(args.mem_offsets, vec![(0, 500)]);
        assert!(matches!(
            args.power_mizer,
            Some(PowerMizerArg::PreferMaximumPerformance)
        ));
        assert_eq!(args.target_temperature, Some(83));
        assert_eq!(args.voltage_boost, Some(25));
        assert_eq!(args.voltage_offset, Some(-50));
        assert_eq!(args.xbar_clock_offset, Some(100));
        assert_eq!(args.sys_clock_offset, Some(-100));
        assert_eq!(args.xbar_voltage_offset, Some(50));
        assert_eq!(args.sys_voltage_offset, Some(-50));
        assert_eq!(args.pmfw_acoustic_limit, Some(3000));
        assert_eq!(args.pmfw_acoustic_target, Some(1100));
        assert_eq!(args.pmfw_min_pwm, Some(30));
        assert_eq!(args.pmfw_target_temperature, Some(82));
        assert_eq!(args.zero_rpm, Some(true));
        assert_eq!(args.zero_rpm_threshold, Some(55));
        assert_eq!(args.power_profile_mode, Some(5));
        assert_eq!(args.fan_temperature_key.as_deref(), Some("junction"));
        assert_eq!(args.fan_interval, Some(1000));
        assert_eq!(args.fan_spindown_delay, Some(2000));
        assert_eq!(args.fan_change_threshold, Some(3));
        assert_eq!(args.fan_auto_threshold, Some(4));
        assert_eq!(args.config, Some(PathBuf::from("/tmp/lact-config.json")));
        assert!(args.reset);
        assert!(!args.is_empty());
    }

    fn base_config() -> GpuConfig {
        let mut config = GpuConfig {
            power_cap: Some(375.0),
            performance_level: Some(PerformanceLevel::Manual),
            ..Default::default()
        };
        config.clocks_configuration.gpu_clock_offsets.insert(0, 100);
        config
    }

    #[test]
    fn set_applies_only_given_options() {
        let args = parse(&["--max-core-clock", "2000", "--fan-speed", "30"]).unwrap();
        let mut config = base_config();
        args.apply(&mut config).unwrap();

        assert_eq!(config.power_cap, Some(375.0));
        assert_eq!(config.clocks_configuration.max_core_clock, Some(2000));
        assert_eq!(config.clocks_configuration.min_core_clock, None);
        assert_eq!(config.clocks_configuration.max_memory_clock, None);
        assert_eq!(
            config.clocks_configuration.gpu_clock_offsets.get(&0),
            Some(&100)
        );
        assert_eq!(config.performance_level, Some(PerformanceLevel::Manual));

        assert!(config.fan_control_enabled);
        let fan = config.fan_control_settings.unwrap();
        assert_eq!(fan.mode, FanControlMode::Static);
        assert!((fan.static_speed.unwrap() - 0.3).abs() <= f32::EPSILON);
    }

    #[test]
    fn set_applies_nvidia_options() {
        let args = parse(&[
            "--core-offset",
            "0=150",
            "--mem-offset",
            "2=400",
            "--power-mizer",
            "prefer-consistent-performance",
            "--target-temperature",
            "79",
            "--voltage-boost",
            "0",
        ])
        .unwrap();
        let mut config = base_config();
        config.clocks_configuration.gpu_clock_offsets.insert(1, 25);
        args.apply(&mut config).unwrap();

        let clocks = &config.clocks_configuration;
        assert_eq!(clocks.gpu_clock_offsets.get(&0), Some(&150));
        assert_eq!(clocks.gpu_clock_offsets.get(&1), Some(&25));
        assert_eq!(clocks.mem_clock_offsets.get(&2), Some(&400));
        assert_eq!(clocks.voltage_boost, Some(0));
        assert_eq!(
            config.power_mizer_mode,
            Some(PowerMizerMode::PreferConsistentPerformance)
        );
        assert_eq!(config.nvidia_thermal_options.target_temperature, Some(79));
        assert_eq!(config.power_cap, Some(375.0));
    }

    #[test]
    fn bench_parses_options_and_command() {
        let defaults = parse_bench(&["--", "gpu_burn", "60"]).unwrap();
        assert_eq!(defaults.interval, 5);
        assert_eq!(defaults.watchdog_timeout, 2000);
        assert_eq!(defaults.max_failures, 2);
        assert_eq!(defaults.command, ["gpu_burn", "60"]);

        let args = parse_bench(&[
            "--interval",
            "2",
            "--watchdog-timeout",
            "500",
            "--max-failures",
            "3",
            "--",
            "env",
            "CUDA_VISIBLE_DEVICES=1",
            "gpu_burn",
            "--help",
        ])
        .unwrap();
        assert_eq!(args.interval, 2);
        assert_eq!(args.watchdog_timeout, 500);
        assert_eq!(args.max_failures, 3);
        assert_eq!(
            args.command,
            ["env", "CUDA_VISIBLE_DEVICES=1", "gpu_burn", "--help"]
        );
    }

    #[test]
    fn bench_rejects_invalid_arguments() {
        for args in [
            vec![],
            vec!["gpu_burn", "60"],
            vec!["--"],
            vec!["--interval", "0", "--", "true"],
            vec!["--watchdog-timeout", "0", "--", "true"],
            vec!["--max-failures", "0", "--", "true"],
        ] {
            assert!(parse_bench(&args).is_err(), "{args:?}");
        }
    }

    fn nvidia_table() -> NvidiaClocksTable {
        NvidiaClocksTable {
            gpu_offsets: IndexMap::from([(
                0,
                NvidiaClockOffset {
                    current: 100,
                    default: 0,
                    min: -1000,
                    max: 1000,
                },
            )]),
            gpu_clock_range: Some((210, 2257)),
            gpu_vf_curve: vec![
                NvidiaVfPoint {
                    index: 0,
                    base_freq: 270,
                    freq: 370,
                    voltage: 450,
                    base_voltage: 450,
                    freq_offset: 100,
                },
                NvidiaVfPoint {
                    index: 1,
                    base_freq: 900,
                    freq: 1000,
                    voltage: 800,
                    base_voltage: 800,
                    freq_offset: 100,
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn curve_builds_offset_and_flat_curves() {
        let table = nvidia_table();
        let offset = parse_curve(&["--offset", "-50", "--start", "1", "--stop", "3"]).unwrap();
        let curve = offset.build_curve(&table).unwrap().unwrap();
        assert_eq!(curve.len(), 2);
        assert_eq!(curve[&1].clockspeed_offset, -50);
        assert_eq!(curve[&2].clockspeed_offset, -50);
        assert_eq!(curve[&1].voltage, None);

        let default_range = parse_curve(&["--offset", "25"]).unwrap();
        let curve = default_range.build_curve(&table).unwrap().unwrap();
        assert_eq!(*curve.keys().next().unwrap(), 52);
        assert_eq!(*curve.keys().last().unwrap(), 79);
        assert_eq!(curve.len(), 28);

        let stop_only = parse_curve(&["--offset", "25", "--stop", "54"]).unwrap();
        let curve = stop_only.build_curve(&table).unwrap().unwrap();
        assert_eq!(curve.keys().copied().collect::<Vec<_>>(), [52, 53]);

        let flat = parse_curve(&["--flat", "1100", "--start", "1"]).unwrap();
        let curve = flat.build_curve(&table).unwrap().unwrap();
        assert_eq!(curve[&0].clockspeed_offset, 0);
        assert_eq!(curve[&1].clockspeed_offset, 200);

        let clamped = parse_curve(&["--flat", "5000", "--start", "0"]).unwrap();
        let curve = clamped.build_curve(&table).unwrap().unwrap();
        assert_eq!(curve[&0].clockspeed_offset, 1000);
        assert_eq!(curve[&1].clockspeed_offset, 1000);

        let clear = parse_curve(&["--clear"]).unwrap();
        assert!(clear.build_curve(&table).unwrap().unwrap().is_empty());

        let dump = parse_curve(&[]).unwrap();
        assert!(dump.is_dump());
        assert!(dump.build_curve(&table).unwrap().is_none());
    }

    #[test]
    fn curve_full_flag_dumps_all_points() {
        let args = parse_curve(&["--full"]).unwrap();
        assert!(args.full);
        assert!(args.is_dump());
        assert!(args.build_curve(&nvidia_table()).unwrap().is_none());
        assert!(parse_curve(&["--full", "--offset", "10"]).is_err());
    }

    #[test]
    fn curve_rejects_invalid_arguments() {
        for args in [
            vec!["--offset", "1", "--flat", "2", "--start", "0"],
            vec!["--offset", "1", "--clear"],
            vec!["--flat", "2000"],
            vec!["--start", "256"],
            vec!["--start", "5"],
            vec!["--stop", "90"],
            vec!["--clear", "--start", "5"],
            vec!["--full", "--offset", "10"],
        ] {
            assert!(parse_curve(&args).is_err(), "{args:?}");
        }
        let empty_range = parse_curve(&["--offset", "100", "--start", "5", "--stop", "5"]).unwrap();
        assert!(empty_range.build_curve(&nvidia_table()).is_err());
    }

    #[test]
    fn profile_command_parses() {
        match parse_profile(&["create", "OC"]).unwrap() {
            ProfileCommand::Create(args) => {
                assert_eq!(args.name, "OC");
                assert_eq!(args.base(), ProfileBase::Default);
            }
            _ => panic!("expected create"),
        }
        match parse_profile(&["create", "OC", "--from", "empty"]).unwrap() {
            ProfileCommand::Create(args) => assert_eq!(args.base(), ProfileBase::Empty),
            _ => panic!("expected create"),
        }
        match parse_profile(&["create", "OC", "--from", "existing"]).unwrap() {
            ProfileCommand::Create(args) => {
                assert_eq!(args.base(), ProfileBase::Profile("existing".to_owned()));
            }
            _ => panic!("expected create"),
        }
        match parse_profile(&["delete", "OC"]).unwrap() {
            ProfileCommand::Delete(args) => assert_eq!(args.name, "OC"),
            _ => panic!("expected delete"),
        }
        for args in [
            vec!["create"],
            vec!["rename", "a", "b"],
            vec!["move", "a", "1"],
        ] {
            assert!(parse_profile(&args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn profile_rule_parses() {
        match parse_profile(&["rule", "OC", "--process", "firefox"]).unwrap() {
            ProfileCommand::Rule(args) => {
                assert_eq!(
                    args.rule(),
                    Some(ProfileRule::Process(ProcessProfileRule {
                        name: "firefox".into(),
                        args: None
                    }))
                );
            }
            _ => panic!("expected rule"),
        }
        match parse_profile(&["rule", "OC", "--process", "python", "--args", "bench"]).unwrap() {
            ProfileCommand::Rule(args) => {
                assert_eq!(
                    args.rule(),
                    Some(ProfileRule::Process(ProcessProfileRule {
                        name: "python".into(),
                        args: Some("bench".to_owned())
                    }))
                );
            }
            _ => panic!("expected rule"),
        }
        match parse_profile(&["rule", "OC", "--gamemode"]).unwrap() {
            ProfileCommand::Rule(args) => {
                assert_eq!(args.rule(), Some(ProfileRule::Gamemode(None)));
            }
            _ => panic!("expected rule"),
        }
        match parse_profile(&["rule", "OC", "--clear"]).unwrap() {
            ProfileCommand::Rule(args) => assert_eq!(args.rule(), None),
            _ => panic!("expected rule"),
        }
        for args in [
            vec!["rule", "OC"],
            vec!["rule", "OC", "--args", "foo"],
            vec!["rule", "OC", "--process", "a", "--gamemode"],
            vec!["rule", "OC", "--process", "a", "--clear"],
        ] {
            assert!(parse_profile(&args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn lock_parses_limit_or_off() {
        assert_eq!(parse_lock(&["2050"]).unwrap().limit, LockLimit::Mhz(2050));
        assert_eq!(parse_lock(&["off"]).unwrap().limit, LockLimit::Off);
        for args in [vec![], vec!["fast"], vec!["-1"]] {
            assert!(parse_lock(&args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn stats_watch_parses() {
        for (args, expected) in [(vec![], None), (vec!["--watch", "2"], Some(2))] {
            assert_eq!(parse_stats(&args).unwrap().watch, expected, "{args:?}");
        }
        for args in [vec!["--watch"], vec!["--watch", "-1"], vec!["--watch", "0"]] {
            assert!(parse_stats(&args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn set_reset_clears_overclock_settings_only() {
        let args = parse(&["--reset", "--power-cap", "250"]).unwrap();
        let mut config = base_config();
        args.apply(&mut config).unwrap();

        assert_eq!(config.power_cap, Some(250.0));
        assert_eq!(config.clocks_configuration, ClocksConfiguration::default());
        assert_eq!(config.performance_level, Some(PerformanceLevel::Manual));
        assert!(!config.fan_control_enabled);
    }

    #[test]
    fn set_applies_nvidia_clock_domains() {
        let args = parse(&["--xbar-clock-offset", "120", "--sys-voltage-offset", "-40"]).unwrap();
        let mut config = base_config();
        args.apply(&mut config).unwrap();

        let domains = &config.clocks_configuration.nvidia_clock_domains;
        assert_eq!(domains.xbar_clock_offset, Some(120));
        assert_eq!(domains.sys_clock_offset, None);
        assert_eq!(domains.sys_voltage_offset, Some(-40));
    }

    #[test]
    fn set_auto_fan_disables_fan_control() {
        let mut config = base_config();
        parse(&["--fan-speed", "60"])
            .unwrap()
            .apply(&mut config)
            .unwrap();
        assert!(config.fan_control_enabled);

        parse(&["--auto-fan"]).unwrap().apply(&mut config).unwrap();
        assert!(!config.fan_control_enabled);
        assert!(
            (config.fan_control_settings.unwrap().static_speed.unwrap() - 0.6).abs()
                <= f32::EPSILON
        );
    }

    fn temp_json(name: &str, contents: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("lact-set-test-{}-{name}.json", std::process::id()));
        fs::write(&path, contents).unwrap();
        path
    }

    #[test]
    fn set_applies_curve_and_structure_files() {
        let fan_curve = temp_json("fan-curve", r#"{"40":0.3,"80":1.0}"#);
        let power_states = temp_json(
            "power-states",
            r#"{"core_clock":[0,1,2],"memory_clock":[0,1]}"#,
        );
        let nvidia_vf = temp_json(
            "nvidia-vf",
            r#"{"0":{"clockspeed_offset":100,"voltage":800}}"#,
        );
        let gpu_vf = temp_json("gpu-vf", r#"{"0":{"voltage":700,"clockspeed":800}}"#);
        let mem_vf = temp_json("mem-vf", r#"{"5":{"clockspeed":950}}"#);
        let heuristics = temp_json("heuristics", "[[0,1],[2,null]]");

        let args = parse(&[
            "--voltage-offset",
            "-50",
            "--xbar-clock-offset",
            "100",
            "--sys-clock-offset",
            "-100",
            "--xbar-voltage-offset",
            "50",
            "--sys-voltage-offset",
            "-50",
            "--pmfw-acoustic-limit",
            "3000",
            "--pmfw-acoustic-target",
            "1100",
            "--pmfw-min-pwm",
            "30",
            "--pmfw-target-temperature",
            "82",
            "--zero-rpm",
            "true",
            "--zero-rpm-threshold",
            "55",
            "--power-profile-mode",
            "5",
            "--fan-curve",
            fan_curve.to_str().unwrap(),
            "--fan-temperature-key",
            "junction",
            "--fan-interval",
            "1000",
            "--fan-spindown-delay",
            "2000",
            "--fan-change-threshold",
            "3",
            "--fan-auto-threshold",
            "4",
            "--gpu-vf-curve",
            gpu_vf.to_str().unwrap(),
            "--mem-vf-curve",
            mem_vf.to_str().unwrap(),
            "--nvidia-vf-curve",
            nvidia_vf.to_str().unwrap(),
            "--power-states",
            power_states.to_str().unwrap(),
            "--power-profile-heuristics",
            heuristics.to_str().unwrap(),
        ])
        .unwrap();

        let mut config = base_config();
        args.apply(&mut config).unwrap();

        let clocks = &config.clocks_configuration;
        assert_eq!(clocks.voltage_offset, Some(-50));
        assert_eq!(clocks.gpu_vf_curve.len(), 1);
        assert_eq!(clocks.gpu_vf_curve[&0].voltage, Some(700));
        assert_eq!(clocks.gpu_vf_curve[&0].clockspeed, Some(800));
        assert_eq!(clocks.mem_vf_curve[&5].voltage, None);
        assert_eq!(clocks.mem_vf_curve[&5].clockspeed, Some(950));
        assert_eq!(clocks.nvidia_gpu_vf_curve[&0].clockspeed_offset, 100);
        assert_eq!(clocks.nvidia_gpu_vf_curve[&0].voltage, Some(800));

        let pmfw = &config.pmfw_options;
        assert_eq!(pmfw.acoustic_limit, Some(3000));
        assert_eq!(pmfw.acoustic_target, Some(1100));
        assert_eq!(pmfw.minimum_pwm, Some(30));
        assert_eq!(pmfw.target_temperature, Some(82));
        assert_eq!(pmfw.zero_rpm, Some(true));
        assert_eq!(pmfw.zero_rpm_threshold, Some(55));

        assert_eq!(config.power_profile_mode_index, Some(5));
        assert_eq!(
            config.custom_power_profile_mode_hueristics,
            vec![vec![Some(0), Some(1)], vec![Some(2), None]]
        );
        assert_eq!(
            config.power_states.keys().collect::<Vec<_>>(),
            vec![&PowerLevelKind::CoreClock, &PowerLevelKind::MemoryClock]
        );
        assert_eq!(
            config.power_states[&PowerLevelKind::CoreClock],
            vec![0, 1, 2]
        );
        assert_eq!(
            config.power_states[&PowerLevelKind::MemoryClock],
            vec![0, 1]
        );

        assert!(config.fan_control_enabled);
        let fan = config.fan_control_settings.unwrap();
        assert_eq!(fan.mode, FanControlMode::Curve);
        let curve = fan.curve.unwrap();
        assert_eq!(curve.0.get(&40), Some(&0.3));
        assert_eq!(curve.0.get(&80), Some(&1.0));
        assert_eq!(fan.temperature_key, Some(TemperatureKey::Junction));
        assert_eq!(fan.interval_ms, Some(1000));
        assert_eq!(fan.spindown_delay_ms, Some(2000));
        assert_eq!(fan.change_threshold, Some(3));
        assert_eq!(fan.auto_threshold, Some(4));

        for path in [
            fan_curve,
            power_states,
            nvidia_vf,
            gpu_vf,
            mem_vf,
            heuristics,
        ] {
            fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn set_applies_config_file_before_options() {
        let mut base = GpuConfig {
            power_cap: Some(300.0),
            performance_level: Some(PerformanceLevel::High),
            ..Default::default()
        };
        base.clocks_configuration.max_core_clock = Some(1500);
        let path = temp_json("config", &serde_json::to_string(&base).unwrap());

        let args = parse(&["--config", path.to_str().unwrap(), "--power-cap", "250"]).unwrap();
        let mut config = base_config();
        args.apply(&mut config).unwrap();

        assert_eq!(config.power_cap, Some(250.0));
        assert_eq!(config.clocks_configuration.max_core_clock, Some(1500));
        assert_eq!(
            config.clocks_configuration.gpu_clock_offsets.len(),
            0,
            "config file should replace the previous config"
        );
        assert_eq!(config.performance_level, Some(PerformanceLevel::High));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn set_fails_on_invalid_curve_files() {
        let invalid = temp_json("invalid", "{not json");
        for args in [
            vec!["--fan-curve", "/nonexistent-lact-curve.json"],
            vec!["--power-states", invalid.to_str().unwrap()],
            vec!["--config", invalid.to_str().unwrap()],
        ] {
            let mut config = base_config();
            assert!(
                parse(&args).unwrap().apply(&mut config).is_err(),
                "{args:?}"
            );
        }
        fs::remove_file(invalid).unwrap();
    }

    #[test]
    fn set_detects_empty_and_non_empty() {
        for (args, expected_empty) in [
            (vec![], true),
            (vec!["--confirm"], true),
            (vec!["--reset"], false),
            (vec!["--auto-fan"], false),
        ] {
            assert_eq!(parse(&args).unwrap().is_empty(), expected_empty, "{args:?}");
        }
    }

    #[test]
    fn set_rejects_invalid_options() {
        for args in [
            vec!["--fan-speed", "0"],
            vec!["--fan-speed", "101"],
            vec!["--fan-speed", "60", "--auto-fan"],
            vec!["--performance-level", "turbo"],
            vec!["--power-cap", "abc"],
            vec!["--core-offset", "0"],
            vec!["--core-offset", "a=b"],
            vec!["--core-offset", "0=x"],
            vec!["--mem-offset", "-1=100"],
            vec!["--power-mizer", "turbo"],
            vec!["--voltage-boost", "101"],
            vec!["--target-temperature", "-5"],
            vec!["--zero-rpm", "maybe"],
            vec!["--power-profile-mode", "70000"],
            vec!["--fan-speed", "60", "--fan-curve", "curve.json"],
            vec!["--auto-fan", "--fan-curve", "curve.json"],
        ] {
            assert!(parse(&args).is_err(), "{args:?}");
        }
    }
}
