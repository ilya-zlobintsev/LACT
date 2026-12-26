use super::{DrmProvider, VramInfo};
use crate::server::{
    gpu_controller::{CommonControllerInfo, read_mock_snapshot},
    handler::SnapshotDeviceInfo,
};
use lact_schema::IntelDrmInfo;

pub struct MockDrmProvider {
    snapshot: SnapshotDeviceInfo,
}

impl MockDrmProvider {
    pub(crate) fn new(common: &CommonControllerInfo) -> Option<Self> {
        Some(Self {
            snapshot: read_mock_snapshot(common)?,
        })
    }
}

impl DrmProvider for MockDrmProvider {
    fn get_intel_info(&self) -> IntelDrmInfo {
        self.snapshot
            .info
            .drm_info
            .as_ref()
            .map(|info| info.intel.clone())
            .unwrap_or_default()
    }

    fn get_vram_info(&self) -> VramInfo {
        VramInfo {
            total: self.snapshot.stats.vram.total.unwrap_or(0),
            used: self.snapshot.stats.vram.used.unwrap_or(0),
            mem_info: self
                .snapshot
                .info
                .drm_info
                .as_ref()
                .and_then(|info| info.memory_info.clone())
                .unwrap_or_default(),
        }
    }
}
