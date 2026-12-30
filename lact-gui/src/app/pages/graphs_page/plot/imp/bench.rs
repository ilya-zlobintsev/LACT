use adw::prelude::BinExt;
use amdgpu_sysfs::{
    gpu_handle::{PerformanceLevel, PowerLevelId},
    hw_mon::Temperature,
};
use gtk::{
    gdk::{self, prelude::TextureExt as _},
    glib::{object::Cast as _, subclass::types::ObjectSubclassIsExt},
    graphene,
    gsk::{self, prelude::GskRendererExt as _},
    prelude::{NativeExt as _, SnapshotExt, WidgetExt},
    subclass::widget::WidgetImpl,
};
use indexmap::IndexMap;
use jiff::Timestamp;
use lact_schema::{
    ActivePowerStates, ClockspeedStats, DeviceStats, FanStats, PmfwInfo, PowerStats,
    TemperatureEntry, VoltageStats, VramStats,
};

use crate::app::pages::graphs_page::{
    plot::Plot,
    plots_bin::PlotsBin,
    stat::{StatType, StatsData},
};
use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
    time::Duration,
};

const SIZE: (i32, i32) = (1920, 1080);

const TIME_RANGE: Duration = Duration::from_secs(60);
const STATS: &[StatType] = &[
    StatType::GpuClock,
    StatType::VramClock,
    StatType::GpuVoltage,
];

#[divan::bench(min_time = Duration::from_secs(3))]
fn render_plot(bencher: divan::Bencher) {
    let plots_bin = plots_bin();

    let plot = Plot::new();

    let data = sample_plot_data();
    plot.set_data(data);
    plot.set_stats(STATS.to_vec());
    plot.set_time_period_seconds(TIME_RANGE.as_secs() as i64);

    plots_bin.set_child(Some(&plot));
    plots_bin.map();
    plots_bin.allocate(SIZE.0, SIZE.1, -1, None);

    let snapshot = gtk::Snapshot::new();
    plots_bin.imp().snapshot(&snapshot);
    let node = snapshot.to_node().unwrap();

    let renderer = plot
        .native()
        .and_then(|n| n.renderer())
        .unwrap_or_else(|| gsk::CairoRenderer::new().upcast());
    renderer.realize(None).unwrap();

    let bounds = graphene::Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32);
    let texture: gdk::Texture = renderer.render_texture(&node, Some(&bounds));
    let path = "../target/lact_plot.png";
    texture.save_to_png(path).unwrap();
    renderer.unrealize();

    println!("Saved bench plot sample to {path}");

    bencher.bench_local(|| {
        plot.queue_draw();
        let snapshot = gtk::Snapshot::new();
        plots_bin.imp().snapshot(&snapshot);
    });
}

fn plots_bin() -> PlotsBin {
    adw::init().unwrap();

    let runtime = relm4::tokio::runtime::Runtime::new().unwrap();
    let _guard = runtime.enter();
    PlotsBin::new().unwrap()
}

fn sample_plot_data() -> Arc<RwLock<StatsData>> {
    let mut data = StatsData::default();

    // Simulate 1 minute plot with 4 values per second
    for sec in 0..60 {
        for milli in [0, 250, 500, 750] {
            let frac = (sec as f64 + milli as f64 / 1000.0) / 60.0;
            let timestamp = Timestamp::from_millisecond(sec * 1000 + milli).unwrap();

            let stats = DeviceStats {
                busy_percent: Some(3),
                clockspeed: ClockspeedStats {
                    gpu_clockspeed: Some((2500.0 * frac) as u64),
                    vram_clockspeed: Some((1000.0 * frac) as u64),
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

            data.update_with_timestamp(&stats, 1.0, timestamp);
        }
    }

    Arc::new(RwLock::new(data))
}
