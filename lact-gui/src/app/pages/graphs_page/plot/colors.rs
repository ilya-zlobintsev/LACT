use gtk::gdk;
use vello_gpu::color::{AlphaColor, Srgb};

const fn rgba_color(r: u8, g: u8, b: u8, a: f32) -> AlphaColor<Srgb> {
    AlphaColor::from_rgb8(r, g, b).with_alpha(a)
}

const fn rgb_color(r: u8, g: u8, b: u8) -> AlphaColor<Srgb> {
    AlphaColor::from_rgb8(r, g, b)
}

#[derive(Debug, Clone, Copy)]
pub struct PlotColorScheme {
    pub background: AlphaColor<Srgb>,
    pub text: AlphaColor<Srgb>,
    pub border: AlphaColor<Srgb>,
    pub border_secondary: AlphaColor<Srgb>,
    pub throttling: AlphaColor<Srgb>,
    pub success: AlphaColor<Srgb>,
    pub accent_bg: AlphaColor<Srgb>,
    pub error: AlphaColor<Srgb>,
    pub warning: AlphaColor<Srgb>,
    pub data_palette: &'static [AlphaColor<Srgb>],
}

impl PlotColorScheme {
    pub const LIGHT: Self = Self {
        background: rgba_color(255, 255, 255, 1.0),
        text: rgba_color(0, 0, 0, 0.8),
        border: rgba_color(0, 0, 0, 0.15),
        border_secondary: rgba_color(0, 0, 0, 0.15),
        throttling: rgba_color(0, 0, 0, 0.5),
        success: rgba_color(27, 133, 83, 1.0),
        accent_bg: rgba_color(53, 132, 228, 1.0),
        error: rgba_color(192, 28, 40, 1.0),
        warning: rgba_color(156, 110, 3, 1.0),
        data_palette: &[
            rgb_color(198, 70, 0),
            rgb_color(38, 162, 105),
            rgb_color(192, 28, 40),
            rgb_color(28, 113, 216),
            rgb_color(229, 165, 10),
        ],
    };

    pub const DARK: Self = Self {
        background: rgba_color(29, 29, 32, 1.0),
        text: rgba_color(255, 255, 255, 1.0),
        border: rgba_color(255, 255, 255, 0.35),
        border_secondary: rgba_color(255, 255, 255, 0.15),
        throttling: rgba_color(255, 255, 255, 0.5),
        success: rgba_color(143, 240, 164, 1.0),
        accent_bg: rgba_color(53, 132, 228, 1.0),
        error: rgba_color(255, 123, 99, 1.0),
        warning: rgba_color(248, 228, 92, 1.0),
        data_palette: &[
            rgb_color(246, 97, 81),
            rgb_color(87, 227, 137),
            rgb_color(248, 228, 92),
            rgb_color(98, 160, 234),
            rgb_color(255, 163, 72),
        ],
    };

    pub fn current() -> Self {
        if adw::StyleManager::default().is_dark() {
            Self::DARK
        } else {
            Self::LIGHT
        }
    }

    pub fn data_color(&self, idx: usize) -> AlphaColor<Srgb> {
        self.data_palette[idx % self.data_palette.len()]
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
