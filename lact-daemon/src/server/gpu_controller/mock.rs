use super::{CommonControllerInfo, GpuController, read_mock_snapshot};
use crate::server::handler::SnapshotDeviceInfo;
use amdgpu_sysfs::gpu_handle::power_profile_mode::PowerProfileModesTable;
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
        read_mock_snapshot(&common.sysfs_path).map(|snapshot| Self { common, snapshot })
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
        Err(anyhow!("Not supported on mock controllers"))
    }

    fn vbios_dump(&self) -> anyhow::Result<Vec<u8>> {
        Err(anyhow!("VBIOS dump is not supported on mock controllers"))
    }

    fn process_list(&self) -> anyhow::Result<ProcessList> {
        Ok(ProcessList::default())
    }
}
