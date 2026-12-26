use super::{CommonControllerInfo, GpuController, read_mock_snapshot};
use crate::server::handler::SnapshotDeviceInfo;
use amdgpu_sysfs::gpu_handle::power_profile_mode::{PowerProfile, PowerProfileModesTable};
use anyhow::{Context, anyhow};
use futures::{FutureExt, future::LocalBoxFuture};
use lact_schema::{
    ClocksInfo, DeviceApiInfo, DeviceInfo, DeviceStats, DeviceType, PowerStates, ProcessList,
    config::GpuConfig,
};

pub(crate) struct MockGpuController {
    common: CommonControllerInfo,
    snapshot: SnapshotDeviceInfo,
}

impl MockGpuController {
    pub(crate) fn new(common: CommonControllerInfo) -> Option<Self> {
        read_mock_snapshot(&common).map(|snapshot| Self { common, snapshot })
    }
}

impl GpuController for MockGpuController {
    fn controller_type(&self) -> &'static str {
        "mock"
    }

    fn controller_info(&self) -> &CommonControllerInfo {
        &self.common
    }

    fn device_type(&self) -> DeviceType {
        DeviceType::Dedicated
    }

    fn friendly_name(&self) -> Option<String> {
        self.snapshot
            .info
            .drm_info
            .as_ref()
            .and_then(|info| info.device_name.clone())
            .or_else(|| self.common.pci_info.device_pci_info.model.clone())
    }

    fn get_info(
        &self,
        _unique_vendor: bool,
        include_api_info: bool,
    ) -> LocalBoxFuture<'_, DeviceInfo> {
        let mut info = self.snapshot.info.clone();
        if !include_api_info {
            info.api_info = DeviceApiInfo::default();
        }
        async move { info }.boxed_local()
    }

    fn get_api_info(&self, _unique_vendor: bool) -> LocalBoxFuture<'_, DeviceApiInfo> {
        let api_info = self.snapshot.info.api_info.clone();
        async move { api_info }.boxed_local()
    }

    fn apply_config<'a>(
        &'a self,
        _config: &'a GpuConfig,
    ) -> LocalBoxFuture<'a, anyhow::Result<()>> {
        async {
            Err(anyhow!(
                "Applying settings is not supported on mock controllers"
            ))
        }
        .boxed_local()
    }

    fn get_stats(&self, _gpu_config: Option<&GpuConfig>) -> DeviceStats {
        self.snapshot.stats.clone()
    }

    fn get_clocks_info(&self, _gpu_config: Option<&GpuConfig>) -> anyhow::Result<ClocksInfo> {
        self.snapshot
            .clocks_info
            .clone()
            .context("No clocks info in snapshot")
    }

    fn get_power_states(&self, _gpu_config: Option<&GpuConfig>) -> PowerStates {
        self.snapshot.power_states.clone()
    }

    fn reset_clocks(&self) -> anyhow::Result<()> {
        Ok(())
    }

    fn get_power_profile_modes(&self) -> anyhow::Result<PowerProfileModesTable> {
        let table = self
            .snapshot
            .power_profile_modes
            .as_ref()
            .context("No power profile modes in snapshot")?;
        Ok(PowerProfileModesTable {
            modes: table
                .modes
                .iter()
                .map(|(&id, profile)| {
                    (
                        id,
                        PowerProfile {
                            name: profile.name.clone(),
                            components: profile.components.clone(),
                        },
                    )
                })
                .collect(),
            value_names: table.value_names.clone(),
            active: table.active,
        })
    }

    fn vbios_dump(&self) -> anyhow::Result<Vec<u8>> {
        Err(anyhow!("VBIOS dump is not supported on mock controllers"))
    }

    fn process_list(&self) -> anyhow::Result<ProcessList> {
        Ok(ProcessList::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::Config,
        server::{
            gpu_controller::{build_controller_info, init_controller},
            handler::{read_pci_db, resolve_drm_base_path},
        },
    };
    use amdgpu_sysfs::gpu_handle::{PowerLevelId, fan_control::FanInfo};
    use indexmap::IndexMap;
    use lact_schema::{
        ClocksTable, ClockspeedStats, DrmInfo, FanStats, NvidiaClockOffset, NvidiaClocksTable,
        NvidiaThermalInfo, OpenCLInfo, PowerState, PowerStats, TemperatureEntry, TemperatureKey,
        VulkanInfo,
    };
    use nvml_wrapper::enums::device::PowerMizerMode;
    use serde_json::json;
    use std::{fs, path::Path};
    use tempfile::tempdir;

    const NVIDIA_UEVENT: &str = "\
DRIVER=nvidia
PCI_CLASS=30000
PCI_ID=10DE:2704
PCI_SUBSYS_ID=1462:5110
PCI_SLOT_NAME=0000:09:00.0
";

    fn write_device(base_dir: &Path, uevent: &str) -> std::path::PathBuf {
        let device_dir = base_dir.join("card1/device");
        fs::create_dir_all(&device_dir).unwrap();
        fs::write(device_dir.join("uevent"), uevent).unwrap();
        device_dir
    }

    fn sample_snapshot_json(device_name: &str) -> serde_json::Value {
        let pci_info = json!({
            "device_pci_info": {
                "vendor_id": "10DE",
                "vendor": "NVIDIA Corporation",
                "model_id": "2704",
                "model": "AD103 [GeForce RTX 4080]"
            },
            "subsystem_pci_info": {
                "vendor_id": "1462",
                "vendor": "Micro-Star International Co., Ltd. [MSI]",
                "model_id": "5110",
                "model": "MSI RTX 4080 Suprim X"
            }
        });

        let vulkan_instance = VulkanInfo {
            device_name: device_name.to_owned(),
            api_version: "1.3.289".to_owned(),
            ..Default::default()
        };
        let opencl_instance = OpenCLInfo {
            platform_name: "NVIDIA CUDA".to_owned(),
            device_name: device_name.to_owned(),
            ..Default::default()
        };

        let mut temps = IndexMap::new();
        temps.insert(
            TemperatureKey::Edge,
            TemperatureEntry {
                value: amdgpu_sysfs::hw_mon::Temperature {
                    current: Some(45.0),
                    crit: Some(90.0),
                    crit_hyst: None,
                },
                primary: true,
                display_only: false,
            },
        );

        let stats = DeviceStats {
            fan: FanStats::default(),
            nvidia_thermal_info: NvidiaThermalInfo {
                target_temp: Some(FanInfo {
                    current: 83,
                    allowed_range: Some((65, 88)),
                }),
                target_temp_default: Some(83),
            },
            clockspeed: ClockspeedStats {
                gpu_clockspeed: Some(2505),
                vram_clockspeed: Some(11202),
                ..Default::default()
            },
            power: PowerStats {
                current: Some(120.5),
                cap_current: Some(320.0),
                ..Default::default()
            },
            temps,
            active_power_mizer_mode: Some(PowerMizerMode::Adaptive),
            supported_power_mizer_modes: Some(vec![PowerMizerMode::Auto, PowerMizerMode::Adaptive]),
            ..Default::default()
        };

        let clocks_info = ClocksInfo {
            table: Some(ClocksTable::Nvidia(NvidiaClocksTable {
                gpu_offsets: IndexMap::from([(
                    0,
                    NvidiaClockOffset {
                        current: 150,
                        default: 0,
                        min: -1000,
                        max: 1000,
                    },
                )]),
                gpu_clock_range: Some((210, 3105)),
                vram_clock_range: Some((405, 11202)),
                ..Default::default()
            })),
            ..Default::default()
        };

        let power_states = PowerStates {
            core: vec![PowerState {
                enabled: true,
                min_value: Some(210),
                value: 3105,
                id: Some(PowerLevelId::Index(0)),
            }],
            vram: vec![],
        };

        let drm_info = DrmInfo {
            device_name: Some(device_name.to_owned()),
            vram_clock_ratio: 1.0,
            ..Default::default()
        };

        json!({
            "pci_info": pci_info,
            "info": {
                "pci_info": pci_info,
                "vulkan_instances": [vulkan_instance],
                "opencl_instances": [opencl_instance],
                "driver": "nvidia 565.77",
                "link_info": {},
                "drm_info": drm_info,
                "flags": ["ConfigurableFanControl", "AutoFanThreshold"]
            },
            "stats": stats,
            "clocks_info": clocks_info,
            "power_profile_modes": null,
            "power_states": power_states
        })
    }

    #[tokio::test(flavor = "local")]
    #[cfg_attr(miri, ignore)]
    async fn loads_single_device_snapshot() {
        let dir = tempdir().unwrap();
        let device_dir = write_device(dir.path(), NVIDIA_UEVENT);
        fs::write(
            dir.path().join("info.json"),
            serde_json::to_vec(&sample_snapshot_json("NVIDIA GeForce RTX 4080")).unwrap(),
        )
        .unwrap();

        let common = build_controller_info(device_dir, &read_pci_db()).unwrap();
        let controller = init_controller(common, &Config::default()).unwrap();

        assert_eq!(controller.controller_type(), "mock");
        assert_eq!(
            controller.friendly_name().as_deref(),
            Some("NVIDIA GeForce RTX 4080")
        );

        let info_no_api = controller.get_info(true, false).await;
        assert!(info_no_api.api_info.vulkan_instances.is_empty());
        assert!(info_no_api.api_info.opencl_instances.is_empty());

        let info_with_api = controller.get_info(true, true).await;
        assert_eq!(info_with_api.api_info.vulkan_instances.len(), 1);
        assert_eq!(info_with_api.api_info.opencl_instances.len(), 1);

        let api_info = controller.get_api_info(true).await;
        assert_eq!(api_info.vulkan_instances.len(), 1);
        assert_eq!(api_info.opencl_instances.len(), 1);

        let stats = controller.get_stats(None);
        assert_eq!(stats.power.current, Some(120.5));
        assert_eq!(
            stats.active_power_mizer_mode,
            Some(PowerMizerMode::Adaptive)
        );
        assert_eq!(stats.nvidia_thermal_info.target_temp_default, Some(83));
        assert_eq!(stats.temps[&TemperatureKey::Edge].value.current, Some(45.0));

        let clocks_info = controller.get_clocks_info(None).unwrap();
        let Some(ClocksTable::Nvidia(table)) = clocks_info.table else {
            panic!("expected Nvidia clocks table");
        };
        assert_eq!(table.gpu_offsets[&0].current, 150);
        assert_eq!(controller.get_power_states(None).core.len(), 1);
        assert!(
            controller
                .apply_config(&GpuConfig::default())
                .await
                .is_err()
        );
    }

    #[test]
    #[cfg_attr(miri, ignore)]
    fn loads_full_tarball_snapshot_by_build_id() {
        let dir = tempdir().unwrap();
        let drm_dir = dir.path().join("sys/class/drm");
        let device_dir = write_device(&drm_dir, NVIDIA_UEVENT);

        let pci_db = read_pci_db();
        let common = build_controller_info(device_dir.clone(), &pci_db).unwrap();
        let nvidia_id = common.build_id();

        let full_snapshot = json!({
            "system_info": null,
            "devices": {
                "1002:744C-1002:0E36-0000:03:00.0": sample_snapshot_json("AMD Radeon RX 7900 XTX"),
                nvidia_id: sample_snapshot_json("NVIDIA GeForce RTX 4080"),
            }
        });
        fs::write(
            dir.path().join("info.json"),
            serde_json::to_vec(&full_snapshot).unwrap(),
        )
        .unwrap();

        assert_eq!(resolve_drm_base_path(dir.path().to_path_buf()), drm_dir);

        let matched = read_mock_snapshot(&common).unwrap();
        assert_eq!(
            matched
                .info
                .drm_info
                .as_ref()
                .and_then(|d| d.device_name.as_deref()),
            Some("NVIDIA GeForce RTX 4080")
        );

        let mut unknown = common;
        unknown.pci_slot_name = "0000:0a:00.0".to_owned();
        assert!(read_mock_snapshot(&unknown).is_none());
    }
}
