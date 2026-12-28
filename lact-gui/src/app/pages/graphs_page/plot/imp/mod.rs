mod render;

use std::{
    cell::{Cell, RefCell},
    sync::{Arc, RwLock, mpsc},
    time::{Duration, Instant},
};

use super::layout::PlotLayout;
use crate::app::pages::graphs_page::{
    plot::colors::PlotColorScheme,
    plots_bin::PlotsBin,
    stat::{StatType, StatsData},
};
use gtk::subclass::prelude::*;
use gtk::{
    gdk::prelude::{SurfaceExt as _, TextureExt},
    glib::{
        self, Properties,
        object::{Cast, CastNone as _, ObjectExt as _},
        subclass::{object::ObjectImpl, types::ObjectSubclass},
        types::StaticType as _,
    },
    prelude::{NativeExt as _, SnapshotExt as _, WidgetExt as _},
    subclass::widget::WidgetImpl,
};
use itertools::Itertools;
use render::RenderBuffer;
use tracing::trace;

#[derive(Properties)]
#[properties(wrapper_type = super::Plot)]
pub struct Plot {
    pub(super) data: RefCell<Arc<RwLock<StatsData>>>,
    pub(super) stats: RefCell<Vec<StatType>>,
    pub(super) colors: PlotColorScheme,

    buffer_rx: mpsc::Receiver<RenderBuffer>,
    buffer_tx: mpsc::SyncSender<RenderBuffer>,
    scene: RefCell<vello_gpu::Scene>,

    #[property(get, set)]
    time_period_seconds: Cell<i64>,

    cursor_pos: RefCell<Option<(f64, f64)>>,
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

        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(glib::clone!(
            #[weak]
            obj,
            move |_, x, y| {
                obj.imp().cursor_pos.replace(Some((x, y)));
                obj.queue_draw();
            }
        ));
        motion.connect_leave(glib::clone!(
            #[weak]
            obj,
            move |_| {
                obj.imp().cursor_pos.take();
                obj.queue_draw();
            }
        ));
        obj.add_controller(motion);
    }
}

impl WidgetImpl for Plot {
    fn snapshot(&self, snapshot: &gtk::Snapshot) {
        let plots_bin = self
            .obj()
            .ancestor(PlotsBin::static_type())
            .and_downcast::<PlotsBin>()
            .expect("Must be inside a PlotsBin");
        let mut ctx = plots_bin.ctx();

        let width = self.obj().width() as u32;
        let height = self.obj().height() as u32;

        let scale = self
            .obj()
            .native()
            .and_then(|native| native.surface())
            .map(|surface| surface.scale())
            .unwrap_or(1.0);

        if width == 0 || height == 0 {
            return;
        }

        let time_range = Duration::from_secs(self.time_period_seconds.get() as u64);
        let stats = self.stats.borrow();

        let data = self.data.borrow();
        let data = data.read().unwrap();

        let started_at = Instant::now();

        let series = data.get_series(&stats).collect_vec();

        if series
            .iter()
            .flat_map(|(_, data)| data.iter())
            .next()
            .is_none()
        {
            return;
        }

        let layout = PlotLayout::plan(
            (width, height),
            &series,
            time_range,
            self.obj().upcast_ref(),
        )
        .expect("Could not plan");

        let layout_time = started_at.elapsed();
        let started_at = Instant::now();

        let plot_texture = self
            .render(&mut ctx, &layout, scale, &series)
            .expect("Render error");

        let render_time = started_at.elapsed();
        let started_at = Instant::now();

        let bounds = gtk::graphene::Rect::new(
            0.0 + layout.margins.left as f32,
            0.0 + layout.margins.top as f32,
            (plot_texture.width() as f64 / scale) as f32,
            (plot_texture.height() as f64 / scale) as f32,
        );

        snapshot.append_texture(&plot_texture, &bounds);

        let color = self.obj().color();

        for (timestamp, x_label) in &layout.x_labels {
            snapshot.save();

            let point = layout.x_label_coord(*timestamp, x_label);
            snapshot.translate(&point);
            snapshot.append_layout(x_label, &color);

            snapshot.restore();
        }

        for (value, y_label) in &layout.y_labels {
            snapshot.save();

            let point = layout.y_label_coord(*value, y_label);
            snapshot.translate(&point);
            snapshot.append_layout(y_label, &color);

            snapshot.restore();
        }

        let overlay_time = started_at.elapsed();

        trace!(
            ?stats,
            ?layout_time,
            ?render_time,
            ?overlay_time,
            "plot render submitted"
        );
    }
}

impl Default for Plot {
    fn default() -> Self {
        let (buffer_tx, buffer_rx) = mpsc::sync_channel(4);

        Self {
            buffer_tx,
            buffer_rx,
            colors: PlotColorScheme::current(),
            data: RefCell::new(Arc::default()),
            cursor_pos: RefCell::new(None),
            scene: RefCell::new(vello_gpu::Scene::new(0, 0)),
            stats: RefCell::new(Vec::new()),
            time_period_seconds: Cell::new(60),
        }
    }
}
