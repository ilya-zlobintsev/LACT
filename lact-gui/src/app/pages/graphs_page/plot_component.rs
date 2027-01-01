mod legend_entry;

use super::{
    GraphsPageMsg,
    plot::Plot,
    stat::{StatType, StatsData},
};
use crate::app::{
    pages::graphs_page::plot::PlotColorScheme,
    utils::{dnd::DynamicIndexValue, formatting::fmt_stat},
};
use crate::{
    I18N,
    app::pages::graphs_page::plot::{LegendLabel, series_dashes, y_limits},
};
use gtk::{
    gdk,
    glib::{types::StaticType, value::ToValue as _},
    prelude::{
        AdjustmentExt, BoxExt, ButtonExt, CheckButtonExt, ObjectExt, OrientableExt, PopoverExt,
        WidgetExt,
    },
};
use i18n_embed_fl::fl;
use itertools::Itertools as _;
use legend_entry::{LegendEntry, LegendEntryMsg};
use relm4::{
    RelmObjectExt, RelmWidgetExt,
    binding::{BoolBinding, F64Binding},
    css,
    factory::positions::GridPosition,
    prelude::{DynamicIndex, FactoryVecDeque},
};
use std::{
    sync::{Arc, RwLock},
    time::Duration,
};

pub struct PlotComponent {
    stats: FactoryVecDeque<StatTypeRow>,
    plots_per_row: F64Binding,
    data: Arc<RwLock<StatsData>>,
    edit_mode: BoolBinding,
    time_period: gtk::Adjustment,
    legend: FactoryVecDeque<LegendEntry>,
}

pub struct PlotComponentConfig {
    pub selected_stats: Vec<StatType>,
    pub data: Arc<RwLock<StatsData>>,
    pub edit_mode: BoolBinding,
    pub plots_per_row: F64Binding,
    pub time_period: gtk::Adjustment,
}

#[derive(Debug, Clone)]
pub enum PlotComponentMsg {
    Redraw,
    UpdatedSelection,
}

#[relm4::factory(pub)]
impl relm4::factory::FactoryComponent for PlotComponent {
    type ParentWidget = gtk::Grid;
    type Input = PlotComponentMsg;
    type Output = GraphsPageMsg;
    type Init = PlotComponentConfig;
    type Index = DynamicIndex;
    type CommandOutput = ();

    view! {
        gtk::Box {
            set_orientation: gtk::Orientation::Vertical,
            set_spacing: 5,

            gtk::Label {
                #[watch]
                set_label: &self.top_values(),
                set_halign: gtk::Align::End,
                add_css_class: "caption",
            },

            gtk::Overlay {
                #[name = "plot"]
                Plot {
                    set_data: self.data.clone(),
                    add_css_class: css::ACCENT,
                    add_css_class: "plot",
                    set_overflow: gtk::Overflow::Hidden,

                    #[watch]
                    set_cursor: self.get_cursor().as_ref(),
                    #[watch]
                    set_time_period_seconds: self.time_period.value() as i64,

                    set_stats: self.selected_stats(),

                    #[watch]
                    set_sensitive: !self.edit_mode.value(),
                },

                add_overlay = &gtk::Box {
                    set_orientation: gtk::Orientation::Horizontal,
                    set_spacing: 5,
                    set_halign: gtk::Align::End,
                    set_valign: gtk::Align::Start,
                    set_margin_all: 10,
                    set_opacity: 0.9,

                    gtk::MenuButton {
                        #[watch]
                        set_visible: self.edit_mode.value(),
                        set_icon_name: "view-list-symbolic",
                        set_tooltip: &fl!(I18N, "edit-graph-sensors"),

                        #[wrap(Some)]
                        set_popover = &gtk::Popover {
                            #[wrap(Some)]
                            set_child = &gtk::ScrolledWindow {
                                set_policy: (gtk::PolicyType::Never, gtk::PolicyType::Automatic),
                                set_propagate_natural_height: true,
                                set_max_content_height: 200,

                                self.stats.widget() {
                                    set_orientation: gtk::Orientation::Vertical,
                                    set_margin_all: 10,
                                }
                            },
                        },
                    },

                    gtk::Button {
                        #[watch]
                        set_visible: self.edit_mode.value(),
                        set_icon_name: "edit-delete-symbolic",
                        add_css_class: css::DESTRUCTIVE_ACTION,
                        set_tooltip: &fl!(I18N, "delete-graph"),

                        connect_clicked[sender, index] => move |_| {
                            sender.output(GraphsPageMsg::RemovePlot(index.clone())).unwrap();
                        }
                    },
                },
            },

            gtk::ScrolledWindow {
                set_hscrollbar_policy: gtk::PolicyType::Never,
                set_vscrollbar_policy: gtk::PolicyType::Never,
                set_propagate_natural_width: false,
                set_propagate_natural_height: true,
                set_has_frame: false,

                self.legend.widget() {
                    set_selection_mode: gtk::SelectionMode::None,
                    set_homogeneous: false,
                    set_column_spacing: 16,
                    set_row_spacing: 4,
                    set_max_children_per_line: 6,
                    set_halign: gtk::Align::Start,
                },
            },

            #[wrap(Clone::clone)]
            add_controller = &gtk::DragSource {
                #[watch]
                set_actions: if self.edit_mode.value() { gdk::DragAction::MOVE } else { gdk::DragAction::empty() },

                connect_prepare[plot, index, edit_mode = self.edit_mode.clone()] => move |drag_source, _, _| {
                    if edit_mode.value() {
                        let paintable = gtk::WidgetPaintable::new(Some(&plot));
                        drag_source.set_icon(Some(&paintable), 0, 0);

                        Some(gdk::ContentProvider::for_value(&DynamicIndexValue(index.clone()).to_value()))
                    } else {
                        None
                    }
                }
            },

            add_controller = gtk::DropTarget {
                set_actions: gdk::DragAction::MOVE,
                set_types: &[DynamicIndexValue::static_type()],

                connect_enter[root = root.downgrade()] => move |_, _, _| {
                    if let Some(root) = root.upgrade() {
                        root.set_opacity(0.5);
                    }
                    gdk::DragAction::MOVE
                },

                connect_leave[root = root.downgrade()] => move |_| {
                    if let Some(root) = root.upgrade() {
                        root.set_opacity(1.0);
                    }
                },

                connect_drop[root = root.downgrade(), index, sender] => move |_, value, _, _| {
                    if let Some(root) = root.upgrade() {
                        root.set_opacity(1.0);
                    }

                    if let Ok(DynamicIndexValue(source_index)) = value.get::<DynamicIndexValue>() {
                        sender.output(GraphsPageMsg::SwapPlots(index.clone(), source_index)).unwrap();
                    }

                    true
                },
            },
        },
    }

    fn init_model(
        init: Self::Init,
        _index: &Self::Index,
        sender: relm4::FactorySender<Self>,
    ) -> Self {
        let mut stats = FactoryVecDeque::builder()
            .launch_default()
            .forward(sender.input_sender(), |msg| msg);

        {
            let mut stats_guard = stats.guard();
            let data_guard = init.data.read().unwrap();

            for stat in data_guard.list_stats() {
                let enabled = init.selected_stats.contains(stat);
                stats_guard.push_back((stat.clone(), enabled));
            }
        }

        Self {
            stats,
            plots_per_row: init.plots_per_row,
            data: init.data,
            edit_mode: init.edit_mode,
            time_period: init.time_period,
            legend: FactoryVecDeque::builder().launch_default().detach(),
        }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: Self::Input,
        sender: relm4::FactorySender<Self>,
    ) {
        match msg {
            PlotComponentMsg::Redraw => {
                widgets.plot.queue_draw();
                self.update_legend(widgets);
            }
            PlotComponentMsg::UpdatedSelection => {
                widgets.plot.set_stats(self.selected_stats());
                sender.input(PlotComponentMsg::Redraw);
                sender.output(GraphsPageMsg::SaveConfig).unwrap();
            }
        }
        self.update_view(widgets, sender);
    }
}

impl relm4::factory::Position<GridPosition, DynamicIndex> for PlotComponent {
    fn position(&self, index: &DynamicIndex) -> GridPosition {
        let i = index.current_index() as i32;
        let plots_per_row = self.plots_per_row.value() as i32;
        GridPosition {
            column: i % plots_per_row,
            row: i / plots_per_row,
            width: 1,
            height: 1,
        }
    }
}

impl PlotComponent {
    fn update_legend(&mut self, widgets: &PlotComponentWidgets) {
        let data = self.data.read().unwrap();
        let colors = PlotColorScheme::current(&widgets.plot);

        let selected_stats = self.selected_stats();
        let series = data.get_series(&selected_stats);

        let mut labels = series
            .into_iter()
            .enumerate()
            .filter_map(|(i, (stat, data))| {
                let value = data.last()?.1;

                Some(LegendLabel {
                    text: fmt_stat(value, stat).into(),
                    color: colors.accent,
                    dashes: series_dashes(i),
                })
            })
            .collect::<Vec<LegendLabel>>();

        if let Some(section) = data.throttling_sections().last() {
            let text: Arc<str> = if section.end.is_some() {
                "Throttling: None".into()
            } else {
                format!("Throttling: {}", section.reasons.iter().join(",")).into()
            };

            labels.push(LegendLabel {
                text,
                color: colors.throttling,
                dashes: None,
            })
        }

        let mut legend = self.legend.guard();

        while legend.len() > labels.len() {
            legend.pop_back();
        }

        for (i, label) in labels.into_iter().enumerate() {
            if i >= legend.len() {
                legend.push_back(label);
            } else if *legend[i].label.borrow() != label {
                legend.send(i, LegendEntryMsg::SetLabel(label));
            }
        }
    }

    fn top_values(&self) -> String {
        let data = self.data.read().unwrap();

        y_limits(
            &data.get_series(&self.selected_stats()).collect_vec(),
            Duration::from_secs(self.time_period.value() as u64),
        )
        .into_iter()
        .map(|(unit, limit)| format!("{limit}{unit}"))
        .join(" / ")
    }

    fn get_cursor(&self) -> Option<gdk::Cursor> {
        if self.edit_mode.value() {
            gdk::Cursor::from_name("move", None)
        } else {
            None
        }
    }

    pub fn selected_stats(&self) -> Vec<StatType> {
        self.stats
            .iter()
            .filter(|row| row.enabled.value())
            .map(|row| row.stat.clone())
            .collect()
    }

    pub fn into_config(self) -> PlotComponentConfig {
        PlotComponentConfig {
            selected_stats: self.selected_stats(),
            data: self.data,
            edit_mode: self.edit_mode,
            plots_per_row: self.plots_per_row,
            time_period: self.time_period,
        }
    }
}

struct StatTypeRow {
    stat: StatType,
    enabled: BoolBinding,
}

#[relm4::factory]
impl relm4::factory::FactoryComponent for StatTypeRow {
    type ParentWidget = gtk::Box;
    type Init = (StatType, bool);
    type Input = ();
    type Output = PlotComponentMsg;
    type CommandOutput = ();

    view! {
        gtk::CheckButton {
            add_binding: (&self.enabled, "active"),
            set_label: Some(&self.stat.display()),
        }
    }

    fn init_model(
        (stat, enabled): Self::Init,
        _index: &Self::Index,
        sender: relm4::FactorySender<Self>,
    ) -> Self {
        let enabled = BoolBinding::new(enabled);

        enabled.connect_value_notify(move |_| {
            sender.output(PlotComponentMsg::UpdatedSelection).unwrap();
        });

        Self { stat, enabled }
    }
}
