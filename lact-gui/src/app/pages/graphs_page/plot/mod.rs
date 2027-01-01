pub mod colors;
mod imp;
mod layout;

pub use colors::{ColorExt, PlotColorScheme};
pub use layout::y_limits;

use gtk::glib::{self, Object, subclass::types::ObjectSubclassIsExt};
use std::sync::{Arc, RwLock};
use vello_gpu::color::{AlphaColor, Srgb};

use crate::app::pages::graphs_page::stat::{StatType, StatsData};

const SERIES_DASHES: &[&[f64]] = &[
    &[6.0, 4.0],
    &[1.5, 4.0],
    &[8.0, 4.0, 1.5, 4.0],
    &[14.0, 4.0],
    &[8.0, 4.0, 1.5, 4.0, 1.5, 4.0],
];

/// The first series is solid, so it has no dashes
pub fn series_dashes(idx: usize) -> Option<&'static [f64]> {
    idx.checked_sub(1)
        .map(|idx| SERIES_DASHES[idx % SERIES_DASHES.len()])
}

glib::wrapper! {
    pub struct Plot(ObjectSubclass<imp::Plot>)
        @extends gtk::Widget,
        @implements gtk::Buildable, gtk::ConstraintTarget, gtk::Accessible;
}

impl Plot {
    pub fn new() -> Self {
        Object::builder().build()
    }

    pub fn set_data(&self, data: Arc<RwLock<StatsData>>) {
        self.imp().data.replace(data);
    }

    pub fn set_stats(&self, stats: Vec<StatType>) {
        self.imp().stats.replace(stats);
    }

    pub fn colors(&self) -> PlotColorScheme {
        *self.imp().colors.borrow()
    }

    pub fn set_colors(&self, colors: PlotColorScheme) {
        self.imp().colors.replace(colors);
    }
}

impl Default for Plot {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug)]
pub struct LegendLabel {
    pub text: Arc<str>,
    pub swatch: LegendSwatch,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LegendSwatch {
    pub color: AlphaColor<Srgb>,
    pub dashes: Option<&'static [f64]>,
}
