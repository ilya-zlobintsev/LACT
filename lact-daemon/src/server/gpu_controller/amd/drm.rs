pub mod amdgpu;
#[cfg(feature = "mock")]
pub mod mock;

use amdgpu_sysfs::gpu_handle::GpuHandle;
use lact_schema::{AmdUmaCarveout, CacheInfo, DeviceType, DrmInfo};
use libdrm_amdgpu_sys::AMDGPU::VBIOS::VbiosInfo;
use nix::errno::Errno;

pub trait DrmProvider {
    fn get_drm_info(
        &self,
        handle: &GpuHandle,
        cache_info: Option<CacheInfo>,
        uma_carveout: Option<AmdUmaCarveout>,
    ) -> Option<DrmInfo>;

    fn get_device_type(&self) -> Option<DeviceType>;

    fn get_gtt_size(&self) -> Result<u64, Errno>;

    fn get_gtt_used(&self) -> Result<u64, Errno>;

    fn get_vram_clock(&self) -> Result<u64, Errno>;

    fn get_vbios_info(&self) -> Result<VbiosInfo, Errno>;

    fn get_device_name(&self) -> Option<String>;
}
