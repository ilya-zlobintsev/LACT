use crate::CliContext;
use anyhow::{Context, Result, bail};
use lact_client::DaemonClient;
use lact_schema::{DeviceStats, args::cli::BenchArgs};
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
    let probe_timeout = Duration::from_millis(args.watchdog_timeout);

    let stats = probe(&id, probe_timeout)
        .await
        .context("GPU did not respond before starting the command")?;
    println!("{}", format_sample(&stats, Duration::ZERO));

    let (program, rest) = args.command.split_first().context("No command given")?;
    let mut child = tokio::process::Command::new(program)
        .args(rest)
        .spawn()
        .with_context(|| format!("Could not start '{program}'"))?;

    let started = Instant::now();
    let mut ticker = tokio::time::interval(Duration::from_secs(args.interval));
    ticker.tick().await;
    let mut failures = 0u32;
    let mut samples = Vec::new();

    let outcome = loop {
        tokio::select! {
            status = child.wait() => break Outcome::Exited(status.context("Could not wait for command")?),
            _ = ticker.tick() => {
                match probe(&id, probe_timeout).await {
                    Ok(stats) => {
                        failures = 0;
                        println!("{}", format_sample(&stats, started.elapsed()));
                        samples.push(stats);
                    }
                    Err(err) => {
                        failures += 1;
                        eprintln!("probe failed ({failures}/{}): {err:#}", args.max_failures);
                        if failures >= args.max_failures {
                            break Outcome::Hung;
                        }
                    }
                }
            }
        }
    };

    let status = match outcome {
        Outcome::Exited(status) => status,
        Outcome::Hung => {
            child.kill().await.context("Could not kill command")?;
            let _ = child.wait().await;
            print_summary(&id, &Summary::from_samples(&samples), started.elapsed());
            bail!("GPU {id} stopped responding; command killed");
        }
    };

    print_summary(&id, &Summary::from_samples(&samples), started.elapsed());

    if !status.success() {
        bail!("Command failed: {status}");
    }
    Ok(())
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
    if let Some(pwm) = stats.fan.pwm_current {
        let _ = write!(out, " fan {:.0}%", f64::from(pwm) / 255.0 * 100.0);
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
    clock_avg: Option<f64>,
    clock_max: Option<u64>,
    vram_clock_max: Option<u64>,
    throttles: BTreeSet<String>,
}

impl Summary {
    fn from_samples(samples: &[DeviceStats]) -> Self {
        let mut summary = Self {
            samples: samples.len(),
            ..Default::default()
        };
        let mut power_sum = 0.0;
        let mut power_count = 0u32;
        let mut clock_sum = 0u64;
        let mut clock_count = 0u32;

        for stats in samples {
            for (name, entry) in &stats.temps {
                if let Some(value) = entry.value.current {
                    let max = summary.max_temps.entry(name.clone()).or_insert(value);
                    *max = max.max(value);
                }
            }
            if let Some(power) = stats.power.current {
                power_sum += power;
                power_count += 1;
                summary.power_max = Some(summary.power_max.unwrap_or(power).max(power));
            }
            if let Some(clock) = stats.clockspeed.gpu_clockspeed {
                clock_sum += clock;
                clock_count += 1;
                summary.clock_max = Some(summary.clock_max.unwrap_or(clock).max(clock));
            }
            if let Some(clock) = stats.clockspeed.vram_clockspeed {
                summary.vram_clock_max = Some(summary.vram_clock_max.unwrap_or(clock).max(clock));
            }
            summary.throttles.extend(throttle_kinds(stats));
        }

        if power_count > 0 {
            summary.power_avg = Some(power_sum / f64::from(power_count));
        }
        if clock_count > 0 {
            summary.clock_avg = Some(clock_sum as f64 / f64::from(clock_count));
        }
        summary
    }
}

fn print_summary(id: &str, summary: &Summary, elapsed: Duration) {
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
    use amdgpu_sysfs::hw_mon::Temperature;
    use lact_schema::{ClockspeedStats, FanStats, PowerStats, TemperatureEntry, VoltageStats};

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
                ("GPU".to_owned(), temp_entry(temp)),
                ("GPU Hotspot".to_owned(), temp_entry(hotspot)),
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
                pwm_current: Some(128),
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
        assert_eq!(summary.max_temps["GPU"], 70.0);
        assert_eq!(summary.max_temps["GPU Hotspot"], 80.0);
        assert_eq!(summary.power_avg, Some(205.0));
        assert_eq!(summary.power_max, Some(210.0));
        assert_eq!(summary.clock_avg, Some(1850.0));
        assert_eq!(summary.clock_max, Some(1900));
        assert_eq!(summary.vram_clock_max, Some(7500));
        assert_eq!(
            summary.throttles,
            BTreeSet::from(["Power".to_owned(), "Thermal".to_owned()])
        );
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

        for (stats, expected) in [
            (
                stats(60.0, 80.0, 200.0, 1800, 7300, "Power"),
                "[  12s] GPU 60°C, GPU Hotspot 80°C 200W 1800MHz mem 7300MHz 900mV fan 50% throttle Power",
            ),
            (
                zero_voltage,
                "[  12s] GPU 60°C, GPU Hotspot 80°C 200W 1800MHz mem 7300MHz fan 50% throttle Power",
            ),
        ] {
            assert_eq!(format_sample(&stats, Duration::from_secs(12)), expected);
        }
    }
}
