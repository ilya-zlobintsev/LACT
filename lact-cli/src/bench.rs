use crate::{CliContext, subcommands::power_level_label};
use anyhow::{Context, Result, bail};
use lact_client::DaemonClient;
use lact_schema::{DeviceStats, args::cli::BenchArgs};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    process::ExitStatus,
    time::{Duration, Instant},
};

enum Outcome {
    Exited(ExitStatus),
    Hung,
}

pub async fn bench(args: &BenchArgs, ctx: CliContext<'_>) -> Result<()> {
    let id = ctx.current_gpu_id().await?;
    let json_output = ctx.args.json;
    let probe_timeout = Duration::from_millis(args.watchdog_timeout);

    let initial_stats = probe(&id, probe_timeout)
        .await
        .context("GPU did not respond before starting the command")?;
    print_sample(&initial_stats, Duration::ZERO, json_output);

    let (program, rest) = args.command.split_first().context("No command given")?;
    let mut command = tokio::process::Command::new(program);
    command.args(rest);
    if json_output {
        // Keep stdout machine-readable: send the child's stdout to stderr too.
        let stderr = std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/stderr")
            .context("Could not open /dev/stderr")?;
        command.stdout(stderr);
    }
    let mut child = command
        .spawn()
        .with_context(|| format!("Could not start '{program}'"))?;

    let started = Instant::now();
    let mut ticker = tokio::time::interval(Duration::from_secs(args.interval));
    ticker.tick().await;
    let mut failures = 0u32;
    let mut last_probe_error = None;
    let mut samples = Vec::new();

    let outcome = loop {
        tokio::select! {
            result = child.wait() => break Outcome::Exited(result.context("Could not wait for command")?),
            _ = ticker.tick() => {
                match probe(&id, probe_timeout).await {
                    Ok(stats) => {
                        failures = 0;
                        print_sample(&stats, started.elapsed(), json_output);
                        samples.push(stats);
                    }
                    Err(err) => {
                        failures += 1;
                        last_probe_error = Some(format!("{err:#}"));
                        eprintln!("probe failed ({failures}/{}): {err:#}", args.max_failures);
                        if failures >= args.max_failures {
                            break Outcome::Hung;
                        }
                    }
                }
            }
        }
    };

    let exit_status = match outcome {
        Outcome::Exited(exit_status) => exit_status,
        Outcome::Hung => {
            child.kill().await.context("Could not kill command")?;
            let _ = child.wait().await;
            print_summary(
                &id,
                &Summary::from_samples(&samples),
                started.elapsed(),
                json_output,
            );
            let reason = last_probe_error.as_deref().unwrap_or("probe failed");
            bail!("GPU {id} stopped responding or daemon unreachable ({reason}); command killed");
        }
    };

    print_summary(
        &id,
        &Summary::from_samples(&samples),
        started.elapsed(),
        json_output,
    );

    if !exit_status.success() {
        bail!("Command failed: {exit_status}");
    }
    Ok(())
}

fn print_sample(stats: &DeviceStats, elapsed: Duration, json_output: bool) {
    if json_output {
        println!(
            "{}",
            json!({"elapsed_s": elapsed.as_secs(), "stats": stats})
        );
    } else {
        println!("{}", format_sample(stats, elapsed));
    }
}

fn active_pstate(stats: &DeviceStats) -> Option<String> {
    stats
        .active_power_states
        .as_ref()?
        .core
        .map(power_level_label)
}

async fn probe(id: &str, timeout: Duration) -> Result<DeviceStats> {
    // A fresh connection per probe: a timed out request must not leave a late
    // reply on the shared stream where the next request would read it.
    let probe = async {
        let client = DaemonClient::connect()
            .await
            .context("could not connect to daemon")?;
        client
            .get_device_stats(id)
            .await
            .context("could not get device stats")
    };
    tokio::time::timeout(timeout, probe)
        .await
        .context("probe timed out")?
}

fn format_sample(stats: &DeviceStats, elapsed: Duration) -> String {
    let mut out = format!("[{:>4}s]", elapsed.as_secs());

    let temps = stats
        .temps
        .iter()
        .filter_map(|(name, entry)| {
            entry
                .value
                .current
                .map(|value| format!("{name} {value:.0}°C"))
        })
        .collect::<Vec<_>>();
    if !temps.is_empty() {
        let _ = write!(out, " {}", temps.join(", "));
    }
    if let Some(power) = stats.power.current {
        let _ = write!(out, " {power:.0}W");
    }
    if let Some(clock) = stats.clockspeed.gpu_clockspeed {
        let _ = write!(out, " {clock}MHz");
    }
    if let Some(clock) = stats.clockspeed.vram_clockspeed {
        let _ = write!(out, " mem {clock}MHz");
    }
    if let Some(voltage) = stats.voltage.gpu
        && voltage > 0
    {
        let _ = write!(out, " {voltage}mV");
    }
    if let Some(pstate) = active_pstate(stats) {
        let _ = write!(out, " {pstate}");
    }
    if let Some(percent) = stats.fan.percent() {
        let _ = write!(out, " fan {percent}%");
    }
    let throttles = throttle_kinds(stats);
    if !throttles.is_empty() {
        let _ = write!(out, " throttle {}", throttles.join(", "));
    }
    out
}

pub(super) fn throttle_kinds(stats: &DeviceStats) -> Vec<String> {
    stats
        .throttle_info
        .as_ref()
        .map(|info| {
            info.iter()
                .map(|(kind, details)| {
                    if details.is_empty() {
                        kind.clone()
                    } else {
                        format!("{kind}({})", details.join(", "))
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Debug, Default, PartialEq)]
struct Summary {
    samples: usize,
    max_temps: BTreeMap<String, f32>,
    power_avg: Option<f64>,
    power_max: Option<f64>,
    voltage_avg: Option<f64>,
    clock_avg: Option<f64>,
    clock_max: Option<u64>,
    vram_clock_max: Option<u64>,
    pstates: BTreeSet<String>,
    throttles: BTreeSet<String>,
}

impl Summary {
    #[allow(clippy::cast_precision_loss)]
    fn from_samples(samples: &[DeviceStats]) -> Self {
        let mut summary = Self {
            samples: samples.len(),
            ..Default::default()
        };

        for stats in samples {
            for (name, entry) in &stats.temps {
                if let Some(value) = entry.value.current {
                    let max = summary.max_temps.entry(name.to_string()).or_insert(value);
                    *max = max.max(value);
                }
            }
            if let Some(power) = stats.power.current {
                summary.power_max = Some(summary.power_max.unwrap_or(power).max(power));
            }
            if let Some(clock) = stats.clockspeed.gpu_clockspeed {
                summary.clock_max = Some(summary.clock_max.unwrap_or(clock).max(clock));
            }
            if let Some(clock) = stats.clockspeed.vram_clockspeed {
                summary.vram_clock_max = Some(summary.vram_clock_max.unwrap_or(clock).max(clock));
            }
            summary.throttles.extend(throttle_kinds(stats));
            if let Some(pstate) = active_pstate(stats) {
                summary.pstates.insert(pstate);
            }
        }

        // Average over loaded samples when busy data exists, so idle gaps
        // between bursts do not drag the numbers down.
        let active = samples
            .iter()
            .filter(|stats| stats.busy_percent.unwrap_or(0) > 0)
            .collect::<Vec<_>>();
        let avg_source = if active.is_empty() {
            samples.iter().collect::<Vec<_>>()
        } else {
            active
        };
        let mut power_sum = 0.0;
        let mut power_count = 0u32;
        let mut voltage_sum = 0.0;
        let mut voltage_count = 0u32;
        let mut clock_sum = 0u64;
        let mut clock_count = 0u32;
        for stats in avg_source {
            if let Some(power) = stats.power.current {
                power_sum += power;
                power_count += 1;
            }
            if let Some(voltage) = stats.voltage.gpu {
                voltage_sum += voltage as f64;
                voltage_count += 1;
            }
            if let Some(clock) = stats.clockspeed.gpu_clockspeed {
                clock_sum += clock;
                clock_count += 1;
            }
        }
        if power_count > 0 {
            summary.power_avg = Some(power_sum / f64::from(power_count));
        }
        if voltage_count > 0 {
            summary.voltage_avg = Some(voltage_sum / f64::from(voltage_count));
        }
        if clock_count > 0 {
            summary.clock_avg = Some(clock_sum as f64 / f64::from(clock_count));
        }
        summary
    }
}

fn summary_json(id: &str, summary: &Summary, elapsed: Duration) -> serde_json::Value {
    json!({
        "gpu": id,
        "elapsed_s": elapsed.as_secs(),
        "samples": summary.samples,
        "max_temps": summary.max_temps,
        "power_avg_w": summary.power_avg,
        "power_max_w": summary.power_max,
        "voltage_avg_mv": summary.voltage_avg,
        "clock_avg_mhz": summary.clock_avg,
        "clock_max_mhz": summary.clock_max,
        "vram_clock_max_mhz": summary.vram_clock_max,
        "pstates": summary.pstates,
        "throttle": summary.throttles,
    })
}

fn print_summary(id: &str, summary: &Summary, elapsed: Duration, json_output: bool) {
    if json_output {
        println!("{}", summary_json(id, summary, elapsed));
        return;
    }

    println!(
        "--- gpu {id}  {}s  samples={}",
        elapsed.as_secs(),
        summary.samples
    );
    if !summary.max_temps.is_empty() {
        let temps = summary
            .max_temps
            .iter()
            .map(|(name, value)| format!("{name} {value:.0}°C"))
            .collect::<Vec<_>>()
            .join(", ");
        println!("max temps: {temps}");
    }
    if let Some(power) = summary.power_avg {
        let max = summary.power_max.unwrap_or(power);
        println!("power: avg {power:.0} W, max {max:.0} W");
    }
    if let Some(voltage) = summary.voltage_avg {
        println!("voltage: avg {voltage:.0} mV");
    }
    if let Some(clock) = summary.clock_avg {
        let mut line = format!("clocks: avg {clock:.0} MHz");
        if let Some(max) = summary.clock_max {
            let _ = write!(line, ", max {max} MHz");
        }
        if let Some(max) = summary.vram_clock_max {
            let _ = write!(line, ", mem max {max} MHz");
        }
        println!("{line}");
    }
    if !summary.pstates.is_empty() {
        let states = summary
            .pstates
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        println!("power states: {states}");
    }
    let throttles = if summary.throttles.is_empty() {
        "none".to_owned()
    } else {
        summary
            .throttles
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    };
    println!("throttle: {throttles}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use amdgpu_sysfs::{gpu_handle::PowerLevelId, hw_mon::Temperature};
    use lact_schema::{
        ActivePowerStates, ClockspeedStats, FanStats, PowerStats, TemperatureEntry, TemperatureKey,
        VoltageStats,
    };

    fn stats(
        temp: f32,
        hotspot: f32,
        power: f64,
        clock: u64,
        vram: u64,
        throttle: &str,
    ) -> DeviceStats {
        let temp_entry = |current: f32| TemperatureEntry {
            value: Temperature {
                current: Some(current),
                crit: None,
                crit_hyst: None,
            },
            primary: true,
            display_only: false,
        };
        DeviceStats {
            temps: [
                (TemperatureKey::from("GPU"), temp_entry(temp)),
                (TemperatureKey::from("GPU Hotspot"), temp_entry(hotspot)),
            ]
            .into(),
            power: PowerStats {
                current: Some(power),
                ..Default::default()
            },
            clockspeed: ClockspeedStats {
                gpu_clockspeed: Some(clock),
                vram_clockspeed: Some(vram),
                ..Default::default()
            },
            voltage: VoltageStats {
                gpu: Some(900),
                ..Default::default()
            },
            fan: FanStats {
                pwm_current: Some(0.5),
                ..Default::default()
            },
            throttle_info: Some(BTreeMap::from([(throttle.to_owned(), vec![])])),
            ..Default::default()
        }
    }

    #[test]
    fn summary_aggregates_samples() {
        let samples = vec![
            stats(60.0, 80.0, 200.0, 1800, 7300, "Power"),
            stats(70.0, 75.0, 210.0, 1900, 7500, "Thermal"),
        ];
        let summary = Summary::from_samples(&samples);

        assert_eq!(summary.samples, 2);
        assert!((summary.max_temps["GPU"] - 70.0).abs() <= f32::EPSILON);
        assert!((summary.max_temps["GPU Hotspot"] - 80.0).abs() <= f32::EPSILON);
        assert_eq!(summary.power_avg, Some(205.0));
        assert_eq!(summary.power_max, Some(210.0));
        assert_eq!(summary.clock_avg, Some(1850.0));
        assert_eq!(summary.clock_max, Some(1900));
        assert_eq!(summary.vram_clock_max, Some(7500));
        assert_eq!(summary.voltage_avg, Some(900.0));
        assert!(summary.pstates.is_empty());
        assert_eq!(
            summary.throttles,
            BTreeSet::from(["Power".to_owned(), "Thermal".to_owned()])
        );
    }

    #[test]
    fn summary_averages_only_busy_samples() {
        let mut idle = stats(30.0, 40.0, 10.0, 210, 405, "Power");
        idle.busy_percent = Some(0);
        idle.voltage.gpu = Some(500);
        idle.active_power_states = Some(ActivePowerStates {
            core: Some(PowerLevelId::Index(8)),
            ..Default::default()
        });
        let mut loaded = stats(70.0, 80.0, 200.0, 1900, 7300, "Power");
        loaded.busy_percent = Some(100);
        loaded.active_power_states = Some(ActivePowerStates {
            core: Some(PowerLevelId::Index(2)),
            ..Default::default()
        });
        let mut loaded2 = stats(71.0, 82.0, 210.0, 1800, 7300, "Power");
        loaded2.busy_percent = Some(100);
        loaded2.active_power_states = loaded.active_power_states;

        let summary = Summary::from_samples(&[idle, loaded, loaded2]);
        assert_eq!(summary.samples, 3);
        assert_eq!(summary.power_avg, Some(205.0));
        assert_eq!(summary.power_max, Some(210.0));
        assert_eq!(summary.clock_avg, Some(1850.0));
        assert_eq!(summary.voltage_avg, Some(900.0));
        assert_eq!(
            summary.pstates,
            BTreeSet::from(["P8".to_owned(), "P2".to_owned()])
        );
        assert!((summary.max_temps["GPU"] - 71.0).abs() <= f32::EPSILON);
    }

    #[test]
    fn summary_json_has_aggregated_fields() {
        let samples = vec![stats(60.0, 80.0, 200.0, 1800, 7300, "Power")];
        let summary = Summary::from_samples(&samples);
        let value = summary_json("gpu0", &summary, Duration::from_secs(30));
        assert_eq!(value["gpu"], "gpu0");
        assert_eq!(value["elapsed_s"], 30);
        assert_eq!(value["samples"], 1);
        assert_eq!(value["max_temps"]["GPU"], 60.0);
        assert_eq!(value["power_avg_w"], 200.0);
        assert_eq!(value["power_max_w"], 200.0);
        assert_eq!(value["voltage_avg_mv"], 900.0);
        assert_eq!(value["clock_avg_mhz"], 1800.0);
        assert_eq!(value["clock_max_mhz"], 1800);
        assert_eq!(value["vram_clock_max_mhz"], 7300);
        assert_eq!(value["throttle"][0], "Power");
    }

    #[test]
    fn sample_json_includes_stats() {
        let stats = stats(60.0, 80.0, 200.0, 1800, 7300, "Power");
        let value = json!({"elapsed_s": 12u64, "stats": stats});
        assert_eq!(value["elapsed_s"], 12);
        assert_eq!(value["stats"]["power"]["current"], 200.0);
        assert_eq!(value["stats"]["clockspeed"]["gpu_clockspeed"], 1800);
    }

    #[test]
    fn throttle_kinds_includes_details() {
        let mut stats = stats(60.0, 80.0, 200.0, 1800, 7300, "Power");
        stats.throttle_info = Some(BTreeMap::from([(
            "Power".to_owned(),
            vec!["SW_POWER_CAP".to_owned(), "HW_SLOWDOWN".to_owned()],
        )]));
        assert_eq!(throttle_kinds(&stats), ["Power(SW_POWER_CAP, HW_SLOWDOWN)"]);
    }

    #[test]
    fn sample_line_formats_fields() {
        let mut zero_voltage = stats(60.0, 80.0, 200.0, 1800, 7300, "Power");
        zero_voltage.voltage.gpu = Some(0);
        let mut with_pstate = stats(60.0, 80.0, 200.0, 1800, 7300, "Power");
        with_pstate.active_power_states = Some(ActivePowerStates {
            core: Some(PowerLevelId::Index(2)),
            ..Default::default()
        });

        for (stats, expected) in [
            (
                stats(60.0, 80.0, 200.0, 1800, 7300, "Power"),
                "[  12s] GPU 60°C, GPU Hotspot 80°C 200W 1800MHz mem 7300MHz 900mV fan 50% throttle Power",
            ),
            (
                zero_voltage,
                "[  12s] GPU 60°C, GPU Hotspot 80°C 200W 1800MHz mem 7300MHz fan 50% throttle Power",
            ),
            (
                with_pstate,
                "[  12s] GPU 60°C, GPU Hotspot 80°C 200W 1800MHz mem 7300MHz 900mV P2 fan 50% throttle Power",
            ),
        ] {
            assert_eq!(format_sample(&stats, Duration::from_secs(12)), expected);
        }
    }
}
