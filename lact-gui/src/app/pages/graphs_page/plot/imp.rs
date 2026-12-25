use super::super::stat::{StatType, StatsData};
use super::PlotColorScheme;
use super::render_thread::{RenderRequest, RenderThread};
use glib::Properties;
use gtk::gdk::Texture;
use gtk::{glib, pango, prelude::*, subclass::prelude::*};
use std::cell::Cell;
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::RwLock;
use tracing::error;

#[derive(Properties, Default)]
#[properties(wrapper_type = super::Plot)]
pub struct Plot {
    #[property(get, set)]
    title: RefCell<String>,
    #[property(set)]
    dirty: Cell<bool>,
    #[property(get, set)]
    print_extra_info: Cell<bool>,
    pub(super) render_thread: RenderThread,
    #[property(get, set)]
    time_period_seconds: Cell<i64>,
    pub(super) stats: RefCell<Vec<StatType>>,
    pub(super) data: RefCell<Arc<RwLock<StatsData>>>,
}

#[glib::object_subclass]
impl ObjectSubclass for Plot {
    const NAME: &'static str = "Plot";
    type Type = super::Plot;
    type ParentType = gtk::Widget;
}

#[glib::derived_properties]
impl ObjectImpl for Plot {
    fn constructed(&self) {
        self.parent_constructed();

        let obj = self.obj();
        obj.set_height_request(250);
        obj.set_hexpand(true);
        obj.set_vexpand(true);

        // This is required to be called from the main thread to populate the list
        obj.display().dmabuf_formats();
    }
}

impl WidgetImpl for Plot {
    fn snapshot(&self, snapshot: &gtk::Snapshot) {
        let width = self.obj().width() as u32;
        let height = self.obj().height() as u32;
        let scale_factor = self
            .obj()
            .native()
            .and_then(|native| native.surface())
            .map(|surface| surface.scale())
            .unwrap_or_else(|| {
                error!("could not get scaling ratio from surface");
                1.0
            });

        if width == 0 || height == 0 {
            return;
        }

        let effective_size = (
            (width as f64 * scale_factor) as i32,
            (height as f64 * scale_factor) as i32,
        );

        let last_texture = self.get_last_texture();
        let size_changed = last_texture
            .as_ref()
            .map(|texture| (texture.width(), texture.height()) != effective_size)
            .unwrap_or(true);

        if self.dirty.replace(false) || size_changed {
            let colors = PlotColorScheme::current();

            self.render_thread.replace_render_request(RenderRequest {
                data: self.data.borrow().clone(),
                stats: self.stats.borrow().clone(),
                width,
                height,
                scale_factor,
                base_font_size: self.font_size(),
                colors,
                print_extra_info: self.print_extra_info.get(),
                time_period_seconds: self.time_period_seconds.get(),
            });
        }

        // Rendering is always behind by at least one frame, but it's not an issue
        if let Some(texture) = last_texture {
            let bounds = gtk::graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
            // Uses by default Trillinear texture filtering, which is quite good at 4x supersampling
            snapshot.append_texture(&texture, &bounds);
        }
    }
}

impl Plot {
    pub fn get_last_texture(&self) -> Option<Texture> {
        self.render_thread.get_last_texture()
    }

    /// Font size of the UI, in pixels.
    fn font_size(&self) -> f64 {
        let description = self
            .obj()
            .create_pango_context()
            .font_description()
            .unwrap_or_default();
        let size = f64::from(description.size()) / f64::from(pango::SCALE);

        if description.is_size_absolute() {
            size
        } else {
            size * 96.0 / 72.0
        }
    }
}
#[cfg(feature = "bench")]
mod benches {
    use crate::app::pages::graphs_page::{
        plot::{
            PlotColorScheme,
            render_thread::{RenderRequest, process_request},
        },
        stat::{StatType, StatsData},
    };
    use amdgpu_sysfs::{
        gpu_handle::{PerformanceLevel, PowerLevelId},
        hw_mon::Temperature,
    };
    use divan::{Bencher, counter::ItemsCount};
    use indexmap::IndexMap;
    use jiff::Timestamp;
    use lact_schema::{
        ActivePowerStates, ClockspeedStats, DeviceStats, FanStats, PmfwInfo, PowerStats,
        TemperatureEntry, VoltageStats, VramStats,
    };
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex, RwLock, mpsc},
    };

    #[divan::bench(sample_size = 10)]
    fn render_plot(bencher: Bencher) {
        let last_texture = &Mutex::new(None);
        let labels = &Mutex::new(Vec::new());
        let buffer_channel = mpsc::sync_channel(4);
        let mut render_surface = None;

        bencher
            .with_inputs(sample_plot_data)
            .input_counter(|_| ItemsCount::new(1usize))
            .bench_local_values(move |data| {
                let request = RenderRequest {
                    colors: PlotColorScheme::default(),
                    data,
                    width: 1920,
                    height: 1080,
                    scale_factor: 1.5,
                    base_font_size: 13.0,
                    time_period_seconds: 60,
                    print_extra_info: false,
                    stats: vec![
                        StatType::GpuClock,
                        StatType::GpuTargetClock,
                        StatType::VramClock,
                        StatType::GpuVoltage,
                    ],
                };

                process_request(
                    request,
                    last_texture,
                    labels,
                    &buffer_channel,
                    &mut render_surface,
                )
            });
    }

    fn sample_plot_data() -> Arc<RwLock<StatsData>> {
        let mut data = StatsData::default();

        // Simulate 1 minute plot with 4 values per second
        for sec in 0..60 {
            for milli in [0, 250, 500, 750] {
                let timestamp = Timestamp::from_millisecond(sec * 1000 + milli).unwrap();

                let stats = DeviceStats {
                    busy_percent: Some(3),
                    clockspeed: ClockspeedStats {
                        gpu_clockspeed: Some(2500 / (sec as u64 % 5 + 1)),
                        vram_clockspeed: Some(1000 / (sec as u64 % 5 + 1)),
                        target_gpu_clockspeed: None,
                        sensors: IndexMap::new(),
                    },
                    active_power_states: Some(ActivePowerStates {
                        core: Some(PowerLevelId::Index(0)),
                        memory: Some(PowerLevelId::Index(3)),
                        pcie: Some(PowerLevelId::Index(1)),
                    }),
                    fan: FanStats {
                        control_enabled: false,
                        pmfw_info: PmfwInfo::default(),
                        pwm_current: Some(0.0),
                        pwm_max: Some(1.0),
                        pwm_min: Some(0.0),
                        speed_current: Some(0),
                        speed_max: Some(3400),
                        speed_min: Some(0),
                        ..Default::default()
                    },
                    nvidia_thermal_info: Default::default(),
                    active_power_mizer_mode: None,
                    supported_power_mizer_modes: None,
                    active_pcie_link_speed: None,
                    performance_level: Some(PerformanceLevel::Auto),
                    power: PowerStats {
                        average: Some(36.0),
                        cap_current: Some(289.0),
                        cap_default: Some(289.0),
                        cap_max: Some(332.0),
                        cap_min: Some(0.0),
                        current: None,
                        sensors: HashMap::new(),
                    },
                    temps: IndexMap::from([(
                        "edge".into(),
                        TemperatureEntry {
                            value: Temperature {
                                crit: Some(100.0),
                                crit_hyst: None,
                                current: Some(56.0),
                            },
                            primary: true,
                            display_only: false,
                        },
                    )]),
                    voltage: VoltageStats {
                        gpu: Some(1200 / (sec as u64 % 5 + 1)),
                        sensors: HashMap::new(),
                    },
                    vram: VramStats {
                        total: Some(17163091968),
                        used: Some(668274688),
                        gtt_total_usable: None,
                        gtt_used: None,
                    },
                    throttle_info: None,
                };

                data.update_with_timestamp(&stats, 1.0, timestamp.as_millisecond());
            }
        }

        Arc::new(RwLock::new(data))
    }
}
