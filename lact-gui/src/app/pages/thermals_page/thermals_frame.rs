use super::{
    ThermalsPageMsg,
    fan_curve::{DEFAULT_SPEED_RANGE, DEFAULT_TEMP_RANGE},
};
use crate::{
    APP_BROKER, I18N,
    app::{
        components::{
            adjustment_card::AdjustmentCard,
            page_section::PageSection,
            setting_row::{
                AdjustmentInit, BooleanInit, SelectInit, SettingRow, SettingRowInit, SettingRowMsg,
                SettingRowValue,
            },
        },
        msg::AppMsg,
        utils::formatting::human_temperature_key,
    },
};
use adw::prelude::*;
use amdgpu_sysfs::gpu_handle::fan_control::FanInfo;
use i18n_embed_fl::fl;
use lact_schema::{
    DeviceFlag, DeviceInfo, DeviceStats, FanControlMode, FanCurveMap, NvidiaThermalOptions,
    PmfwOptions, TemperatureKey,
    config::{FanControlSettings, FanCurve, GpuConfig, default_fan_static_speed},
};
use relm4::{ComponentParts, ComponentSender, WidgetTemplate, css, factory::FactoryHashMap};
use std::{collections::HashSet, sync::Arc};

const FAN_MODES: [Option<FanControlMode>; 3] = [
    None,
    Some(FanControlMode::Curve),
    Some(FanControlMode::Static),
];

const DEFAULT_CHANGE_THRESHOLD: u64 = 2;
const DEFAULT_AUTO_THRESHOLD: u64 = 0;
const DEFAULT_SPINDOWN_DELAY_MS: u64 = 5000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThermalSetting {
    NvidiaTargetTemperature,
    Mode,
    TargetTemperature,
    AcousticLimit,
    AcousticTarget,
    MinimumPwm,
    TemperatureSensor,
    SpindownDelay,
    ChangeThreshold,
    AutoThreshold,
    StaticSpeed,
    ZeroRpm,
    ZeroRpmTemperature,
}

const PMFW_SETTINGS: [ThermalSetting; 6] = [
    ThermalSetting::TargetTemperature,
    ThermalSetting::AcousticLimit,
    ThermalSetting::AcousticTarget,
    ThermalSetting::MinimumPwm,
    ThermalSetting::ZeroRpm,
    ThermalSetting::ZeroRpmTemperature,
];

pub struct ThermalsFrameSerialized {
    pub fan_control_enabled: bool,
    pub fan_control_settings: Option<FanControlSettings>,
    pub pmfw_options: PmfwOptions,
    pub nvidia_thermal_options: NvidiaThermalOptions,
}

struct SizeGroups {
    label: gtk::SizeGroup,
    input: gtk::SizeGroup,
    lower_label: gtk::SizeGroup,
    upper_label: gtk::SizeGroup,
}

impl Default for SizeGroups {
    fn default() -> Self {
        let group = || gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        Self {
            label: group(),
            input: group(),
            lower_label: group(),
            upper_label: group(),
        }
    }
}

pub struct ThermalsFrame {
    rows: FactoryHashMap<ThermalSetting, SettingRow<ThermalSetting>>,
    size_groups: SizeGroups,
    changed_settings: HashSet<ThermalSetting>,
    temp_keys: Vec<TemperatureKey>,
    custom_control_supported: bool,
    has_fan_speed: bool,
    hw_based_curve: bool,
    has_auto_threshold: bool,
    has_nvidia_target_temp_default: bool,
}

#[derive(Debug)]
pub enum ThermalsFrameMsg {
    Info(Arc<DeviceInfo>),
    Stats {
        stats: Arc<DeviceStats>,
        initial: bool,
    },
    SettingChanged(ThermalSetting),
    Reset,
}

#[relm4::component(pub)]
impl relm4::Component for ThermalsFrame {
    type Init = ();
    type Input = ThermalsFrameMsg;
    type Output = ThermalsPageMsg;
    type CommandOutput = ();

    view! {
        PageSection {
            set_name: fl!(I18N, "thermals-page"),
            set_hide_visible_container: true,
            #[watch]
            set_visible: model.has_fan_speed
                || model.rows.get(&ThermalSetting::NvidiaTargetTemperature).is_some(),
            // Disable fan configuration when overdrive is disabled on GPUs that have PMFW (RDNA3+)
            #[watch]
            set_sensitive: model.custom_control_supported,

            append_header = &gtk::Box {
                set_spacing: 10,
                set_hexpand: true,
                set_halign: gtk::Align::End,

                append = &gtk::Button {
                    set_label: &fl!(I18N, "fan-curve-editor"),
                    #[watch]
                    set_visible: model.has_fan_speed
                        && model.selected_mode() == Some(FanControlMode::Curve),
                    connect_clicked[sender] => move |_| {
                        sender.output(ThermalsPageMsg::ShowFanCurveEditor).unwrap();
                    },
                },

                append = &gtk::Button {
                    set_label: &fl!(I18N, "default-button"),
                    connect_clicked => ThermalsFrameMsg::Reset,
                    #[watch]
                    set_visible: !model.has_pmfw_options()
                        && (model.has_nvidia_target_temp_default || model.has_fan_speed),
                },

                append = &gtk::Button {
                    set_label: &fl!(I18N, "reset-now-button"),
                    set_tooltip_text: Some(&fl!(I18N, "pmfw-reset-warning")),
                    add_css_class: css::DESTRUCTIVE_ACTION,
                    #[watch]
                    set_visible: model.has_visible_pmfw_options(),
                    connect_clicked => move |_| {
                        APP_BROKER.send(AppMsg::ResetPmfw);
                    },
                },
            },

            append_child = model.rows.widget(),
        },
    }

    fn init(
        _init: Self::Init,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let model = Self {
            rows: FactoryHashMap::builder()
                .launch(AdjustmentCard::init(()).content.clone())
                .forward(sender.input_sender(), |(setting, _)| {
                    ThermalsFrameMsg::SettingChanged(setting)
                }),
            size_groups: SizeGroups::default(),
            changed_settings: HashSet::new(),
            temp_keys: Vec::new(),
            custom_control_supported: false,
            has_fan_speed: false,
            hw_based_curve: false,
            has_auto_threshold: false,
            has_nvidia_target_temp_default: false,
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
            ThermalsFrameMsg::Info(info) => {
                self.custom_control_supported =
                    info.flags.contains(&DeviceFlag::ConfigurableFanControl);
                self.hw_based_curve = info.flags.contains(&DeviceFlag::HasPmfw);
                self.has_auto_threshold = info.flags.contains(&DeviceFlag::AutoFanThreshold);
            }
            ThermalsFrameMsg::Stats { stats, initial } => {
                let has_fan_speed =
                    stats.fan.pwm_current.is_some() || stats.fan.speed_current.is_some();
                let fan_speed_changed = self.has_fan_speed != has_fan_speed;
                self.has_fan_speed = has_fan_speed;

                if initial {
                    self.rows.clear();
                    self.size_groups = SizeGroups::default();
                    self.changed_settings.clear();
                    self.has_nvidia_target_temp_default =
                        self.insert_fan_info_row(
                            ThermalSetting::NvidiaTargetTemperature,
                            fl!(I18N, "target-temp"),
                            "°C",
                            stats.nvidia_thermal_info.target_temp,
                            stats.nvidia_thermal_info.target_temp_default,
                        ) && stats.nvidia_thermal_info.target_temp_default.is_some();

                    let selected_mode =
                        stats.fan.control_mode.filter(|_| stats.fan.control_enabled);
                    self.rows.insert(
                        ThermalSetting::Mode,
                        SettingRowInit {
                            title: fl!(I18N, "fan-mode"),
                            control: SelectInit {
                                options: vec![
                                    fl!(I18N, "auto-page").into(),
                                    fl!(I18N, "curve-page").into(),
                                    fl!(I18N, "static-page").into(),
                                ],
                                selected: FAN_MODES
                                    .iter()
                                    .position(|mode| *mode == selected_mode)
                                    .map(|index| index as u32),
                                default_value: Some(0),
                            }
                            .into(),
                            ..Default::default()
                        },
                    );

                    let pmfw_info = stats.fan.pmfw_info;
                    for (setting, title, unit, info) in [
                        (
                            ThermalSetting::TargetTemperature,
                            fl!(I18N, "target-temp"),
                            "°C",
                            pmfw_info.target_temp,
                        ),
                        (
                            ThermalSetting::AcousticLimit,
                            fl!(I18N, "acoustic-limit"),
                            "RPM",
                            pmfw_info.acoustic_limit,
                        ),
                        (
                            ThermalSetting::AcousticTarget,
                            fl!(I18N, "acoustic-target"),
                            "RPM",
                            pmfw_info.acoustic_target,
                        ),
                        (
                            ThermalSetting::MinimumPwm,
                            fl!(I18N, "min-fan-speed"),
                            "%",
                            pmfw_info.minimum_pwm,
                        ),
                    ] {
                        self.insert_fan_info_row(setting, title, unit, info, None);
                    }

                    self.temp_keys = stats
                        .temps
                        .iter()
                        .filter(|(_, temp)| !temp.display_only)
                        .map(|(key, _)| key.clone())
                        .collect();
                    self.temp_keys.sort();

                    if !self.hw_based_curve && self.temp_keys.len() > 1 {
                        self.rows.insert(
                            ThermalSetting::TemperatureSensor,
                            SettingRowInit {
                                title: fl!(I18N, "temperature-sensor"),
                                control: SelectInit {
                                    options: self
                                        .temp_keys
                                        .iter()
                                        .map(|key| human_temperature_key(key).into())
                                        .collect(),
                                    selected: stats
                                        .fan
                                        .temperature_key
                                        .as_ref()
                                        .and_then(|current| {
                                            self.temp_keys.iter().position(|key| key == current)
                                        })
                                        .or_else(|| {
                                            self.temp_keys
                                                .iter()
                                                .position(|key| *key == TemperatureKey::default())
                                        })
                                        .or(Some(0))
                                        .map(|index| index as u32),
                                    default_value: None,
                                }
                                .into(),
                                ..Default::default()
                            },
                        );
                    }

                    let is_curve_active = selected_mode == Some(FanControlMode::Curve);
                    if !self.hw_based_curve {
                        self.insert_adjustment_row(
                            ThermalSetting::SpindownDelay,
                            fl!(I18N, "spindown-delay"),
                            fl!(I18N, "spindown-delay-tooltip"),
                            AdjustmentInit {
                                unit: "ms".into(),
                                value: stats.fan.spindown_delay_ms.unwrap_or(if is_curve_active {
                                    0
                                } else {
                                    DEFAULT_SPINDOWN_DELAY_MS
                                }) as f64,
                                default_value: Some(0.0),
                                upper: 30_000.0,
                                step_increment: 10.0,
                                page_increment: 10.0,
                                ..Default::default()
                            },
                        );
                        self.insert_adjustment_row(
                            ThermalSetting::ChangeThreshold,
                            fl!(I18N, "speed-change-threshold"),
                            String::new(),
                            AdjustmentInit {
                                unit: "°C".into(),
                                value: stats.fan.change_threshold.unwrap_or(if is_curve_active {
                                    0
                                } else {
                                    DEFAULT_CHANGE_THRESHOLD
                                }) as f64,
                                default_value: Some(0.0),
                                upper: 10.0,
                                page_increment: 1.0,
                                ..Default::default()
                            },
                        );
                    }

                    let temp_range_end = stats
                        .fan
                        .temperature_range
                        .map(|(_, end)| end as f32)
                        .unwrap_or(*DEFAULT_TEMP_RANGE.end());
                    if self.has_auto_threshold && temp_range_end != 0.0 {
                        self.insert_adjustment_row(
                            ThermalSetting::AutoThreshold,
                            fl!(I18N, "automatic-mode-threshold"),
                            fl!(I18N, "automatic-mode-threshold-tooltip"),
                            AdjustmentInit {
                                unit: "°C".into(),
                                value: stats.fan.auto_threshold.unwrap_or(DEFAULT_AUTO_THRESHOLD)
                                    as f64,
                                default_value: Some(DEFAULT_AUTO_THRESHOLD as f64),
                                upper: f64::from(temp_range_end),
                                page_increment: 5.0,
                                ..Default::default()
                            },
                        );
                    }

                    let lower =
                        (f64::from(stats.fan.pwm_min.unwrap_or(*DEFAULT_SPEED_RANGE.start()))
                            * 100.0)
                            .round();
                    let upper =
                        (f64::from(stats.fan.pwm_max.unwrap_or(*DEFAULT_SPEED_RANGE.end()))
                            * 100.0)
                            .round();
                    self.insert_adjustment_row(
                        ThermalSetting::StaticSpeed,
                        fl!(I18N, "static-speed"),
                        String::new(),
                        AdjustmentInit {
                            unit: "%".into(),
                            value: f64::from(
                                stats
                                    .fan
                                    .static_speed
                                    .unwrap_or_else(default_fan_static_speed)
                                    * 100.0,
                            ),
                            default_value: Some(
                                (f64::from(default_fan_static_speed()) * 100.0).clamp(lower, upper),
                            ),
                            lower,
                            upper,
                            page_increment: 5.0,
                            ..Default::default()
                        },
                    );

                    if let Some(zero_rpm) = pmfw_info.zero_rpm_enable {
                        self.rows.insert(
                            ThermalSetting::ZeroRpm,
                            SettingRowInit {
                                title: fl!(I18N, "zero-rpm"),
                                control: BooleanInit {
                                    value: zero_rpm,
                                    default_value: None,
                                }
                                .into(),
                                ..Default::default()
                            },
                        );
                    }
                    self.insert_fan_info_row(
                        ThermalSetting::ZeroRpmTemperature,
                        fl!(I18N, "zero-rpm-stop-temp"),
                        "°C",
                        pmfw_info.zero_rpm_temperature,
                        None,
                    );

                    self.update_row_visibility();
                    sender
                        .output(ThermalsPageMsg::FanModeChanged(self.selected_mode()))
                        .unwrap();
                } else if fan_speed_changed {
                    self.update_row_visibility();
                    sender
                        .output(ThermalsPageMsg::FanModeChanged(self.selected_mode()))
                        .unwrap();
                }
            }
            ThermalsFrameMsg::SettingChanged(setting) => {
                self.changed_settings.insert(setting);
                APP_BROKER.send(AppMsg::SettingsChanged);
                if setting == ThermalSetting::Mode {
                    self.update_row_visibility();
                    sender
                        .output(ThermalsPageMsg::FanModeChanged(self.selected_mode()))
                        .unwrap();
                }
            }
            ThermalsFrameMsg::Reset => {
                for setting in self.rows.keys() {
                    self.rows.send(setting, SettingRowMsg::Reset);
                }
            }
        }

        self.update_view(widgets, sender);
    }
}

impl ThermalsFrame {
    pub fn serialize(
        &self,
        curve: FanCurveMap,
        stored_config: &GpuConfig,
    ) -> ThermalsFrameSerialized {
        let mode = self.selected_mode();
        let fan_control_settings = mode.map(|mode| match mode {
            FanControlMode::Static => FanControlSettings {
                mode: FanControlMode::Static,
                static_speed: self
                    .rows
                    .get(&ThermalSetting::StaticSpeed)
                    .and_then(|row| row.get_value().as_numeric())
                    .map(|value| value as f32 / 100.0),
                ..Default::default()
            },
            FanControlMode::Curve => {
                let serialized_u64 = |setting| {
                    self.rows
                        .get(&setting)
                        .and_then(SettingRow::serialize)
                        .and_then(SettingRowValue::as_numeric)
                        .map(|value| value as u64)
                };
                FanControlSettings {
                    mode: FanControlMode::Curve,
                    curve: Some(FanCurve(curve)),
                    temperature_key: self
                        .rows
                        .get(&ThermalSetting::TemperatureSensor)
                        .and_then(|row| row.get_value().as_selected())
                        .and_then(|index| self.temp_keys.get(index as usize).cloned()),
                    interval_ms: (!self.hw_based_curve)
                        .then(|| {
                            stored_config
                                .fan_control_settings
                                .as_ref()
                                .and_then(|settings| settings.interval_ms)
                        })
                        .flatten(),
                    spindown_delay_ms: serialized_u64(ThermalSetting::SpindownDelay),
                    change_threshold: serialized_u64(ThermalSetting::ChangeThreshold),
                    auto_threshold: serialized_u64(ThermalSetting::AutoThreshold),
                    static_speed: None,
                }
            }
        });

        let pmfw_u32 = |setting, stored: Option<u32>| {
            let row = self.rows.get(&setting)?;
            if self.changed_settings.contains(&setting) {
                row.get_value().as_numeric().map(|value| value as u32)
            } else {
                stored
            }
        };
        let zero_rpm = self.rows.get(&ThermalSetting::ZeroRpm).and_then(|row| {
            if self.changed_settings.contains(&ThermalSetting::ZeroRpm) {
                row.get_value().as_boolean()
            } else {
                stored_config.pmfw_options.zero_rpm
            }
        });
        let zero_rpm_threshold = pmfw_u32(
            ThermalSetting::ZeroRpmTemperature,
            stored_config.pmfw_options.zero_rpm_threshold,
        );

        let pmfw_options = match mode {
            None => PmfwOptions {
                acoustic_limit: pmfw_u32(
                    ThermalSetting::AcousticLimit,
                    stored_config.pmfw_options.acoustic_limit,
                ),
                acoustic_target: pmfw_u32(
                    ThermalSetting::AcousticTarget,
                    stored_config.pmfw_options.acoustic_target,
                ),
                target_temperature: pmfw_u32(
                    ThermalSetting::TargetTemperature,
                    stored_config.pmfw_options.target_temperature,
                ),
                minimum_pwm: pmfw_u32(
                    ThermalSetting::MinimumPwm,
                    stored_config.pmfw_options.minimum_pwm,
                ),
                zero_rpm,
                zero_rpm_threshold,
            },
            Some(FanControlMode::Curve) => PmfwOptions {
                zero_rpm,
                zero_rpm_threshold,
                ..Default::default()
            },
            Some(FanControlMode::Static) => PmfwOptions::default(),
        };

        let nvidia_thermal_options = NvidiaThermalOptions {
            target_temperature: self
                .rows
                .get(&ThermalSetting::NvidiaTargetTemperature)
                .and_then(|row| {
                    if self.has_nvidia_target_temp_default {
                        row.serialize()
                            .and_then(SettingRowValue::as_numeric)
                            .map(|value| value as u32)
                    } else if self
                        .changed_settings
                        .contains(&ThermalSetting::NvidiaTargetTemperature)
                    {
                        row.get_value().as_numeric().map(|value| value as u32)
                    } else {
                        stored_config.nvidia_thermal_options.target_temperature
                    }
                }),
        };

        ThermalsFrameSerialized {
            fan_control_enabled: mode.is_some(),
            fan_control_settings,
            pmfw_options,
            nvidia_thermal_options,
        }
    }

    fn selected_mode(&self) -> Option<FanControlMode> {
        self.has_fan_speed
            .then(|| {
                self.rows
                    .get(&ThermalSetting::Mode)?
                    .get_value()
                    .as_selected()
                    .and_then(|index| FAN_MODES.get(index as usize).copied().flatten())
            })
            .flatten()
    }

    fn has_pmfw_options(&self) -> bool {
        PMFW_SETTINGS
            .iter()
            .any(|setting| self.rows.get(setting).is_some())
    }

    fn has_visible_pmfw_options(&self) -> bool {
        let mode = self.selected_mode();
        PMFW_SETTINGS
            .iter()
            .any(|setting| self.rows.get(setting).is_some() && self.is_row_visible(*setting, mode))
    }

    fn insert_adjustment_row(
        &mut self,
        setting: ThermalSetting,
        title: String,
        info_text: String,
        mut adjustment: AdjustmentInit,
    ) {
        adjustment.lower_label_group = Some(self.size_groups.lower_label.clone());
        adjustment.upper_label_group = Some(self.size_groups.upper_label.clone());
        self.rows.insert(
            setting,
            SettingRowInit {
                title,
                info_text,
                label_group: Some(self.size_groups.label.clone()),
                input_group: Some(self.size_groups.input.clone()),
                control: adjustment.into(),
                ..Default::default()
            },
        );
    }

    fn insert_fan_info_row(
        &mut self,
        setting: ThermalSetting,
        title: String,
        unit: &str,
        info: Option<FanInfo>,
        default_value: Option<u32>,
    ) -> bool {
        let Some(info) = info else {
            return false;
        };
        let (min, max) = info.allowed_range.unwrap_or((0, info.current));
        if min != 0 || max != 0 {
            self.insert_adjustment_row(
                setting,
                title,
                String::new(),
                AdjustmentInit {
                    unit: unit.into(),
                    value: f64::from(info.current),
                    default_value: default_value.map(f64::from),
                    lower: f64::from(min),
                    upper: f64::from(max),
                    page_increment: 5.0,
                    ..Default::default()
                },
            );
            true
        } else {
            false
        }
    }

    fn is_row_visible(&self, setting: ThermalSetting, mode: Option<FanControlMode>) -> bool {
        match setting {
            ThermalSetting::NvidiaTargetTemperature => true,
            ThermalSetting::Mode => self.has_fan_speed,
            ThermalSetting::TargetTemperature
            | ThermalSetting::AcousticLimit
            | ThermalSetting::AcousticTarget
            | ThermalSetting::MinimumPwm => self.has_fan_speed && mode.is_none(),
            ThermalSetting::TemperatureSensor
            | ThermalSetting::SpindownDelay
            | ThermalSetting::ChangeThreshold
            | ThermalSetting::AutoThreshold => {
                self.has_fan_speed && mode == Some(FanControlMode::Curve)
            }
            ThermalSetting::StaticSpeed => {
                self.has_fan_speed && mode == Some(FanControlMode::Static)
            }
            ThermalSetting::ZeroRpm | ThermalSetting::ZeroRpmTemperature => {
                self.has_fan_speed && mode != Some(FanControlMode::Static)
            }
        }
    }

    fn update_row_visibility(&self) {
        let mode = self.selected_mode();
        for setting in self.rows.keys() {
            self.rows.send(
                setting,
                SettingRowMsg::SetVisible(self.is_row_visible(*setting, mode)),
            );
        }
    }
}
