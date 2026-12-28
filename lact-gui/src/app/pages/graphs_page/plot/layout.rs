use anyhow::Context as _;
use gtk::{pango, prelude::WidgetExt};
use itertools::Itertools as _;
use jiff::{SignedDuration, Timestamp};
use std::time::Duration;

use crate::app::{
    pages::graphs_page::stat::{StatSeriesRef, StatType},
    utils::formatting,
};

const TIME_INTERVALS: &[Duration] = &[
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_mins(1),
    Duration::from_mins(5),
    Duration::from_mins(15),
];
const MAX_LABELS: usize = 5;
const LABEL_MARGIN: u32 = 10;

pub struct PlotLayout {
    pub width: u32,
    pub height: u32,

    pub plot_width: f64,
    pub plot_height: f64,

    pub margins: PlotMargins,

    pub x_range: (Timestamp, Timestamp),
    pub y_max: f64,
    pub x_delta: SignedDuration,

    pub x_labels: Vec<(Timestamp, pango::Layout)>,
    pub y_labels: Vec<(f64, pango::Layout)>,
}

impl PlotLayout {
    pub fn plan(
        (width, height): (u32, u32),
        series: &[(&StatType, StatSeriesRef<'_>)],
        time_range: Duration,
        widget: &gtk::Widget,
    ) -> anyhow::Result<Self> {
        let unit = if series.len() >= 2 {
            let mut metric = series[0].0.suffix();
            // Only display a suffix if it's the same across all metrics on the plot
            for (stat, _) in &series[1..] {
                if stat.suffix() != metric {
                    metric = "";
                    break;
                }
            }
            metric
        } else {
            series
                .first()
                .map(|(stat, _)| stat.suffix())
                .unwrap_or_default()
        };

        let x_end = series
            .iter()
            .flat_map(|(_, points)| points.iter())
            .map(|(x, _)| *x)
            .max()
            .context("Should have data")?;

        let x_range = (x_end - time_range, x_end);

        let y_max = series
            .iter()
            .flat_map(|(_, points)| points.iter())
            .map(|(_, y)| *y)
            .max_by(f64::total_cmp)
            .context("Should have data")?
            .max(100.0);

        let mut x_labels = Vec::with_capacity(MAX_LABELS);

        let x_step = *TIME_INTERVALS
            .iter()
            .find(|interval| (time_range.as_secs() / interval.as_secs()) < MAX_LABELS as u64)
            .unwrap_or_else(|| TIME_INTERVALS.last().unwrap());

        let x_start = (x_range.0.as_second() as u64).next_multiple_of(x_step.as_secs());
        let mut label_value = Timestamp::from_second(x_start as i64).unwrap();

        while label_value <= x_range.1 {
            let text_layout =
                widget.create_pango_layout(Some(&formatting::fmt_timestamp_to_dt(label_value)));

            x_labels.push((label_value, text_layout));
            label_value += x_step;
        }

        let mut y_labels = Vec::with_capacity(MAX_LABELS);

        let y_step_raw = y_max / MAX_LABELS as f64;
        let magnitude = 10f64.powf(y_step_raw.log10().floor());

        let multiple = [1.0, 2.0, 5.0, 10.0]
            .into_iter()
            .find(|m| m * magnitude >= y_step_raw)
            .unwrap_or(10.0);

        let y_step = (multiple * magnitude).max(1.0);

        let y_max = y_max * 1.1;

        let mut label_value = 0.0;

        while label_value <= y_max {
            let text_layout = widget.create_pango_layout(Some(&format!("{label_value}{unit}")));

            y_labels.push((label_value, text_layout));
            label_value += y_step;
        }

        let y_label_sizes = y_labels
            .iter()
            .map(|(_, layout)| layout.pixel_size())
            .collect_vec();
        // let .max()
        //                 .unwrap_or(0);

        let left_margin = y_label_sizes
            .iter()
            .map(|(width, _)| *width as u32)
            .max()
            .unwrap_or(0)
            + LABEL_MARGIN;

        let top_margin = y_label_sizes
            .iter()
            .map(|(_, height)| *height as u32 / 2)
            .max()
            .unwrap_or(0)
            + LABEL_MARGIN;

        let bottom_margin = x_labels
            .iter()
            .map(|(_, layout)| layout.pixel_size().1 as u32)
            .max()
            .unwrap_or(0)
            + LABEL_MARGIN;

        let margins = PlotMargins {
            left: left_margin,
            right: 0,
            top: top_margin,
            bottom: bottom_margin,
        };

        let x_delta = x_range.1 - x_range.0;

        Ok(Self {
            width,
            height,
            plot_width: (width - margins.left - margins.right) as f64,
            plot_height: (height - margins.top - margins.bottom) as f64,
            margins,
            x_range,
            y_max,
            x_delta,
            x_labels,
            y_labels,
        })
    }

    pub fn plot_coord(&self, x: jiff::Timestamp, y: f64) -> vello_gpu::kurbo::Point {
        let x = (x - self.x_range.0).as_secs_f64() / self.x_delta.as_secs_f64() * self.plot_width;
        let y = self.plot_height - y / self.y_max * self.plot_height;

        vello_gpu::kurbo::Point::new(x, y)
    }

    pub fn x_label_coord(
        &self,
        time: jiff::Timestamp,
        text: &pango::Layout,
    ) -> gtk::graphene::Point {
        let (text_width, _) = text.pixel_size();
        let x_margin = self.width as f32 - self.plot_width as f32;

        let x = x_margin + self.plot_coord(time, 0.0).x as f32 - (text_width as f32 / 2.0);
        let x = x.clamp(x_margin, (self.width - text_width as u32) as f32);

        let y = (self.plot_height + self.margins.top as f64 + LABEL_MARGIN as f64) as f32;

        gtk::graphene::Point::new(x, y)
    }

    pub fn y_label_coord(&self, value: f64, text: &pango::Layout) -> gtk::graphene::Point {
        let (text_width, text_height) = text.pixel_size();

        let x = self.margins.left - LABEL_MARGIN - text_width as u32;
        let y = self.plot_coord(self.x_range.0, value).y + self.margins.top as f64
            - (text_height as f64 / 2.0);

        gtk::graphene::Point::new(x as f32, y as f32)
    }
}

pub struct PlotMargins {
    pub left: u32,
    pub right: u32,
    pub top: u32,
    pub bottom: u32,
}
