use crate::{
    FanControlMode,
    config::{ClocksConfiguration, GpuConfig},
};
use amdgpu_sysfs::gpu_handle::PerformanceLevel;
use clap::{Parser, Subcommand, ValueEnum};
use nvml_wrapper::enums::device::PowerMizerMode;

#[derive(Parser)]
#[command(author, version, about)]
pub struct CliArgs {
    #[arg(short, long)]
    pub gpu_id: Option<String>,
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
    /// Generate debug snapshot
    Snapshot,
    /// Set GPU settings (clocks, voltages, power limit, fan, performance level, clock offsets); with no options, shows current settings
    Set(SetArgs),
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

#[derive(Parser)]
pub struct StatsArgs {
    /// Refresh stats every SECS seconds
    #[arg(long, value_name = "SECS")]
    pub watch: Option<u64>,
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
    #[arg(long, value_name = "PERCENT", value_parser = clap::value_parser!(u8).range(1..=100), conflicts_with = "auto_fan")]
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
    /// Clear clock, voltage and power limit settings before applying other options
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

    pub fn apply(&self, config: &mut GpuConfig) {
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
        clocks.voltage_boost = self.voltage_boost.or(clocks.voltage_boost);
        clocks
            .gpu_clock_offsets
            .extend(self.core_offsets.iter().copied());
        clocks
            .mem_clock_offsets
            .extend(self.mem_offsets.iter().copied());

        if let Some(speed) = self.fan_speed {
            config.fan_control_enabled = true;
            let settings = config.fan_control_settings.get_or_insert_default();
            settings.mode = FanControlMode::Static;
            settings.static_speed = f32::from(speed) / 100.0;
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
    }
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
    /// Manage profile auto switching
    AutoSwitch(ProfileAutoSwitchArgs),
}

#[derive(Parser)]
pub struct SetProfileArgs {
    pub name: String,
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

    fn parse_stats(args: &[&str]) -> Result<StatsArgs, clap::Error> {
        let parsed =
            CliArgs::try_parse_from(["cli", "stats"].into_iter().chain(args.iter().copied()))?;
        match parsed.subcommand {
            CliCommand::Stats(stats_args) => Ok(stats_args),
            _ => panic!("expected stats subcommand"),
        }
    }

    fn parse(args: &[&str]) -> Result<SetArgs, clap::Error> {
        let parsed =
            CliArgs::try_parse_from(["cli", "set"].into_iter().chain(args.iter().copied()))?;
        match parsed.subcommand {
            CliCommand::Set(set_args) => Ok(set_args),
            _ => panic!("expected set subcommand"),
        }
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
        args.apply(&mut config);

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
        assert!((fan.static_speed - 0.3).abs() <= f32::EPSILON);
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
        args.apply(&mut config);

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
    fn stats_watch_parses() {
        for (args, expected) in [
            (vec![], None),
            (vec!["--watch", "2"], Some(2)),
            (vec!["--watch", "0"], Some(0)),
        ] {
            assert_eq!(parse_stats(&args).unwrap().watch, expected, "{args:?}");
        }
        assert!(parse_stats(&["--watch"]).is_err());
        assert!(parse_stats(&["--watch", "-1"]).is_err());
    }

    #[test]
    fn set_reset_clears_overclock_settings_only() {
        let args = parse(&["--reset", "--power-cap", "250"]).unwrap();
        let mut config = base_config();
        args.apply(&mut config);

        assert_eq!(config.power_cap, Some(250.0));
        assert_eq!(config.clocks_configuration, ClocksConfiguration::default());
        assert_eq!(config.performance_level, Some(PerformanceLevel::Manual));
        assert!(!config.fan_control_enabled);
    }

    #[test]
    fn set_auto_fan_disables_fan_control() {
        let mut config = base_config();
        parse(&["--fan-speed", "60"]).unwrap().apply(&mut config);
        assert!(config.fan_control_enabled);

        parse(&["--auto-fan"]).unwrap().apply(&mut config);
        assert!(!config.fan_control_enabled);
        assert!((config.fan_control_settings.unwrap().static_speed - 0.6).abs() <= f32::EPSILON);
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
        ] {
            assert!(parse(&args).is_err(), "{args:?}");
        }
    }
}
