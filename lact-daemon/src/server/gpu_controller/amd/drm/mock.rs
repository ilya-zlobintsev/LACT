use super::DrmProvider;
use crate::server::{gpu_controller::read_mock_snapshot, handler::SnapshotDeviceInfo};
use lact_schema::{AmdUmaCarveout, DeviceType, DrmInfo};
use libdrm_amdgpu_sys::AMDGPU::VBIOS::VbiosInfo;
use nix::errno::Errno;
use std::path::Path;

pub struct MockDrmProvider {
    snapshot: SnapshotDeviceInfo,
}

impl MockDrmProvider {
    pub fn new(sysfs: &Path) -> Option<Self> {
        Some(Self {
            snapshot: read_mock_snapshot(sysfs)?,
        })
    }
}

impl DrmProvider for MockDrmProvider {
    fn get_drm_info(
        &self,
        _handle: &amdgpu_sysfs::gpu_handle::GpuHandle,
        cache_info: Option<lact_schema::CacheInfo>,
        amd_uma_carveout: Option<AmdUmaCarveout>,
    ) -> Option<DrmInfo> {
        self.snapshot.info.drm_info.clone().map(|info| DrmInfo {
            cache_info,
            amd_uma_carveout,
            ..info
        })
    }

    fn get_device_type(&self) -> Option<DeviceType> {
        Some(DeviceType::Dedicated)
    }

    fn get_gtt_size(&self) -> Result<u64, Errno> {
        self.snapshot
            .stats
            .vram
            .gtt_total_usable
            .ok_or(Errno::EPERM)
    }

    fn get_gtt_used(&self) -> Result<u64, Errno> {
        self.snapshot.stats.vram.gtt_used.ok_or(Errno::EPERM)
    }

    fn get_vram_clock(&self) -> Result<u64, Errno> {
        self.snapshot
            .stats
            .clockspeed
            .vram_clockspeed
            .ok_or(Errno::EPERM)
    }

    fn get_vbios_info(&self) -> Result<VbiosInfo, Errno> {
        Err(Errno::EPERM)
    }

    fn get_device_name(&self) -> Option<String> {
        self.snapshot
            .info
            .drm_info
            .as_ref()
            .and_then(|info| info.device_name.clone())
    }
}
