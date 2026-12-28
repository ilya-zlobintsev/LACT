use crate::{
    I18N,
    app::{
        APP_BROKER,
        msg::AppMsg,
        pages::graphs_page::plot::{ColorExt, PlotColorScheme},
        utils::formatting::fmt_value_with_unit,
    },
};
use amdgpu_sysfs::gpu_handle::PowerLevelId;
use gtk::{gdk, prelude::*};
use i18n_embed_fl::fl;
use indexmap::IndexMap;
use lact_schema::{ClocksTable, DeviceStats, NvidiaVfPoint, config};
use plotters::{
    chart::{ChartBuilder, SeriesLabelPosition},
    prelude::{Circle, EmptyElement, IntoDrawingArea as _, Rectangle, Text},
    series::{AreaSeries, DashedLineSeries, LineSeries, PointSeries},
    style::{Color as _, ShapeStyle, TextStyle, text_anchor::Pos},
};
use plotters_cairo::CairoBackend;
use relm4::{ComponentParts, RelmObjectExt as _, RelmWidgetExt as _, binding::BoolBinding, css};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};
use std::{cmp, fmt::Write as _};

// In percentage
const POINT_VOLTAGE_HOVER_MARGIN: f32 = 0.01;
const POINT_FREQ_HOVER_MARGIN: f32 = 0.03;

// In MHz
const VISIBLE_FREQ_RANGE_PADDING_MIN: u32 = 100;
const VISIBLE_FREQ_RANGE_PADDING_MAX: u32 = 300;

#[derive(Clone)]
pub struct VfCurveEditor {
    /// `freq` is drawn and dragged, `freq_offset` is what gets exported - see [`set_point_freq`]
    points: Rc<RefCell<Vec<NvidiaVfPoint>>>,
    stats: Rc<RefCell<Arc<DeviceStats>>>,
    allow_editing: BoolBinding,
    locked_clocks_range: Rc<Cell<Option<(u32, u32)>>>,
    freq_range: Rc<Cell<Option<(u32, u32)>>>,

    visible_range_start: gtk::Adjustment,
    visible_range_end: gtk::Adjustment,

    // Passed from app
    global_settings_changed: BoolBinding,

    cursor_position: Rc<Cell<Option<(f64, f64)>>>,
    hovered_coords: Rc<Cell<Option<(u32, u32)>>>,
    hovered_point: Rc<Cell<Option<usize>>>,
    dragging_point: Rc<Cell<Option<usize>>>,
    drag_modifiers: Rc<Cell<gdk::ModifierType>>,
    // This is stored to avoid updating the range mid-drag
    cached_y_spec: Rc<Cell<Option<(u32, u32)>>>,

    selected_range_start: Rc<Cell<Option<usize>>>,
    selected_range_end: Rc<Cell<Option<usize>>>,
}

pub struct VfCurveEditorInit {
    pub global_settings_changed: BoolBinding,
    pub allow_editing: BoolBinding,
}

#[derive(Debug)]
pub enum VfCurveEditorMsg {
    Show,
    Clocks(Option<Arc<ClocksTable>>),
    Stats(Arc<DeviceStats>),
    CursorUpdate {
        x: f64,
        y: f64,
        modifiers: gdk::ModifierType,
    },
    DragStart,
    DragEnd,
    FlattenCurve,
    FlattenSelection,
    ResetCurve,
}

#[relm4::component(pub)]
impl relm4::Component for VfCurveEditor {
    type Init = VfCurveEditorInit;
    type Input = VfCurveEditorMsg;
    type Output = ();
    type CommandOutput = ();

    view! {
        #[root]
        adw::Window {
            set_application: Some(&relm4::main_application()),
            set_hide_on_close: true,
            set_default_size: (1100, 700),
            set_title: Some(&fl!(I18N, "vf-curve-editor")),

            adw::ToolbarView {
                add_top_bar = &adw::HeaderBar {},

                #[wrap(Some)]
                set_content = &gtk::Box {
                    set_orientation: gtk::Orientation::Vertical,
                    set_margin_all: 15,
                    set_spacing: 10,

                    gtk::Box {
                        set_orientation: gtk::Orientation::Horizontal,
                        set_halign: gtk::Align::Center,
                        set_spacing: 10,

                        gtk::Label {
                            set_markup: &fl!(I18N, "nvidia-vf-curve-warning"),
                            add_css_class: css::WARNING,
                            add_css_class: css::HEADING,
                        },

                    },


                    #[name = "drawing_area"]
                    gtk::DrawingArea {
                        set_expand: true,

                        set_draw_func[model] => move |_, ctx, width, height| {
                            model.draw_chart(ctx, width, height, PlotColorScheme::current());
                        },

                        add_controller = gtk::GestureClick {
                            connect_pressed[sender] => move |gesture, _, x, y| {
                                let modifiers = gesture.current_event_state();

                                sender.input(VfCurveEditorMsg::DragStart);
                                sender.input(VfCurveEditorMsg::CursorUpdate { x, y, modifiers });
                            },
                            connect_released[sender] => move |_, _, _x, _y| {
                                sender.input(VfCurveEditorMsg::DragEnd);
                            }
                        },

                        add_controller = gtk::GestureClick {
                            set_button: gdk::BUTTON_SECONDARY,
                            connect_pressed[drawing_area, point_menu, model] => move |_, _, x, y| {
                                if model.hovered_point.get().is_none() || !model.allow_editing.value() {
                                    return;
                                }

                                point_menu.set_parent(&drawing_area);
                                point_menu.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                                point_menu.popup();

                            },
                        },

                        add_controller = gtk::EventControllerMotion {
                            connect_motion[sender] => move |motion, x, y| {
                                let modifiers = motion.current_event_state();
                                sender.input(VfCurveEditorMsg::CursorUpdate { x, y, modifiers });
                            },
                        },

                        #[watch]
                        set_cursor: if model.dragging_point.get().is_some() {
                            gdk::Cursor::from_name("move", None)
                        } else if model.selected_range_start.get().is_some() && model.selected_range_end.get().is_none() {
                            gdk::Cursor::from_name("col-resize", None)
                        } else {
                            None
                        }.as_ref(),
                    },

                    gtk::Box {
                        set_orientation: gtk::Orientation::Horizontal,
                        set_spacing: 5,

                        gtk::Label {
                            set_label: &fl!(I18N, "vf-curve-visible-range"),
                            add_css_class: css::HEADING,
                        },

                        gtk::Scale {
                            set_adjustment: &model.visible_range_start,
                            set_draw_value: true,
                            set_width_request: 150,
                            set_value_pos: gtk::PositionType::Right,
                            set_digits: 0,
                        },


                        gtk::Label {
                            set_label: &fl!(I18N, "vf-curve-visible-range-to"),
                            add_css_class: css::HEADING,
                        },

                        gtk::Scale {
                            set_adjustment: &model.visible_range_end,
                            set_draw_value: true,
                            set_width_request: 150,
                            set_value_pos: gtk::PositionType::Right,
                            set_digits: 0,
                        },

                        #[name = "editing_disabled_label"]
                        gtk::Label {
                            set_label: &fl!(I18N, "vf-curve-editing-disabled"),
                            set_halign: gtk::Align::Center,
                            set_hexpand: true,
                            set_valign: gtk::Align::Center,
                            add_css_class: css::DIM_LABEL,
                        },

                        gtk::Box {
                            set_orientation: gtk::Orientation::Horizontal,
                            set_spacing: 5,
                            set_halign: gtk::Align::End,
                            set_hexpand: true,
                            add_write_only_binding: (&model.allow_editing, "visible"),

                            gtk::Button {
                                set_label: &fl!(I18N, "default-button"),
                                add_css_class: css::DESTRUCTIVE_ACTION,
                                set_valign: gtk::Align::Center,

                                #[watch]
                                set_sensitive: curve_has_offsets(&model.points.borrow()),

                                connect_clicked => VfCurveEditorMsg::ResetCurve,
                                connect_clicked => move |_| {
                                    APP_BROKER.send(AppMsg::SettingsChanged);
                                }
                            },

                            gtk::Button {
                                set_label: &fl!(I18N, "apply-button"),
                                add_binding: (&model.global_settings_changed, "sensitive"),
                                add_css_class: css::SUGGESTED_ACTION,
                                set_valign: gtk::Align::Center,

                                connect_clicked => move |_| {
                                    APP_BROKER.send(AppMsg::ApplyChanges);
                                },
                            },
                        },
                    },
                },
            },
        },

        #[name = "point_menu"]
        gtk::Popover {
            add_css_class: css::MENU,

            connect_closed => |popover| {
                popover.unparent();
            },

            gtk::Box {
                add_css_class: css::FLAT,
                set_orientation: gtk::Orientation::Vertical,

                gtk::Button {
                    set_label: &fl!(I18N, "vf-curve-flatten-selection"),
                    connect_clicked => VfCurveEditorMsg::FlattenSelection,
                    connect_clicked[point_menu] => move |_| {
                        point_menu.popdown();
                    },
                    add_css_class: css::FLAT,
                    #[watch]
                    set_visible: model.selected_range_start.get().is_some() && model.selected_range_end.get().is_some(),
                },

                gtk::Button {
                    set_label: &fl!(I18N, "vf-curve-flatten-right"),
                    connect_clicked => VfCurveEditorMsg::FlattenCurve,
                    connect_clicked[point_menu] => move |_| {
                        point_menu.popdown();
                    },
                    add_css_class: css::FLAT,
                },
            },
        }
    }

    fn init(
        VfCurveEditorInit {
            global_settings_changed,
            allow_editing,
        }: Self::Init,
        root: Self::Root,
        sender: relm4::ComponentSender<Self>,
    ) -> relm4::ComponentParts<Self> {
        let model = Self {
            points: Rc::default(),
            stats: Rc::default(),
            global_settings_changed,
            locked_clocks_range: Rc::default(),
            freq_range: Rc::default(),
            allow_editing,
            cursor_position: Rc::new(Cell::new(None)),
            visible_range_start: gtk::Adjustment::new(30.0, 0.0, 100.0, 1.0, 10.0, 0.0),
            visible_range_end: gtk::Adjustment::new(100.0, 0.0, 100.0, 1.0, 10.0, 0.0),
            hovered_coords: Rc::new(Cell::new(None)),
            hovered_point: Rc::new(Cell::new(None)),
            dragging_point: Rc::new(Cell::new(None)),
            drag_modifiers: Rc::new(Cell::new(gdk::ModifierType::empty())),
            cached_y_spec: Rc::new(Cell::new(None)),
            selected_range_start: Rc::new(Cell::new(None)),
            selected_range_end: Rc::new(Cell::new(None)),
        };

        let widgets = view_output!();

        let drawing_area = widgets.drawing_area.clone();
        model
            .allow_editing
            .connect_value_notify(move |_| drawing_area.queue_draw());

        model
            .allow_editing
            .bind_property("value", &widgets.editing_disabled_label, "visible")
            .invert_boolean()
            .sync_create()
            .build();

        ComponentParts { model, widgets }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: Self::Input,
        sender: relm4::ComponentSender<Self>,
        root: &Self::Root,
    ) {
        match msg {
            VfCurveEditorMsg::Show => {
                root.present();
            }
            VfCurveEditorMsg::Clocks(clocks_table) => {
                let mut points = self.points.borrow_mut();
                points.clear();
                self.locked_clocks_range.take();
                self.freq_range.take();

                if let Some(ClocksTable::Nvidia(nvidia_table)) = clocks_table.as_deref() {
                    points.extend_from_slice(&nvidia_table.gpu_vf_curve);
                    self.locked_clocks_range.set(nvidia_table.gpu_locked_clocks);
                    let offset_range = nvidia_table
                        .gpu_offsets
                        .get(&0)
                        .map(|offset| (offset.min, offset.max));
                    self.freq_range
                        .set(Self::freq_limits_range(&points, offset_range));
                }

                if points.is_empty() {
                    root.set_visible(false);
                }
            }
            VfCurveEditorMsg::Stats(device_stats) => {
                *self.stats.borrow_mut() = device_stats;
            }
            VfCurveEditorMsg::CursorUpdate { x, y, modifiers } => {
                self.cursor_position.set(Some((x, y)));
                self.drag_modifiers.set(modifiers);
            }
            VfCurveEditorMsg::DragStart => {
                if !self.allow_editing.value() {
                    return;
                }

                self.cached_y_spec.take();

                if let Some(point) = self.hovered_point.get() {
                    self.dragging_point.set(Some(point));
                } else {
                    self.selected_range_start
                        .set(self.hovered_coords.get().map(|(x, _)| x as usize));
                    self.selected_range_end.set(None);
                }
            }
            VfCurveEditorMsg::DragEnd => {
                let was_dragging_point = self.dragging_point.take().is_some();
                self.cached_y_spec.take();

                if was_dragging_point {
                    APP_BROKER.send(AppMsg::SettingsChanged);
                } else if self.allow_editing.value()
                    && let Some(selected_start) = self.selected_range_start.get()
                {
                    if let Some(selected_end) = self.hovered_coords.get().map(|(x, _)| x as usize)
                        && self.points.borrow().iter().any(|p| {
                            cmp::min(selected_start, selected_end) < (p.voltage as usize)
                                && (p.voltage as usize) < cmp::max(selected_start, selected_end)
                        })
                    {
                        self.selected_range_end.set(Some(selected_end));
                    } else {
                        self.selected_range_start.set(None);
                        self.selected_range_end.set(None);
                    }
                }
            }
            VfCurveEditorMsg::FlattenCurve => {
                if let Some(base_point_idx) = self.hovered_point.get() {
                    let (start, end) = self.visible_points_range();
                    let mut points = self.points.borrow_mut();
                    let points = &mut points[start..end];

                    let target_freq = points[base_point_idx].freq;

                    for point in points.iter_mut().skip(base_point_idx) {
                        set_point_freq(point, target_freq);
                    }

                    APP_BROKER.send(AppMsg::SettingsChanged);
                }
            }

            VfCurveEditorMsg::FlattenSelection => {
                if let Some(base_point_idx) = self.hovered_point.get()
                    && let Some((selected_volt_start, selected_volt_end)) =
                        self.get_selected_voltage_range()
                {
                    let (start, end) = self.visible_points_range();
                    let mut points = self.points.borrow_mut();
                    let points = &mut points[start..end];

                    let target_freq = points[base_point_idx].freq;

                    for point in points.iter_mut() {
                        if (selected_volt_start..=selected_volt_end)
                            .contains(&(point.voltage as usize))
                        {
                            set_point_freq(point, target_freq);
                        }
                    }

                    APP_BROKER.send(AppMsg::SettingsChanged);
                }
            }
            VfCurveEditorMsg::ResetCurve => {
                let mut points = self.points.borrow_mut();
                for point in points.iter_mut() {
                    point.freq = point.base_freq;
                    point.freq_offset = 0;
                }
            }
        }

        self.update_view(widgets, sender);
    }

    fn post_view() {
        drawing_area.queue_draw();
    }
}

impl VfCurveEditor {
    fn draw_chart(&self, ctx: &cairo::Context, width: i32, height: i32, colors: PlotColorScheme) {
        let (visible_start, visible_end) = self.visible_points_range();

        let mut points = self.points.borrow_mut();

        let points = &mut points[visible_start..visible_end];

        if points.is_empty() {
            return;
        }

        let backend = CairoBackend::new(ctx, (width as u32, height as u32)).unwrap();

        let root = backend.into_drawing_area();
        root.fill(&colors.background.to_plotters()).unwrap();

        let min_point = points.first().unwrap();
        let max_point = points.last().unwrap();

        let x_spec = min_point.base_voltage..max_point.base_voltage;
        let Some(freq_range) = self.freq_range.get() else {
            return;
        };

        let y_range = if self.dragging_point.get().is_some() {
            self.cached_y_spec.get().or_else(|| {
                let y_range = Self::visible_freq_range(points, freq_range);
                self.cached_y_spec.set(y_range);
                y_range
            })
        } else {
            Self::visible_freq_range(points, freq_range)
        };
        let Some((y_start, y_end)) = y_range else {
            return;
        };
        let y_spec = y_start..y_end;

        let mut chart = ChartBuilder::on(&root)
            .x_label_area_size(45)
            .y_label_area_size(110)
            .margin(50)
            .margin_bottom(20)
            .build_cartesian_2d(x_spec.clone(), y_spec.clone())
            .unwrap();

        chart
            .configure_mesh()
            .axis_style(colors.border_secondary.to_plotters())
            .bold_line_style(colors.border.to_plotters())
            .x_label_formatter(&|voltage| fmt_value_with_unit(voltage, &fl!(I18N, "mv")))
            .y_label_formatter(&|clock| fmt_value_with_unit(clock, &fl!(I18N, "mhz")))
            .x_label_style(("sans-serif", 14, &colors.text.to_plotters()))
            .y_label_style(("sans-serif", 14, &colors.text.to_plotters()))
            .x_desc(fl!(I18N, "voltage"))
            .y_desc(fl!(I18N, "frequency"))
            .draw()
            .unwrap();

        chart
            .draw_series(LineSeries::new(
                points.iter().map(vf_point_coords),
                &colors.success.to_plotters(),
            ))
            .unwrap()
            .label(fl!(I18N, "vf-active-curve"))
            .legend(move |(x, y)| {
                Rectangle::new(
                    [(x - 15, y + 2), (x, y - 1)],
                    colors.success.to_plotters().filled(),
                )
            });

        if curve_has_offsets(points) {
            let base_line_style = colors.success.to_plotters().mix(0.3);
            chart
                .draw_series(LineSeries::new(
                    points.iter().map(vf_point_base_coords),
                    &base_line_style,
                ))
                .unwrap()
                .label(fl!(I18N, "vf-base-curve"))
                .legend(move |(x, y)| {
                    Rectangle::new([(x - 15, y + 2), (x, y - 1)], base_line_style.filled())
                });
        }

        if let Some((min_freq, max_freq)) = self.locked_clocks_range.get() {
            let mut curves = vec![(
                [(x_spec.start, max_freq), (x_spec.end, max_freq)],
                format!("{} ({})", fl!(I18N, "max-clock"), fl!(I18N, "mhz")),
                colors.error,
            )];

            if min_freq >= y_spec.start {
                curves.push((
                    [(x_spec.start, min_freq), (x_spec.end, min_freq)],
                    format!("{} ({})", fl!(I18N, "min-clock"), fl!(I18N, "mhz")),
                    colors.warning,
                ));
            }

            for (curve, label, color) in curves {
                chart
                    .draw_series(LineSeries::new(curve, &color.to_plotters()))
                    .unwrap()
                    .label(label)
                    .legend(move |(x, y)| {
                        Rectangle::new([(x - 15, y + 2), (x, y - 1)], color.to_plotters().filled())
                    });
            }
        }

        let mut main_label = None;

        let stats = self.stats.borrow();
        if let Some(current_voltage) = stats.voltage.gpu
            && let Some(current_clock) = stats.clockspeed.gpu_clockspeed
        {
            let mut label = format!(
                "Current: {} @ {}",
                fmt_value_with_unit(current_clock, &fl!(I18N, "mhz")),
                fmt_value_with_unit(current_voltage, &fl!(I18N, "mv"))
            );

            if stats
                .active_power_states
                .and_then(|states| states.core)
                .is_some_and(|state| state != PowerLevelId::Index(0))
            {
                label.push_str(" (Idle)");
            }

            main_label = Some(label);

            for line in [
                [
                    (current_voltage as u32, y_spec.start),
                    (current_voltage as u32, y_spec.end),
                ],
                [
                    (x_spec.start, current_clock as u32),
                    (x_spec.end, current_clock as u32),
                ],
            ] {
                chart
                    .draw_series(DashedLineSeries::new(
                        line,
                        8,
                        5,
                        ShapeStyle {
                            color: colors.text.to_plotters().mix(0.5),
                            filled: false,
                            stroke_width: 1,
                        },
                    ))
                    .unwrap();
            }
        }

        let active_style = colors.text.to_plotters();
        let hovered_style = colors.accent_bg.to_plotters();
        let selected_style = colors.accent_bg.to_plotters().mix(0.8);
        let selected_area_style = colors.text.to_plotters().mix(0.1);

        let hovered_point = self
            .dragging_point
            .get()
            .or_else(|| self.hovered_point.get());

        if !self.allow_editing.value() {
            self.selected_range_start.set(None);
            self.selected_range_end.set(None);
        }

        let selected_voltage_range = self.get_selected_voltage_range();
        let active_voltage = self.stats.borrow().voltage.gpu;

        if let Some((selected_start, selected_end)) = selected_voltage_range {
            let x_values = [selected_start, selected_end];
            chart
                .draw_series(AreaSeries::new(
                    x_values.map(|x| (x as u32, y_spec.end)),
                    0,
                    selected_area_style,
                ))
                .unwrap();
        }

        let main_series = chart
            .draw_series(PointSeries::of_element(
                points.iter().map(vf_point_coords).enumerate(),
                3,
                ShapeStyle::from(&colors.success.to_plotters()).filled(),
                &|(i, coord), mut size, mut style| {
                    if let Some((selected_start, selected_end)) = selected_voltage_range {
                        let voltage = coord.0 as usize;
                        if selected_start < voltage && voltage < selected_end {
                            style.color = selected_style.to_rgba();
                        }
                    }

                    let is_active = active_voltage == Some(coord.0 as u64);
                    if is_active {
                        style.color = active_style.to_rgba();
                        size = size * 3 / 2;
                    }

                    let mut negative_offset = false;
                    let mut text_width = 160;

                    let text = if hovered_point == Some(i) {
                        let point = points[i];

                        style.color = hovered_style.to_rgba();
                        size *= 2;

                        let mut text = fmt_value_with_unit(point.freq, &fl!(I18N, "mhz"));

                        let offset = point.freq as i32 - point.base_freq as i32;
                        if offset != 0 {
                            let symbol = if offset > 0 {
                                "+"
                            } else {
                                negative_offset = true;
                                ""
                            };
                            write!(text, " ({symbol}{offset}) {}", fl!(I18N, "mhz")).unwrap();
                            text_width += 50;
                        }

                        write!(
                            text,
                            " @ {}",
                            fmt_value_with_unit(point.voltage, &fl!(I18N, "mv"))
                        )
                        .unwrap();
                        text
                    } else {
                        String::new()
                    };

                    let text_style = TextStyle {
                        font: ("sans-serif", 15).into(),
                        color: colors.text.to_plotters().to_backend_color(),
                        pos: Pos::default(),
                    };

                    EmptyElement::at(coord)
                        + Circle::new((0, 0), size, style)
                        + Text::new(
                            text,
                            if negative_offset {
                                (0, 15)
                            } else {
                                (-text_width, -15)
                            },
                            text_style,
                        )
                },
            ))
            .unwrap();

        if let Some(label) = main_label {
            main_series
                .label(label)
                .legend(move |(x, y)| Circle::new((x - 7, y), 5, active_style.filled()));
        }

        chart
            .configure_series_labels()
            .position(SeriesLabelPosition::UpperLeft)
            .margin(20)
            .legend_area_size(5)
            .label_font(("sans-serif", 16, &colors.text.to_plotters()))
            .position(SeriesLabelPosition::UpperLeft)
            .background_style(colors.background.to_plotters().mix(0.6))
            .draw()
            .unwrap();

        let translate = chart.into_coord_trans();

        let voltage_hover_margin =
            ((max_point.voltage - min_point.voltage) as f32 * POINT_VOLTAGE_HOVER_MARGIN) as i32;
        let freq_hover_margin =
            ((y_spec.end - y_spec.start) as f32 * POINT_FREQ_HOVER_MARGIN) as i32;
        let freq_hover_margin = freq_hover_margin.max(1);

        let hovered_coords = self
            .cursor_position
            .get()
            .and_then(|(x, y)| translate((x as i32, y as i32)));
        self.hovered_coords.set(hovered_coords);

        let hovered_point = hovered_coords.and_then(|(voltage, freq)| {
            points
                .iter()
                .enumerate()
                .map(|(i, point)| {
                    let voltage_distance = (voltage as i32 - point.voltage as i32).abs();
                    let freq_distance = (freq as i32 - point.freq as i32).abs();
                    (i, voltage_distance, freq_distance)
                })
                .filter(|(_, voltage_distance, freq_distance)| {
                    *voltage_distance < voltage_hover_margin && *freq_distance < freq_hover_margin
                })
                .min_by(|lhs, rhs| lhs.1.cmp(&rhs.1).then_with(|| lhs.2.cmp(&rhs.2)))
                .map(|(i, _, _)| i)
        });
        self.hovered_point.set(hovered_point);

        if let Some(point_idx) = self.dragging_point.get()
            && let Some((selected_start, selected_end)) = self.get_selected_voltage_range()
        {
            let voltage = points[point_idx].voltage as usize;
            if voltage < selected_start || voltage > selected_end {
                self.selected_range_start.set(None);
                self.selected_range_end.set(None);
            }
        }

        if let Some((_voltage, freq)) = hovered_coords
            && let Some(point_idx) = self.dragging_point.get()
        {
            let new_freq = freq.clamp(freq_range.0, freq_range.1);
            let drag_delta = new_freq as i32 - points[point_idx].freq as i32;

            if self
                .drag_modifiers
                .get()
                .contains(gdk::ModifierType::SHIFT_MASK)
            {
                for point in points.iter_mut() {
                    let freq = (point.freq as i32 + drag_delta)
                        .clamp(freq_range.0 as i32, freq_range.1 as i32)
                        as u32;
                    set_point_freq(point, freq);
                }
            } else if let Some((selected_start, selected_end)) = self.get_selected_voltage_range() {
                for point in points.iter_mut() {
                    let voltage = point.voltage as usize;
                    if selected_start < voltage && voltage < selected_end {
                        let freq = (point.freq as i32 + drag_delta)
                            .clamp(freq_range.0 as i32, freq_range.1 as i32)
                            as u32;
                        set_point_freq(point, freq);
                    }
                }
            } else {
                set_point_freq(&mut points[point_idx], new_freq);
            }
        }

        root.present().unwrap();
    }

    fn visible_points_range(&self) -> (usize, usize) {
        let len = self.points.borrow().len();
        let start = (len as f64 * (self.visible_range_start.value() / 100.0)) as usize;
        let start = cmp::min(start, len);

        let end = (len as f64 * (self.visible_range_end.value() / 100.0)) as usize;
        let end = cmp::min(end, len);

        (cmp::min(start, end), cmp::max(end, start))
    }

    fn get_selected_voltage_range(&self) -> Option<(usize, usize)> {
        match (
            self.selected_range_start.get(),
            self.selected_range_end.get(),
        ) {
            (Some(selected_start), Some(selected_end)) => Some((
                cmp::min(selected_start, selected_end),
                cmp::max(selected_start, selected_end),
            )),
            (Some(selected_start), None) => {
                let selected_end = self
                    .hovered_coords
                    .get()
                    .map(|(x, _)| x as usize)
                    .unwrap_or(selected_start);
                Some((
                    cmp::min(selected_start, selected_end),
                    cmp::max(selected_start, selected_end),
                ))
            }
            _ => None,
        }
    }

    fn freq_limits_range(
        points: &[NvidiaVfPoint],
        offset_range: Option<(i32, i32)>,
    ) -> Option<(u32, u32)> {
        let (min_offset, max_offset) = offset_range?;
        let first_point = points.first()?;
        let last_point = points.last()?;

        let min_freq = offset_freq(first_point.base_freq, min_offset);
        let mut max_freq = offset_freq(last_point.base_freq, max_offset);

        if min_freq >= max_freq {
            max_freq = min_freq.saturating_add(1);
        }

        Some((min_freq, max_freq))
    }

    fn visible_freq_range(points: &[NvidiaVfPoint], freq_range: (u32, u32)) -> Option<(u32, u32)> {
        let min_freq = points
            .iter()
            .flat_map(|point| [point.freq, point.base_freq])
            .min()?;
        let max_freq = points
            .iter()
            .flat_map(|point| [point.freq, point.base_freq])
            .max()?;

        let y_start = min_freq
            .saturating_sub(VISIBLE_FREQ_RANGE_PADDING_MIN)
            .max(freq_range.0);
        let mut y_end = max_freq
            .saturating_add(VISIBLE_FREQ_RANGE_PADDING_MAX)
            .min(freq_range.1);
        if y_start >= y_end {
            y_end = y_start.saturating_add(1).min(freq_range.1);
        }

        Some((y_start, y_end))
    }

    pub fn is_empty(&self) -> bool {
        self.points.borrow().is_empty()
    }

    pub fn get_configured_curve(&self) -> IndexMap<u8, config::NvidiaCurvePoint> {
        let points = self.points.borrow();

        if !self.allow_editing.value() {
            return IndexMap::new();
        }

        points
            .iter()
            .map(|point| {
                let vf_point = config::NvidiaCurvePoint {
                    clockspeed_offset: point.freq_offset,
                    voltage: Some(point.voltage),
                };
                (point.index, vf_point)
            })
            .collect()
    }
}

fn vf_point_coords(point: &NvidiaVfPoint) -> (u32, u32) {
    (point.voltage, point.freq)
}

fn vf_point_base_coords(point: &NvidiaVfPoint) -> (u32, u32) {
    (point.base_voltage, point.base_freq)
}

fn set_point_freq(point: &mut NvidiaVfPoint, freq: u32) {
    point.freq = freq;
    point.freq_offset = freq as i32 - point.base_freq as i32;
}

fn offset_freq(base_freq: u32, offset: i32) -> u32 {
    if offset.is_negative() {
        base_freq.saturating_sub(offset.unsigned_abs())
    } else {
        base_freq.saturating_add(offset as u32)
    }
}

fn curve_has_offsets(points: &[NvidiaVfPoint]) -> bool {
    points.iter().any(|point| point.freq_offset != 0)
}
