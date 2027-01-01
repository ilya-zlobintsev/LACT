pub mod colors;
mod imp;
mod layout;

pub use colors::{ColorExt, PlotColorScheme};

use gtk::glib::{self, Object, subclass::types::ObjectSubclassIsExt};
use std::sync::{Arc, RwLock};
use vello_gpu::color::{AlphaColor, Srgb};

use crate::app::pages::graphs_page::stat::{StatType, StatsData};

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
    pub color: AlphaColor<Srgb>,
}
