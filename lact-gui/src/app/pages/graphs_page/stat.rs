use jiff::Timestamp;
use lact_schema::{DeviceStats, TemperatureKey};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

#[derive(Default, Debug)]
pub struct StatsData {
    stats: BTreeMap<StatType, Vec<(Timestamp, f64)>>,
    throttling: Vec<ThrottlingSection>,
}

#[derive(Debug)]
pub struct ThrottlingSection {
    pub start: Timestamp,
    pub end: Option<Timestamp>,
    pub reasons: BTreeSet<String>,
}

pub type StatSeriesRef<'a> = &'a [(Timestamp, f64)];

impl StatsData {
    pub fn update(&mut self, stats: &DeviceStats, vram_clock_ratio: f64) {
        let timestamp = Timestamp::now();
        self.update_with_timestamp(stats, vram_clock_ratio, timestamp);
    }

    pub fn update_with_timestamp(
        &mut self,
        stats: &DeviceStats,
        vram_clock_ratio: f64,
        timestamp: Timestamp,
    ) {
        for (name, temperature) in &stats.temps {
            if let Some(value) = temperature.value.current {
                self.stats
                    .entry(StatType::Temperature(name.clone()))
                    .or_default()
                    .push((timestamp, value.into()));
            }
        }

        for (name, value) in &stats.voltage.sensors {
            self.stats
                .entry(StatType::Voltage(name.clone()))
                .or_default()
                .push((timestamp, *value as f64));
        }

        for (name, value) in &stats.clockspeed.sensors {
            self.stats
                .entry(StatType::Clockspeed(name.clone()))
                .or_default()
                .push((timestamp, *value as f64));
        }

        for (name, value) in &stats.power.sensors {
            self.stats
                .entry(StatType::Power(name.clone()))
                .or_default()
                .push((timestamp, *value));
        }

        let stats_values = [
            (
                StatType::GpuClock,
                stats.clockspeed.gpu_clockspeed.map(|val| val as f64),
            ),
            (
                StatType::GpuTargetClock,
                stats.clockspeed.target_gpu_clockspeed.map(|val| val as f64),
            ),
            (
                StatType::VramClock,
                stats
                    .clockspeed
                    .vram_clockspeed
                    .map(|val| val as f64 * vram_clock_ratio),
            ),
            (
                StatType::GpuVoltage,
                stats.voltage.gpu.map(|val| val as f64),
            ),
            (StatType::PowerAverage, stats.power.average),
            (StatType::PowerCurrent, stats.power.current),
            (StatType::PowerCap, stats.power.cap_current),
            (
                StatType::FanPwm,
                stats.fan.pwm_current.map(|val| f64::from(val) * 100.0),
            ),
            (
                StatType::FanRpm,
                stats.fan.speed_current.map(|val| val as f64),
            ),
            (StatType::GpuUsage, stats.busy_percent.map(|val| val as f64)),
            (
                StatType::VramSize,
                stats.vram.total.map(|val| (val / 1024 / 1024) as f64),
            ),
            (
                StatType::VramUsed,
                stats.vram.used.map(|val| (val / 1024 / 1024) as f64),
            ),
            (
                StatType::GttSize,
                stats
                    .vram
                    .gtt_total_usable
                    .map(|val| (val / 1024 / 1024) as f64),
            ),
            (
                StatType::GttUsed,
                stats.vram.gtt_used.map(|val| (val / 1024 / 1024) as f64),
            ),
        ];

        for (stat_type, value) in stats_values {
            if let Some(value) = value {
                self.stats
                    .entry(stat_type)
                    .or_default()
                    .push((timestamp, value));
            }
        }

        let is_throttling = stats
            .throttle_info
            .as_ref()
            .is_some_and(|info| !info.is_empty());

        if is_throttling {
            let reasons = stats
                .throttle_info
                .iter()
                .flatten()
                .map(|(throttle_type, details)| {
                    if details.is_empty() {
                        throttle_type.clone()
                    } else {
                        format!("{throttle_type} ({})", details.join(","))
                    }
                });

            // Push a new section if there is no unfinished one
            match self.throttling.last_mut() {
                Some(last_section) if last_section.end.is_none() => {
                    last_section.reasons.extend(reasons);
                }
                _ => {
                    self.throttling.push(ThrottlingSection {
                        start: timestamp,
                        end: None,
                        reasons: reasons.collect(),
                    });
                }
            }
        } else if let Some(last_section) = self.throttling.last_mut()
            && last_section.end.is_none()
        {
            last_section.end = Some(timestamp);
        };
    }

    pub fn list_stats(&self) -> impl Iterator<Item = &StatType> {
        self.stats.keys()
    }

    pub fn throttling_sections(&self) -> &[ThrottlingSection] {
        &self.throttling
    }

    pub fn get_series<'a>(
        &'a self,
        stats: &'a [StatType],
    ) -> impl Iterator<Item = (&'a StatType, StatSeriesRef<'a>)> {
        stats
            .iter()
            .filter_map(|stat_type| Some((stat_type, self.stats.get(stat_type)?.as_slice())))
    }

    pub fn all_stats(&self) -> &BTreeMap<StatType, Vec<(Timestamp, f64)>> {
        &self.stats
    }

    pub fn first_timestamp(&self) -> Option<Timestamp> {
        self.stats
            .values()
            .filter_map(|points| points.first())
            .map(|(timestamp, _)| *timestamp)
            .min()
    }

    pub fn last_timestamp(&self) -> Option<Timestamp> {
        self.stats
            .values()
            .filter_map(|points| points.last())
            .map(|(timestamp, _)| *timestamp)
            .max()
    }

    pub fn clear(&mut self) {
        self.stats.clear();
        self.throttling.clear();
    }

    pub fn trim(&mut self, period: jiff::SignedDuration) {
        let Some(last_timestamp) = self.last_timestamp() else {
            return;
        };

        let earliest = last_timestamp - period;

        for data in self.stats.values_mut() {
            let first_valid = data.partition_point(|(timestamp, _)| *timestamp < earliest);
            data.drain(..first_valid);
        }

        let first_valid = self
            .throttling
            .partition_point(|section| section.end.is_some_and(|end| end < earliest));
        self.throttling.drain(..first_valid);

        self.stats.retain(|_, data| !data.is_empty());
    }
}

#[derive(Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Clone, Serialize, Deserialize)]
pub enum StatType {
    GpuClock,
    GpuTargetClock,
    GpuUsage,
    Temperature(TemperatureKey),
    FanRpm,
    FanPwm,
    PowerCurrent,
    PowerAverage,
    PowerCap,
    Power(String),
    VramClock,
    VramSize,
    VramUsed,
    GttSize,
    GttUsed,
    GpuVoltage,
    Clockspeed(String),
    Voltage(String),
}

impl StatType {
    pub fn display(&self) -> Cow<'static, str> {
        use StatType::*;
        match self {
            GpuClock => "Clockspeed (GPU)".into(),
            GpuTargetClock => "Clockspeed (GPU Target)".into(),
            GpuVoltage => "GPU Voltage".into(),
            VramClock => "Clockspeed (VRAM)".into(),
            VramSize => "VRAM Size".into(),
            VramUsed => "VRAM Used".into(),
            GttSize => "GTT Size".into(),
            GttUsed => "GTT Used".into(),
            GpuUsage => "GPU Usage".into(),
            Temperature(name) => format!("Temp ({name})").into(),
            Clockspeed(name) => format!("Clockspeed ({name})").into(),
            Voltage(name) => format!("Voltage ({name})").into(),
            Power(name) => format!("Power ({name})").into(),
            FanRpm => "Fan RPM".into(),
            FanPwm => "Fan".into(),
            PowerCurrent => "Power Draw".into(),
            PowerAverage => "Power Draw (Avg)".into(),
            PowerCap => "Power Cap".into(),
        }
    }

    pub fn suffix(&self) -> &'static str {
        use StatType::*;
        match self {
            GpuClock | GpuTargetClock | VramClock | Clockspeed(_) => " MHz",
            VramSize | VramUsed | GttSize | GttUsed => " MiB",
            GpuVoltage | Voltage(_) => " mV",
            Temperature(_) => "℃",
            FanRpm => " RPM",
            FanPwm => "%",
            GpuUsage => "%",
            PowerCurrent | PowerAverage | PowerCap | Power(_) => " W",
        }
    }

    /// How many digits should be formatted
    pub fn precision(&self) -> usize {
        use StatType::*;
        match self {
            GpuClock | GpuTargetClock | VramClock | Clockspeed(_) => 0,
            FanPwm => 1,
            FanRpm => 0,
            PowerCurrent | PowerAverage | Power(_) => 1,
            PowerCap => 0,
            Temperature(_) => 1,
            GpuUsage | VramSize | VramUsed | GttSize | GttUsed => 0,
            GpuVoltage | Voltage(_) => 0,
        }
    }

    pub fn show_peak(&self) -> bool {
        use StatType::*;
        !matches!(self, VramSize | PowerCap)
    }
}
