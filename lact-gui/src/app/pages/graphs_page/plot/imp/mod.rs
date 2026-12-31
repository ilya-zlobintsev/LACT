#[cfg(feature = "bench")]
mod bench;
mod render;

use std::{
    cell::{Cell, RefCell},
    cmp,
    sync::{Arc, RwLock, mpsc},
    time::{Duration, Instant},
};

use super::layout::PlotLayout;
use crate::app::{
    pages::graphs_page::{
        plot::{ColorExt, colors::PlotColorScheme, imp::render::RenderParams},
        plots_bin::PlotsBin,
        stat::{StatSeriesRef, StatType, StatsData, ThrottlingSection},
    },
    utils::formatting::{self, fmt_stat},
};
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
use gtk::{gsk, subclass::prelude::*};
use itertools::Itertools;
use jiff::Timestamp;
use render::RenderBuffer;
use tracing::trace;
use vello_gpu::kurbo::Point;

const CURSOR_SNAP_MARGIN: f64 = 10.0;
const HOVERED_TEXT_MARGIN: f64 = 5.0;

#[derive(Properties)]
#[properties(wrapper_type = super::Plot)]
pub struct Plot {
    pub(super) data: RefCell<Arc<RwLock<StatsData>>>,
    pub(super) stats: RefCell<Vec<StatType>>,
    pub(super) colors: RefCell<PlotColorScheme>,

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
        obj.set_width_request(250);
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

        let mut ctx_result = plots_bin.ctx();
        let Some(ctx) = ctx_result.as_mut() else {
            return;
        };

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

        let cursor = self
            .cursor_pos
            .borrow()
            .map(|(x, y)| {
                let x = x - layout.margins.left as f64;
                let y = y - layout.margins.top as f64;

                (x, y)
            })
            .filter(|(x, y)| {
                *x > 0.0 && *x < layout.plot_width && *y > 0.0 && *y < layout.plot_height
            })
            .map(|(x, y)| vello_gpu::kurbo::Point::new(x, y));

        let hovered_point = cursor.and_then(|cursor| {
            let cursor_time =
                layout.x_range.0 + layout.x_delta.mul_f64(cursor.x / layout.plot_width);

            series
                .iter()
                .enumerate()
                .flat_map(|(i, (_, data))| {
                    let point = data.partition_point(|(ts, _value)| *ts < cursor_time);
                    let layout = &layout;

                    data.iter()
                        .skip(point.saturating_sub(1))
                        .take(2)
                        .map(move |(ts, value)| {
                            let point = layout.plot_coord(*ts, *value);

                            HoveredPoint {
                                timestamp: *ts,
                                value: *value,
                                series: i,
                                plot_point: point,
                            }
                        })
                })
                .filter(|point| (point.plot_point.x - cursor.x).abs() < CURSOR_SNAP_MARGIN)
                .min_by(|left, right| {
                    left.plot_point
                        .distance(cursor)
                        .total_cmp(&right.plot_point.distance(cursor))
                })
        });

        let layout_time = started_at.elapsed();
        let started_at = Instant::now();

        let params = RenderParams {
            scale,
            series: &series,
            throttling: data.throttling_sections(),
            cursor,
            hovered_point,
        };

        let plot_texture = self.render(ctx, &layout, params).expect("Render error");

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

        if let Some(hovered) = hovered_point {
            self.draw_hovered_legend(
                snapshot,
                hovered,
                &series,
                data.throttling_sections(),
                &layout,
            );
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

impl Plot {
    fn draw_hovered_legend(
        &self,
        snapshot: &gtk::Snapshot,
        hovered: HoveredPoint,
        series: &[(&StatType, StatSeriesRef<'_>)],
        throttling: &[ThrottlingSection],
        layout: &PlotLayout,
    ) {
        let widget = self.obj();
        let color = widget.color();
        let colors = self.colors.borrow();

        let ts_text =
            widget.create_pango_layout(Some(&formatting::fmt_timestamp_to_dt(hovered.timestamp)));

        let stat = series[hovered.series].0;
        let value_text =
            widget.create_pango_layout(Some(&fmt_stat(hovered.value, stat, None, None)));

        let throttling_text = throttling
            .iter()
            .find(|section| {
                section.start <= hovered.timestamp
                    && section.end.is_none_or(|end| end > hovered.timestamp)
            })
            .map(|section| {
                widget.create_pango_layout(Some(&format!(
                    "Throttling: {}",
                    section.reasons.iter().join(",")
                )))
            });

        let mut text_height = (ts_text.pixel_size().1 + value_text.pixel_size().1) as f64;
        let mut text_width = cmp::max(ts_text.pixel_size().0, value_text.pixel_size().0) as f64;

        if let Some(throttling_text) = &throttling_text {
            let size = throttling_text.pixel_size();
            text_width = text_width.max(size.0 as f64);
            text_height += size.1 as f64;
        }

        let outline_width = text_width + HOVERED_TEXT_MARGIN * 2.0;
        let outline_height = text_height + HOVERED_TEXT_MARGIN * 2.0;

        if outline_width > layout.plot_width || outline_height > layout.plot_height {
            return;
        }

        let x = (hovered.plot_point.x + layout.margins.left as f64 - outline_width / 2.0).clamp(
            layout.margins.left as f64,
            layout.width as f64 - outline_width,
        );

        let mut y = hovered.plot_point.y + layout.margins.top as f64
            - outline_height
            - (HOVERED_TEXT_MARGIN * 2.0); // 2x margin for extra space above/below the point

        if y < 0.0 {
            y += outline_height + (HOVERED_TEXT_MARGIN * 4.0);
        }

        snapshot.save();

        snapshot.translate(&gtk::graphene::Point::new(x as f32, y as f32));

        let outline =
            gtk::graphene::Rect::new(0.0, 0.0, outline_width as f32, outline_height as f32);

        snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(outline, 6.0));

        let bg_color = colors.background.with_alpha(0.9).to_gdk();
        snapshot.append_color(&bg_color, &outline);
        snapshot.pop();

        snapshot.translate(&gtk::graphene::Point::new(
            HOVERED_TEXT_MARGIN as f32,
            HOVERED_TEXT_MARGIN as f32,
        ));

        snapshot.append_layout(&ts_text, &color);

        snapshot.translate(&gtk::graphene::Point::new(
            0.0,
            ts_text.pixel_size().1 as f32,
        ));
        snapshot.append_layout(&value_text, &color);

        if let Some(throttle_text) = throttling_text {
            snapshot.translate(&gtk::graphene::Point::new(
                0.0,
                value_text.pixel_size().1 as f32,
            ));
            snapshot.append_layout(&throttle_text, &color);
        }

        snapshot.restore();
    }
}

impl Default for Plot {
    fn default() -> Self {
        let (buffer_tx, buffer_rx) = mpsc::sync_channel(4);

        Self {
            buffer_tx,
            buffer_rx,
            colors: RefCell::new(PlotColorScheme::current()),
            data: RefCell::new(Arc::default()),
            cursor_pos: RefCell::new(None),
            scene: RefCell::new(vello_gpu::Scene::new(0, 0)),
            stats: RefCell::new(Vec::new()),
            time_period_seconds: Cell::new(60),
        }
    }
}

#[derive(Clone, Copy)]
pub struct HoveredPoint {
    timestamp: Timestamp,
    series: usize,
    value: f64,
    plot_point: Point,
}
