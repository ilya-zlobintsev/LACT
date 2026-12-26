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
            gpu_controller::{build_controller_info, init_controller, try_read_mock_snapshot},
            handler::{read_pci_db, resolve_drm_base_path},
        },
    };
    use lact_schema::{DrmInfo, FanStats, VulkanInfo};
    use serde_json::json;
    use std::{fs, path::Path};
    use tempfile::tempdir;

    const NVIDIA_UEVENT: &str = "\
DRIVER=nvidia
PCI_CLASS=30000
PCI_ID=10DE:2783
PCI_SUBSYS_ID=10DE:18FE
PCI_SLOT_NAME=0000:0a:00.0
";

    fn write_device(base_dir: &Path, uevent: &str) -> std::path::PathBuf {
        let device_dir = base_dir.join("card1/device");
        fs::create_dir_all(&device_dir).unwrap();
        fs::write(device_dir.join("uevent"), uevent).unwrap();
        device_dir
    }

    fn minimal_snapshot_json(device_name: &str) -> serde_json::Value {
        let pci_info = json!({
            "device_pci_info": { "vendor_id": "10DE", "model_id": "2783" },
            "subsystem_pci_info": { "vendor_id": "10DE", "model_id": "18FE" }
        });
        let drm_info = DrmInfo {
            device_name: Some(device_name.to_owned()),
            vram_clock_ratio: 1.0,
            ..Default::default()
        };
        let vulkan = VulkanInfo {
            device_name: device_name.to_owned(),
            api_version: "1.3.289".to_owned(),
            ..Default::default()
        };
        json!({
            "pci_info": pci_info,
            "info": {
                "pci_info": pci_info,
                "vulkan_instances": [vulkan],
                "driver": "nvidia",
                "link_info": {},
                "drm_info": drm_info,
                "flags": []
            },
            "stats": DeviceStats { fan: FanStats::default(), ..Default::default() },
            "clocks_info": null,
            "power_profile_modes": null,
            "power_states": PowerStates::default()
        })
    }

    #[tokio::test(flavor = "local")]
    #[cfg_attr(miri, ignore)]
    async fn loads_full_tarball_snapshot_by_build_id() {
        let dir = tempdir().unwrap();
        let drm_dir = dir.path().join("sys/class/drm");
        let device_dir = write_device(&drm_dir, NVIDIA_UEVENT);
        let common = build_controller_info(device_dir, &read_pci_db()).unwrap();
        let nvidia_id = common.build_id();

        let full_snapshot = json!({
            "system_info": null,
            "devices": {
                "1002:744C-1002:0E36-0000:03:00.0": minimal_snapshot_json("AMD Radeon RX 7900 XTX"),
                nvidia_id: minimal_snapshot_json("NVIDIA GeForce RTX 4070 SUPER"),
            }
        });
        fs::write(
            dir.path().join("info.json"),
            serde_json::to_vec(&full_snapshot).unwrap(),
        )
        .unwrap();

        assert_eq!(resolve_drm_base_path(dir.path().to_path_buf()), drm_dir);

        let controller = init_controller(common.clone(), &Config::default()).unwrap();
        assert_eq!(controller.controller_type(), "mock");
        assert_eq!(
            controller.friendly_name().as_deref(),
            Some("NVIDIA GeForce RTX 4070 SUPER")
        );
        assert!(
            controller
                .get_info(true, false)
                .await
                .api_info
                .vulkan_instances
                .is_empty()
        );
        assert_eq!(
            controller
                .get_info(true, true)
                .await
                .api_info
                .vulkan_instances
                .len(),
            1
        );
        assert_eq!(
            controller.get_api_info(true).await.vulkan_instances.len(),
            1
        );
        assert!(
            controller
                .apply_config(&GpuConfig::default())
                .await
                .is_err()
        );

        let mut unknown = common;
        unknown.pci_slot_name = "0000:0b:00.0".to_owned();
        assert!(read_mock_snapshot(&unknown).is_none());
    }

    #[test]
    #[cfg_attr(miri, ignore)]
    fn non_sysfs_without_snapshot_falls_back_and_malformed_json_errors() {
        let dir = tempdir().unwrap();
        let device_dir = write_device(dir.path(), NVIDIA_UEVENT);
        let common = build_controller_info(device_dir, &read_pci_db()).unwrap();

        let controller = init_controller(common.clone(), &Config::default()).unwrap();
        assert_eq!(controller.controller_type(), "amd");

        fs::write(dir.path().join("info.json"), r#"{"pci_info": 1}"#).unwrap();
        assert!(try_read_mock_snapshot(&common).is_err());
    }
}
