use indexmap::IndexMap;
use jiff::{SignedDuration, Timestamp};
use std::time::Duration;
use vello_gpu::kurbo::Point;

use crate::app::pages::graphs_page::stat::{StatSeriesRef, StatType};

const MIN_Y_LIMIT: f64 = 100.0;
const Y_STEPS: f64 = 5.0;

pub struct PlotLayout {
    pub width: f64,
    pub height: f64,

    pub x_range: (Timestamp, Timestamp),
    pub x_delta: SignedDuration,

    y_limits: IndexMap<&'static str, f64>,
}

impl PlotLayout {
    pub fn plan(
        (width, height): (u32, u32),
        series: &[(&StatType, StatSeriesRef<'_>)],
        time_range: Duration,
    ) -> Self {
        let x_range = x_range(series, time_range);

        Self {
            width: width as f64,
            height: height as f64,
            x_range,
            x_delta: x_range.1 - x_range.0,
            y_limits: y_limits(series, time_range),
        }
    }

    pub fn x_coord(&self, x: Timestamp) -> f64 {
        (x - self.x_range.0).as_secs_f64() / self.x_delta.as_secs_f64() * self.width
    }

    pub fn plot_coord(&self, stat: &StatType, x: Timestamp, y: f64) -> Point {
        Point::new(
            self.x_coord(x),
            self.height - y / self.y_limits[stat.suffix()] * self.height,
        )
    }
}

fn x_range(
    series: &[(&StatType, StatSeriesRef<'_>)],
    time_range: Duration,
) -> (Timestamp, Timestamp) {
    let x_end = series
        .iter()
        .flat_map(|(_, points)| points.iter())
        .map(|(x, _)| *x)
        .max()
        .unwrap_or_else(Timestamp::now);

    (x_end - time_range, x_end)
}

/// Top value of the plot for each unit, as every unit is scaled separately
pub fn y_limits(
    series: &[(&StatType, StatSeriesRef<'_>)],
    time_range: Duration,
) -> IndexMap<&'static str, f64> {
    let (x_start, _) = x_range(series, time_range);
    let mut limits = IndexMap::new();

    for (stat, points) in series {
        let max = limits.entry(stat.suffix()).or_insert(0.0);
        *max = points
            .iter()
            .filter(|(x, _)| *x >= x_start)
            .map(|(_, y)| *y)
            .fold(*max, f64::max);
    }

    for (unit, max) in &mut limits {
        *max = y_limit(*max, unit);
    }

    limits
}

fn y_limit(max: f64, unit: &str) -> f64 {
    if max < MIN_Y_LIMIT || unit == "%" {
        return MIN_Y_LIMIT;
    }

    let step_raw = max / Y_STEPS;
    let magnitude = 10f64.powf(step_raw.log10().floor());

    let multiple = [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .find(|m| m * magnitude >= step_raw)
        .unwrap_or(10.0);

    let step = multiple * magnitude;

    // Always above the max value, so that the line is not hidden by the border
    ((max / step).floor() + 1.0) * step
}
