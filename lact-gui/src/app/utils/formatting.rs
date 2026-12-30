use i18n_embed_fl::fl;
use lact_schema::{DeviceStats, TemperatureKey};
use std::fmt::{self, Write as _};

use crate::{I18N, app::pages::graphs_page::stat::StatType};

pub fn fmt_value_with_unit(value: impl fmt::Display, unit: &str) -> String {
    if unit.is_empty() {
        value.to_string()
    } else {
        format!("{value} {unit}")
    }
}

/// Displays numeric values with monospace font.
/// Should be used in oftent updated data.
pub enum Mono {
    #[allow(dead_code)]
    Int(i64),
    UInt(u64),
    Float {
        value: f64,
        precision: usize,
    },
}

impl Mono {
    #[allow(dead_code)]
    pub fn int(value: impl Into<i64>) -> Self {
        Self::Int(value.into())
    }

    pub fn uint(value: impl Into<u64>) -> Self {
        Self::UInt(value.into())
    }

    pub fn float(value: impl Into<f64>, precision: usize) -> Self {
        Self::Float {
            value: value.into(),
            precision,
        }
    }
}

impl fmt::Display for Mono {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<span font_family='monospace'>")?;
        match *self {
            Self::Int(v) => write!(f, "{v}")?,
            Self::UInt(v) => write!(f, "{v}")?,
            Self::Float { value, precision } => write!(f, "{value:.prec$}", prec = precision)?,
        }
        f.write_str("</span>")
    }
}

pub fn fmt_fan_speed(stats: &DeviceStats, show_percent: bool) -> Option<String> {
    let rpm = stats.fan.speed_current.map(u64::from);
    let pct = stats.fan.percent(); // Method from Step 1

    let content = match (rpm, pct) {
        (Some(r), Some(p)) if show_percent => format!("{} RPM ({}%)", Mono::uint(r), Mono::uint(p)),
        (Some(r), _) => format!("{} RPM", Mono::uint(r)),
        (None, Some(p)) if show_percent => format!("{}%", Mono::uint(p)),
        (None, Some(p)) => format!("{}", Mono::uint(p)),
        (None, None) => return None,
    };

    Some(format!("<b>{}</b>", content))
}

pub fn fmt_throttling_text(stats: &DeviceStats) -> String {
    match &stats.throttle_info {
        Some(throttle_info) => {
            if throttle_info.is_empty() {
                fl!(I18N, "no-throttling")
            } else {
                let type_text: Vec<String> = throttle_info
                    .iter()
                    .map(|(throttle_type, details)| {
                        if details.is_empty() {
                            throttle_type.to_string()
                        } else {
                            format!("{throttle_type} ({})", details.join(", "))
                        }
                    })
                    .collect();

                type_text.join(", ")
            }
        }
        None => {
            fl!(I18N, "unknown-throttling")
        }
    }
}

const PRIMARY_TEMP_THRESHOLD: usize = 3;

pub fn fmt_temperature_text(stats: &DeviceStats) -> (Vec<String>, Vec<String>) {
    let all_primary = stats.temps.len() <= PRIMARY_TEMP_THRESHOLD;

    let mut primary = Vec::new();
    let mut secondary = Vec::new();

    for (key, entry) in &stats.temps {
        if let Some(current) = entry.value.current {
            let label = human_temperature_key(key);
            let text = format!("{label}: {}°C", Mono::float(current, 0));
            if all_primary || entry.primary {
                primary.push(text);
            } else {
                secondary.push(text);
            }
        }
    }

    (primary, secondary)
}

pub fn fmt_clockspeed(clock_mhz: Option<u64>, ratio: f64) -> String {
    format!(
        "{} {}",
        Mono::float(clock_mhz.unwrap_or(0) as f64 * ratio, 0),
        fl!(I18N, "mhz")
    )
}

pub fn fmt_timestamp_to_dt(timestamp: jiff::Timestamp) -> String {
    fmt_timestamp_to_dt_with_tz(timestamp, jiff::tz::TimeZone::system())
}

fn fmt_timestamp_to_dt_with_tz(timestamp: jiff::Timestamp, tz: jiff::tz::TimeZone) -> String {
    jiff::ZonedDateTime::new(timestamp, tz)
        .strftime("%H:%M:%S")
        .to_string()
}

pub fn fmt_stat(value: f64, stat: &StatType, peak: Option<f64>, avg: Option<f64>) -> String {
    let suffix = stat.suffix();
    let precision = stat.precision();

    let mut label = format!("{}: {value:.*}{suffix}", stat.display(), precision);

    if let Some(peak) = peak
        && stat.show_peak()
    {
        write!(label, ", Peak {peak:.*}{suffix}", precision).unwrap();
    }

    if let Some(avg) = avg {
        write!(label, ", Avg {avg:.*}{suffix}", precision).unwrap();
    }

    label
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum ByteUnit {
    Bytes = 0,
    Kibibyte = 1,
    Mebibyte = 2,
    Gibibyte = 3,
}

impl ByteUnit {
    const ALL: [Self; 4] = [Self::Bytes, Self::Kibibyte, Self::Mebibyte, Self::Gibibyte];

    fn label(self) -> String {
        match self {
            ByteUnit::Bytes => fl!(I18N, "bytes"),
            ByteUnit::Kibibyte => fl!(I18N, "kibibyte"),
            ByteUnit::Mebibyte => fl!(I18N, "mebibyte"),
            ByteUnit::Gibibyte => fl!(I18N, "gibibyte"),
        }
    }

    fn scale(self, bytes: u64) -> f64 {
        bytes as f64 / 1024.0_f64.powi(self as i32)
    }
}

pub fn fmt_human_bytes(bytes: u64, unit: Option<ByteUnit>) -> String {
    let (size, unit) = if let Some(unit) = unit {
        (unit.scale(bytes), unit)
    } else {
        let mut size = bytes as f64;
        let mut i = 0;
        while size > 2048.0 && i < ByteUnit::ALL.len() - 1 {
            size /= 1024.0;
            i += 1;
        }

        (size, ByteUnit::ALL[i])
    };

    let size_str = format!("{:.1}", size).trim_end_matches(".0").to_string();
    format!("{} {}", size_str, unit.label())
}

pub fn human_temperature_key(key: &TemperatureKey) -> String {
    match key {
        TemperatureKey::Edge => "GPU Core".to_owned(),
        TemperatureKey::Junction => "GPU Hotspot".to_owned(),
        TemperatureKey::Mem => "VRAM".to_owned(),
        TemperatureKey::Other(other) => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use amdgpu_sysfs::hw_mon::Temperature;
    use indexmap::IndexMap;
    use lact_schema::{DeviceStats, TemperatureEntry};
    use std::collections::BTreeMap;

    #[test]
    fn mono_display_formats_values() {
        assert_eq!(
            Mono::int(-5).to_string(),
            "<span font_family='monospace'>-5</span>"
        );
        assert_eq!(
            Mono::uint(42_u64).to_string(),
            "<span font_family='monospace'>42</span>"
        );
        assert_eq!(
            Mono::float(1.2, 3).to_string(),
            "<span font_family='monospace'>1.200</span>"
        );
    }

    #[test]
    fn fmt_fan_speed_formats_rpm_and_percent_with_percent_in_text() {
        let mut stats = DeviceStats::default();
        stats.fan.pwm_current = Some(0.5);
        stats.fan.speed_current = Some(3000);

        assert_eq!(
            fmt_fan_speed(&stats, true),
            Some(
                "<b><span font_family='monospace'>3000</span> RPM (<span font_family='monospace'>50</span>%)</b>"
                    .to_string()
            )
        );
    }

    #[test]
    fn fmt_fan_speed_formats_rpm_and_percent_without_percent_in_text() {
        let mut stats = DeviceStats::default();
        stats.fan.pwm_current = Some(0.5);
        stats.fan.speed_current = Some(3000);

        assert_eq!(
            fmt_fan_speed(&stats, false),
            Some("<b><span font_family='monospace'>3000</span> RPM</b>".to_string())
        );
    }

    #[test]
    fn fmt_fan_speed_formats_percent_only_with_percent_in_text() {
        let mut stats = DeviceStats::default();
        stats.fan.pwm_current = Some(1.0);

        assert_eq!(
            fmt_fan_speed(&stats, true),
            Some("<b><span font_family='monospace'>100</span>%</b>".to_string())
        );
    }

    #[test]
    fn fmt_fan_speed_formats_percent_only_without_percent_in_text() {
        let mut stats = DeviceStats::default();
        stats.fan.pwm_current = Some(1.0);

        assert_eq!(
            fmt_fan_speed(&stats, false),
            Some("<b><span font_family='monospace'>100</span></b>".to_string())
        );
    }

    #[test]
    fn fmt_throttling_text_formats_details() {
        let mut stats = DeviceStats::default();
        let mut throttle_info = BTreeMap::new();
        throttle_info.insert(
            "Thermal".to_string(),
            vec!["GPU".to_string(), "VRAM".to_string()],
        );
        throttle_info.insert("Power".to_string(), vec![]);
        stats.throttle_info = Some(throttle_info);

        assert_eq!(fmt_throttling_text(&stats), "Power, Thermal (GPU, VRAM)");
    }

    #[test]
    fn fmt_temperature_text_retains_order() {
        let stats = DeviceStats {
            temps: IndexMap::from([
                (
                    "edge".into(),
                    TemperatureEntry {
                        value: Temperature {
                            crit: None,
                            crit_hyst: None,
                            current: Some(55.0),
                        },
                        primary: true,
                        display_only: false,
                    },
                ),
                (
                    "junction".into(),
                    TemperatureEntry {
                        value: Temperature {
                            crit: None,
                            crit_hyst: None,
                            current: Some(80.0),
                        },
                        primary: true,
                        display_only: false,
                    },
                ),
            ]),
            ..Default::default()
        };

        assert_eq!(
            fmt_temperature_text(&stats).0.join(", "),
            "GPU Core: <span font_family='monospace'>55</span>°C, GPU Hotspot: <span font_family='monospace'>80</span>°C".to_string(),
        );
    }

    #[test]
    fn fmt_clockspeed_uses_localized_unit() {
        assert_eq!(
            fmt_clockspeed(Some(1000), 1.0),
            "<span font_family='monospace'>1000</span> MHz"
        );

        assert_eq!(
            fmt_clockspeed(Some(1000), 3.0),
            "<span font_family='monospace'>3000</span> MHz"
        );
    }

    #[test]
    fn fmt_timestamp_to_dt_formats_time() {
        assert_eq!(
            fmt_timestamp_to_dt_with_tz(
                jiff::Timestamp::new(0, 0).unwrap(),
                jiff::tz::TimeZone::UTC
            ),
            "00:00:00"
        );
    }

    #[test]
    fn fmt_human_bytes_formats_auto_and_fixed_units() {
        assert_eq!(fmt_human_bytes(1024, None), "1024 bytes");
        assert_eq!(fmt_human_bytes(2049, None), "2 KiB");
        assert_eq!(
            fmt_human_bytes(1_073_741_824, Some(ByteUnit::Gibibyte)),
            "1 GiB"
        );
        assert_eq!(
            fmt_human_bytes(1_610_612_736, Some(ByteUnit::Gibibyte)),
            "1.5 GiB"
        );
        assert_eq!(
            fmt_human_bytes(94_371_840, Some(ByteUnit::Gibibyte)),
            "0.1 GiB"
        );
    }

    #[test]
    fn fmt_stat_text() {
        assert_eq!(
            "GPU Usage: 50%",
            fmt_stat(50.0, &StatType::GpuUsage, None, None)
        );
        assert_eq!(
            "Clockspeed (GPU): 200 MHz",
            fmt_stat(200.0, &StatType::Clockspeed("GPU".to_owned()), None, None)
        );
        assert_eq!(
            "Power Draw: 200.0 W, Peak 150.0 W, Avg 300.0 W",
            fmt_stat(200.0, &StatType::PowerCurrent, Some(150.0), Some(300.0))
        );
    }
}
