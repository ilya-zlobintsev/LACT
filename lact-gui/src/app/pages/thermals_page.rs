mod fan_curve;
mod thermals_frame;

use crate::app::{
    components::gpu_stats_section::{
        GpuStat, GpuStatsSection, GpuStatsSectionConfig, GpuStatsSectionMsg,
    },
    pages::PageUpdate,
    utils::ext::{RelmDefaultLauchable, RelmLaunchable as _},
};
use adw::prelude::*;
use fan_curve::{
    DEFAULT_SPEED_RANGE, DEFAULT_TEMP_RANGE, FanCurveEditor, FanCurveEditorMsg, FanCurveSetup,
};
use lact_schema::{DeviceFlag, FanControlMode, config::GpuConfig, default_fan_curve};
use relm4::{
    ComponentController, ComponentParts, ComponentSender, RelmWidgetExt, binding::BoolBinding,
};
use std::collections::HashSet;
use thermals_frame::{ThermalsFrame, ThermalsFrameMsg, ThermalsFrameSerialized};

pub struct ThermalsPage {
    stats_section: relm4::Controller<GpuStatsSection>,
    thermals_frame: relm4::Controller<ThermalsFrame>,
    fan_curve_editor: relm4::Controller<FanCurveEditor>,
    has_pmfw: bool,
}

#[derive(Debug)]
pub enum ThermalsPageMsg {
    Update { update: PageUpdate, initial: bool },
    ShowFanCurveEditor,
    FanModeChanged(Option<FanControlMode>),
}

#[relm4::component(pub)]
impl relm4::Component for ThermalsPage {
    type Init = BoolBinding;
    type Input = ThermalsPageMsg;
    type Output = ();
    type CommandOutput = ();

    view! {
        gtk::Box {
            set_orientation: gtk::Orientation::Vertical,
            set_spacing: 15,
            set_margin_all: 15,
            set_margin_top: 20, // align with gpu picker

            model.stats_section.widget(),
            model.thermals_frame.widget(),
        },
    }

    fn init(
        settings_changed: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let model = Self {
            stats_section: GpuStatsSection::detach(GpuStatsSectionConfig {
                stats: HashSet::from([
                    GpuStat::Throttling,
                    GpuStat::Temperature,
                    GpuStat::PowerUsage,
                    GpuStat::FanSpeed,
                ]),
            }),
            thermals_frame: ThermalsFrame::launch_default()
                .forward(sender.input_sender(), |msg| msg),
            fan_curve_editor: FanCurveEditor::detach(settings_changed),
            has_pmfw: false,
        };
        let widgets = view_output!();

        ComponentParts { model, widgets }
    }

    fn update_with_view(
        &mut self,
        widgets: &mut Self::Widgets,
        msg: Self::Input,
        sender: ComponentSender<Self>,
        _root: &Self::Root,
    ) {
        match msg {
            ThermalsPageMsg::Update { update, initial } => match update {
                PageUpdate::Info(info) => {
                    self.has_pmfw = info.flags.contains(&DeviceFlag::HasPmfw);
                    self.stats_section
                        .emit(GpuStatsSectionMsg::Info(info.clone()));
                    self.thermals_frame.emit(ThermalsFrameMsg::Info(info));
                }
                PageUpdate::Stats(stats) => {
                    self.stats_section
                        .emit(GpuStatsSectionMsg::Stats(stats.clone()));
                    self.thermals_frame.emit(ThermalsFrameMsg::Stats {
                        stats: stats.clone(),
                        initial,
                    });

                    if initial {
                        self.fan_curve_editor
                            .emit(FanCurveEditorMsg::Setup(FanCurveSetup {
                                curve: stats.fan.curve.clone().unwrap_or_else(default_fan_curve),
                                hw_based: self.has_pmfw,
                                speed_range: stats
                                    .fan
                                    .pwm_min
                                    .zip(stats.fan.pwm_max)
                                    .map(|(min, max)| {
                                        (min as f32 / f32::from(u8::MAX))
                                            ..=(max as f32 / f32::from(u8::MAX))
                                    })
                                    .unwrap_or(DEFAULT_SPEED_RANGE),
                                temperature_range: stats
                                    .fan
                                    .temperature_range
                                    .map(|(start, end)| start as f32..=end as f32)
                                    .unwrap_or(DEFAULT_TEMP_RANGE),
                                curve_active: stats.fan.control_enabled
                                    && stats.fan.control_mode == Some(FanControlMode::Curve),
                            }));
                    } else if stats.fan.pwm_current.is_none() && stats.fan.speed_current.is_none() {
                        self.fan_curve_editor.emit(FanCurveEditorMsg::Hide);
                    }
                }
            },
            ThermalsPageMsg::ShowFanCurveEditor => {
                self.fan_curve_editor.emit(FanCurveEditorMsg::Show);
            }
            ThermalsPageMsg::FanModeChanged(mode) => {
                if mode != Some(FanControlMode::Curve) {
                    self.fan_curve_editor.emit(FanCurveEditorMsg::Hide);
                }
            }
        }

        self.update_view(widgets, sender);
    }
}

impl ThermalsPage {
    pub fn serialize(&self, stored_config: &GpuConfig) -> ThermalsFrameSerialized {
        self.thermals_frame
            .model()
            .serialize(self.fan_curve_editor.model().get_curve(), stored_config)
    }
}
