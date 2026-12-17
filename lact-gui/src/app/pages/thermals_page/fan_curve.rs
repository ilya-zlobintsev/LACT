use crate::{
    APP_BROKER, I18N,
    app::{graphs_window::plot::PlotColorScheme, msg::AppMsg},
};
use adw::prelude::*;
use gtk::gdk;
use i18n_embed_fl::fl;
use lact_schema::{FanCurveMap, FanStats, default_fan_curve};
use plotters::{
    chart::ChartBuilder,
    prelude::{Circle, EmptyElement, IntoDrawingArea, Text},
    series::{LineSeries, PointSeries},
    style::{
        Color, ShapeStyle, TextStyle,
        full_palette::{INDIGO, LIGHTBLUE},
        text_anchor::Pos,
    },
};
use plotters_cairo::CairoBackend;
use relm4::{
    ComponentParts, ComponentSender, RelmObjectExt, RelmWidgetExt, binding::BoolBinding, css,
};
use std::{
    cell::{Cell, RefCell},
    ops::RangeInclusive,
    rc::Rc,
};

pub const DEFAULT_TEMP_RANGE: RangeInclusive<f32> = 20.0..=115.0;
pub const DEFAULT_SPEED_RANGE: RangeInclusive<f32> = 0.0..=1.0;

const TEMPERATURE_DRAG_MARGIN: f32 = 4.0;
const PERCENTAGE_DRAG_MARGIN: f32 = 0.04;

pub fn fan_speed_range(fan: &FanStats) -> RangeInclusive<f32> {
    fan.pwm_min
        .zip(fan.pwm_max)
        .map(|(min, max)| (min as f32 / f32::from(u8::MAX))..=(max as f32 / f32::from(u8::MAX)))
        .unwrap_or(DEFAULT_SPEED_RANGE)
}

pub struct FanCurveEditor {
    /// PMFW fan control on AMD RDNA3+ with fixed length
    hw_based_fan_curve: bool,
    chart: Rc<ChartState>,
    global_settings_changed: BoolBinding,
}

struct ChartState {
    data: RefCell<Vec<(i32, f32)>>,
    speed_range: RefCell<RangeInclusive<f32>>,
    temperature_range: RefCell<RangeInclusive<f32>>,

    is_dragging: Cell<bool>,
    drag_point: Cell<Option<usize>>,
    drag_coord: Cell<Option<(f64, f64)>>,

    hover_point: Cell<Option<usize>>,
    hover_coord: Cell<Option<(f64, f64)>>,
}

#[derive(Debug)]
pub struct FanCurveSetup {
    pub curve: FanCurveMap,
    pub hw_based: bool,
    pub speed_range: RangeInclusive<f32>,
    pub temperature_range: RangeInclusive<f32>,
}

#[derive(Debug)]
pub enum FanCurveEditorMsg {
    Show,
    Hide,
    Setup(FanCurveSetup),
    DragStart,
    DragUpdate(f64, f64),
    DragEnd,
    AddPoint,
    RemovePoint,
    DeletePoint,
    DefaultCurve,
}

#[relm4::component(pub)]
impl relm4::Component for FanCurveEditor {
    type Init = BoolBinding;
    type Input = FanCurveEditorMsg;
    type Output = ();
    type CommandOutput = ();

    view! {
        #[root]
        adw::Window {
            set_application: Some(&relm4::main_application()),
            set_hide_on_close: true,
            set_default_size: (900, 600),
            set_title: Some(&fl!(I18N, "fan-curve-editor")),

            adw::ToolbarView {
                add_top_bar = &adw::HeaderBar {},
                set_content: Some(&content),
            },
        },

        #[name = "content"]
        gtk::Box {
            set_orientation: gtk::Orientation::Vertical,
            set_margin_all: 15,
            set_spacing: 10,

            #[name = "drawing_area"]
            gtk::DrawingArea {
                set_expand: true,
                set_draw_func[chart = model.chart.clone()] => move |_, ctx, width, height| {
                    chart.draw_chart(ctx, width, height, PlotColorScheme::current());
                },

                add_controller = gtk::GestureClick {
                    connect_pressed[sender] => move |_, _, x, y| {
                        sender.input(FanCurveEditorMsg::DragStart);
                        sender.input(FanCurveEditorMsg::DragUpdate(x, y));
                    },
                    connect_released[sender] => move |_, _, _x, _y| {
                        sender.input(FanCurveEditorMsg::DragEnd);
                    },
                },

                add_controller = gtk::GestureClick {
                    set_button: gdk::BUTTON_SECONDARY,
                    connect_pressed[sender] => move |_, _, _, _| {
                        sender.input(FanCurveEditorMsg::DeletePoint);
                    }
                },

                add_controller = gtk::EventControllerMotion {
                    connect_motion[sender] => move |_, x, y| {
                        sender.input(FanCurveEditorMsg::DragUpdate(x, y));
                    },
                },

                #[watch]
                set_cursor: if model.chart.is_dragging.get() {
                    gdk::Cursor::from_name("move", None)
                } else {
                    None
                }.as_ref(),
            },

            gtk::Box {
                set_orientation: gtk::Orientation::Horizontal,
                set_spacing: 10,

                gtk::Button {
                    set_icon_name: "list-add-symbolic",
                    connect_clicked => FanCurveEditorMsg::AddPoint,
                    #[watch]
                    set_visible: !model.hw_based_fan_curve,
                },

                gtk::Button {
                    set_icon_name: "list-remove-symbolic",
                    connect_clicked => FanCurveEditorMsg::RemovePoint,
                    #[watch]
                    set_visible: !model.hw_based_fan_curve,
                    #[watch]
                    set_sensitive: model.chart.data.borrow().len() > 1,
                },

                gtk::Box {
                    set_orientation: gtk::Orientation::Horizontal,
                    set_spacing: 10,
                    set_halign: gtk::Align::End,
                    set_hexpand: true,

                    gtk::Button {
                        set_label: &fl!(I18N, "default-button"),
                        add_css_class: css::DESTRUCTIVE_ACTION,
                        set_valign: gtk::Align::Center,
                        #[watch]
                        set_sensitive: *model.chart.data.borrow() != model.default_curve_points(),
                        connect_clicked => FanCurveEditorMsg::DefaultCurve,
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
    }

    fn post_view() {
        if self.chart.is_dragging.get() {
            drawing_area.queue_draw();
        }
    }

    fn init(
        global_settings_changed: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let model = Self {
            hw_based_fan_curve: false,
            chart: Rc::new(ChartState {
                data: RefCell::default(),
                speed_range: RefCell::new(DEFAULT_SPEED_RANGE),
                temperature_range: RefCell::new(DEFAULT_TEMP_RANGE),
                is_dragging: Cell::new(false),
                drag_coord: Cell::default(),
                drag_point: Cell::default(),
                hover_coord: Cell::default(),
                hover_point: Cell::default(),
            }),
            global_settings_changed,
        };
        let widgets = view_output!();

        ComponentParts { model, widgets }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: Self::Input,
        sender: ComponentSender<Self>,
        root: &Self::Root,
    ) {
        match msg {
            FanCurveEditorMsg::Show => {
                root.present();
            }
            FanCurveEditorMsg::Hide => {
                root.set_visible(false);
            }
            FanCurveEditorMsg::Setup(msg) => {
                *self.chart.data.borrow_mut() =
                    normalize_fan_curve(msg.curve, &msg.temperature_range, &msg.speed_range)
                        .collect();
                *self.chart.speed_range.borrow_mut() = msg.speed_range;
                *self.chart.temperature_range.borrow_mut() = msg.temperature_range;
                self.hw_based_fan_curve = msg.hw_based;

                widgets.drawing_area.queue_draw();
            }
            FanCurveEditorMsg::DragStart => {
                self.chart.is_dragging.set(true);
            }
            FanCurveEditorMsg::DragUpdate(x, y) => {
                self.chart.hover_coord.set(Some((x, y)));

                if self.chart.is_dragging.get() {
                    self.chart.drag_coord.set(Some((x, y)));
                }

                widgets.drawing_area.queue_draw();
            }
            FanCurveEditorMsg::DragEnd => {
                self.chart.drag_coord.take();
                self.chart.drag_point.take();
                self.chart.is_dragging.set(false);
            }
            FanCurveEditorMsg::AddPoint => {
                let temp_range = self.chart.temperature_range.borrow();
                let speed_range = self.chart.speed_range.borrow();

                self.edit_curve(
                    |curve| {
                        curve.push((*temp_range.end() as i32, *speed_range.end()));
                    },
                    widgets,
                );
            }
            FanCurveEditorMsg::RemovePoint => {
                if self.chart.data.borrow().len() <= 1 {
                    return;
                }
                self.edit_curve(
                    |curve| {
                        curve.pop();
                    },
                    widgets,
                );
            }
            FanCurveEditorMsg::DeletePoint => {
                if !self.hw_based_fan_curve
                    && !self.chart.is_dragging.get()
                    && let Some(index) = self.chart.hover_point.get()
                {
                    self.edit_curve(
                        |curve| {
                            if index < curve.len() {
                                curve.remove(index);
                            }
                        },
                        widgets,
                    );
                }
            }
            FanCurveEditorMsg::DefaultCurve => {
                let default_points = self.default_curve_points();
                if *self.chart.data.borrow() == default_points {
                    return;
                }
                self.edit_curve(
                    |curve| {
                        *curve = default_points;
                    },
                    widgets,
                );
            }
        }
        self.update_view(widgets, sender);
    }
}

impl FanCurveEditor {
    pub fn get_curve(&self) -> FanCurveMap {
        self.chart.data.borrow().iter().copied().collect()
    }

    fn default_curve_points(&self) -> Vec<(i32, f32)> {
        normalize_fan_curve(
            default_fan_curve(),
            &self.chart.temperature_range.borrow(),
            &self.chart.speed_range.borrow(),
        )
        .collect()
    }

    fn edit_curve(&self, f: impl FnOnce(&mut Vec<(i32, f32)>), widgets: &FanCurveEditorWidgets) {
        f(&mut self.chart.data.borrow_mut());

        widgets.drawing_area.queue_draw();
        APP_BROKER.send(AppMsg::SettingsChanged);
    }
}

impl ChartState {
    fn draw_chart(&self, ctx: &cairo::Context, width: i32, height: i32, colors: PlotColorScheme) {
        let cairo_backend = CairoBackend::new(ctx, (width as u32, height as u32)).unwrap();

        let translate_coords = [self.drag_coord.take(), self.hover_coord.take()];

        let translated_coords = draw_chart(
            cairo_backend,
            &self.data.borrow(),
            translate_coords,
            self.hover_point.get(),
            colors,
            &self.temperature_range.borrow(),
            &self.speed_range.borrow(),
        );

        if let Some(mut moved_value) = translated_coords[0] {
            let drag_point_idx = match self.drag_point.get() {
                Some(idx) => Some(idx),
                None => {
                    let point = self.data.borrow().iter().position(|(data_x, data_y)| {
                        (*data_x as f32 - moved_value.0).abs() <= TEMPERATURE_DRAG_MARGIN
                            && (*data_y - moved_value.1).abs() <= PERCENTAGE_DRAG_MARGIN
                    });
                    self.drag_point.set(point);
                    point
                }
            };
            if let Some(idx) = drag_point_idx {
                normalize_to_range(&mut moved_value.0, &self.temperature_range.borrow());
                normalize_to_range(&mut moved_value.1, &self.speed_range.borrow());
                self.data.borrow_mut()[idx] = (moved_value.0 as i32, moved_value.1);

                APP_BROKER.send(AppMsg::SettingsChanged);
            }
        }

        let hovered_point = translated_coords[1].and_then(|(x, y)| {
            self.data.borrow().iter().position(|(data_x, data_y)| {
                (*data_x as f32 - x).abs() <= TEMPERATURE_DRAG_MARGIN
                    && (*data_y - y).abs() <= PERCENTAGE_DRAG_MARGIN
            })
        });
        self.hover_point.set(hovered_point);
    }
}

fn normalize_fan_curve<'a>(
    curve: impl IntoIterator<Item = (i32, f32)> + 'a,
    temperature_range: &'a RangeInclusive<f32>,
    speed_range: &'a RangeInclusive<f32>,
) -> impl Iterator<Item = (i32, f32)> + 'a {
    curve.into_iter().map(|(temp, mut speed)| {
        let mut temp = temp as f32;
        normalize_to_range(&mut temp, temperature_range);
        normalize_to_range(&mut speed, speed_range);
        (temp as i32, speed)
    })
}

fn normalize_to_range(value: &mut f32, range: &RangeInclusive<f32>) {
    *value = f32::max(*value, *range.start());
    *value = f32::min(*value, *range.end());
    *value = (*value * 100.0).round() / 100.0;
}

fn draw_chart<const I: usize>(
    backend: CairoBackend,
    data: &[(i32, f32)],
    translate_coords: [Option<(f64, f64)>; I],
    hovered_point: Option<usize>,
    colors: PlotColorScheme,
    temp_range: &RangeInclusive<f32>,
    speed_range: &RangeInclusive<f32>,
) -> [Option<(f32, f32)>; I] {
    let root = backend.into_drawing_area();
    root.fill(&colors.background).unwrap();

    let mut chart = ChartBuilder::on(&root)
        .x_label_area_size(45)
        .y_label_area_size(60)
        .margin(10)
        .build_cartesian_2d(
            *temp_range.start()..*temp_range.end(),
            *speed_range.start()..*speed_range.end(),
        )
        .unwrap();

    chart
        .configure_mesh()
        .axis_style(colors.border_secondary)
        .bold_line_style(colors.border)
        .max_light_lines(0)
        .x_label_formatter(&|temp| format!("{temp:.}°C"))
        .y_label_formatter(&|speed| format!("{:.0}%", speed * 100.0))
        .x_label_style(("sans-serif", 14, &colors.text))
        .y_label_style(("sans-serif", 14, &colors.text))
        .x_desc("Temperature")
        .y_desc("Speed")
        .draw()
        .unwrap();

    chart
        .draw_series(LineSeries::new(
            data.first()
                .map(|(_, y)| (*temp_range.start(), { *y }))
                .into_iter()
                .chain(data.iter().map(|(x, y)| (*x as f32, *y)))
                .chain(data.last().map(|(_, y)| (*temp_range.end(), *y))),
            &LIGHTBLUE,
        ))
        .unwrap();

    chart
        .draw_series(PointSeries::of_element(
            data.iter().map(|(x, y)| (*x as f32, *y)).enumerate(),
            8,
            ShapeStyle::from(&LIGHTBLUE).filled(),
            &|(i, coord), size, mut style| {
                if hovered_point == Some(i) {
                    style.color = INDIGO.to_rgba();
                }

                EmptyElement::at(coord)
                    + Circle::new((0, 0), size, style)
                    + Text::new(
                        format!("{:.0}% at {}°C", coord.1 * 100.0, coord.0),
                        (
                            if coord.0 - temp_range.start() < 5.0 {
                                0
                            } else if temp_range.end() - coord.0 < 8.0 {
                                -85
                            } else {
                                -35
                            },
                            if coord.1 - speed_range.start() < 0.06 {
                                -25
                            } else {
                                15
                            },
                        ),
                        TextStyle {
                            font: ("sans-serif", 15).into(),
                            color: colors.text.to_backend_color(),
                            pos: Pos::default(),
                        },
                    )
            },
        ))
        .unwrap();

    let mapped_coords = translate_coords.map(|coords| {
        coords.map(|(x, y)| {
            let coord_spec = chart.as_coord_spec();
            let x_range = coord_spec.get_x_axis_pixel_range();
            let y_range = coord_spec.get_y_axis_pixel_range();

            (
                (x as i32).clamp(x_range.start, x_range.end),
                (y as i32).clamp(y_range.start, y_range.end),
            )
        })
    });

    let coord_trans = chart.into_coord_trans();

    let mapped_coords = mapped_coords.map(|coord| coord.and_then(|(x, y)| coord_trans((x, y))));

    root.present().unwrap();

    mapped_coords
}
