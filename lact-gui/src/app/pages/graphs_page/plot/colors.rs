use gtk::{gdk, glib::object::IsA, prelude::WidgetExt as _};
use vello_gpu::color::{AlphaColor, Srgb};

const fn rgba_color(r: u8, g: u8, b: u8, a: f32) -> AlphaColor<Srgb> {
    AlphaColor::from_rgb8(r, g, b).with_alpha(a)
}

#[derive(Debug, Clone, Copy)]
pub struct PlotColorScheme {
    pub background: AlphaColor<Srgb>,
    pub text: AlphaColor<Srgb>,
    pub border: AlphaColor<Srgb>,
    pub border_secondary: AlphaColor<Srgb>,
    pub throttling: AlphaColor<Srgb>,
    pub error: AlphaColor<Srgb>,
    pub warning: AlphaColor<Srgb>,
    pub accent: AlphaColor<Srgb>,
}

impl PlotColorScheme {
    const fn light(accent: AlphaColor<Srgb>) -> Self {
        Self {
            background: rgba_color(255, 255, 255, 1.0),
            text: rgba_color(0, 0, 0, 0.8),
            border: rgba_color(0, 0, 0, 0.15),
            border_secondary: rgba_color(0, 0, 0, 0.15),
            throttling: rgba_color(0, 0, 0, 0.5),
            error: rgba_color(192, 28, 40, 1.0),
            warning: rgba_color(156, 110, 3, 1.0),
            accent,
        }
    }

    const fn dark(accent: AlphaColor<Srgb>) -> Self {
        Self {
            background: rgba_color(29, 29, 32, 1.0),
            text: rgba_color(255, 255, 255, 1.0),
            border: rgba_color(255, 255, 255, 0.35),
            border_secondary: rgba_color(255, 255, 255, 0.15),
            throttling: rgba_color(255, 255, 255, 0.5),
            error: rgba_color(255, 123, 99, 1.0),
            warning: rgba_color(248, 228, 92, 1.0),
            accent,
        }
    }

    /// The accent is taken from the widget color, so the widget needs the `accent` style class
    pub fn current(widget: &impl IsA<gtk::Widget>) -> Self {
        let color = widget.color();
        let accent = AlphaColor::new([color.red(), color.green(), color.blue(), color.alpha()]);

        if adw::StyleManager::default().is_dark() {
            Self::dark(accent)
        } else {
            Self::light(accent)
        }
    }
}

pub trait ColorExt {
    fn to_cairo_pattern(&self) -> cairo::SolidPattern;

    fn to_plotters(&self) -> plotters::style::RGBAColor;

    fn to_gdk(&self) -> gdk::RGBA;
}

impl ColorExt for AlphaColor<Srgb> {
    fn to_cairo_pattern(&self) -> cairo::SolidPattern {
        let [r, g, b, a] = self.components;
        cairo::SolidPattern::from_rgba(r as f64, g as f64, b as f64, a as f64)
    }

    fn to_plotters(&self) -> plotters::style::RGBAColor {
        let [r, g, b, a] = self.components;
        plotters::style::RGBAColor(
            (r * 255.0) as u8,
            (g * 255.0) as u8,
            (b * 255.0) as u8,
            a as f64,
        )
    }

    fn to_gdk(&self) -> gdk::RGBA {
        let [r, g, b, a] = self.components;
        gdk::RGBA::new(r, g, b, a)
    }
}
