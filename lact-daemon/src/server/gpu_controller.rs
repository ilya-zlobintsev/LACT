#![allow(clippy::module_name_repetitions)]
mod amd;
pub mod common;
mod intel;
#[cfg(feature = "mock")]
mod mock;
#[cfg(feature = "nvidia")]
mod nvidia;

use amd::AmdGpuController;
use intel::IntelGpuController;
use lact_schema::DeviceApiInfo;
use lact_schema::DeviceType;
use lact_schema::ProcessList;
#[cfg(feature = "mock")]
use mock::MockGpuController;
#[cfg(feature = "nvidia")]
use nvidia::NvidiaGpuController;
use tokio::join;

pub const VENDOR_NVIDIA: &str = "10DE";

use crate::config::Config;
use crate::server::handler::{AMD_DRM, INTEL_DRM};
use crate::server::opencl::get_opencl_info;
use crate::server::vulkan::get_vulkan_info;
use amdgpu_sysfs::gpu_handle::power_profile_mode::PowerProfileModesTable;
use anyhow::Context;
use anyhow::anyhow;
use futures::{FutureExt, future::LocalBoxFuture};
use lact_schema::{
    ClocksInfo, DeviceInfo, DeviceStats, GpuPciInfo, PciInfo, PowerStates, config::GpuConfig,
};
use std::io;
use std::os::fd::OwnedFd;
use std::sync::LazyLock;
use std::sync::Mutex;
use std::{collections::HashMap, fs, path::Path, path::PathBuf, rc::Rc};
use tokio::{sync::Notify, task::JoinHandle};
use tracing::{error, warn};

pub type DynGpuController = Box<dyn GpuController>;
type FanControlHandle = (Rc<Notify>, JoinHandle<()>);
const DEFAULT_FAN_INTERVAL_MS: u64 = 500;

pub trait GpuController {
    fn controller_type(&self) -> &'static str;

    fn controller_info(&self) -> &CommonControllerInfo;

    fn device_type(&self) -> DeviceType;

    fn get_info(
        &self,
        unique_vendor: bool,
        include_api_info: bool,
    ) -> LocalBoxFuture<'_, DeviceInfo>;

    fn get_api_info(&self, unique_vendor: bool) -> LocalBoxFuture<'_, DeviceApiInfo> {
        async move {
            let common = self.controller_info();

            let (vulkan_result, opencl_instances) = join!(
                get_vulkan_info(common),
                get_opencl_info(common, unique_vendor)
            );
            let vulkan_instances = vulkan_result.unwrap_or_else(|err| {
                warn!("could not load vulkan info: {err:#}");
                vec![]
            });

            DeviceApiInfo {
                vulkan_instances,
                opencl_instances,
            }
        }
        .boxed_local()
    }

    fn friendly_name(&self) -> Option<String>;

    fn apply_config<'a>(&'a self, config: &'a GpuConfig) -> LocalBoxFuture<'a, anyhow::Result<()>>;

    fn get_stats(&self, gpu_config: Option<&GpuConfig>) -> DeviceStats;

    fn get_clocks_info(&self, gpu_config: Option<&GpuConfig>) -> anyhow::Result<ClocksInfo>;

    fn get_power_states(&self, gpu_config: Option<&GpuConfig>) -> PowerStates;

    fn reset_pmfw_settings(&self) {}

    fn cleanup(&self) -> LocalBoxFuture<'_, ()> {
        async {}.boxed_local()
    }

    fn reset_clocks(&self) -> anyhow::Result<()>;

    fn get_power_profile_modes(&self) -> anyhow::Result<PowerProfileModesTable>;

    fn vbios_dump(&self) -> anyhow::Result<Vec<u8>>;

    fn process_list(&self) -> anyhow::Result<ProcessList>;

    #[cfg(feature = "display-info")]
    fn populate_displays_info(&self, _info: &mut lact_schema::DisplaysInfo) -> anyhow::Result<()> {
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CommonControllerInfo {
    pub sysfs_path: PathBuf,
    pub pci_info: GpuPciInfo,
    pub pci_slot_name: String,
    pub driver: String,
}

impl CommonControllerInfo {
    pub fn build_id(&self) -> String {
        let GpuPciInfo {
            device_pci_info,
            subsystem_pci_info,
        } = &self.pci_info;

        format!(
            "{}:{}-{}:{}-{}",
            device_pci_info.vendor_id,
            device_pci_info.model_id,
            subsystem_pci_info.vendor_id,
            subsystem_pci_info.model_id,
            self.pci_slot_name
        )
    }

    pub fn get_slot_info(&self) -> anyhow::Result<PciSlotInfo> {
        let [domain, bus, dev, func] = self
            .pci_slot_name
            .split([':', '.'])
            .map(|part| u16::from_str_radix(part, 16).context("Could not parse pci slot name part"))
            .collect::<anyhow::Result<Vec<_>>>()?
            .try_into()
            .map_err(|err| anyhow!("Invalid pci slot name format {err:?}"))?;

        Ok(PciSlotInfo {
            domain,
            bus,
            dev,
            func,
        })
    }

    pub fn get_drm_render(&self) -> io::Result<PathBuf> {
        fs::canonicalize(format!(
            "/dev/dri/by-path/pci-{}-render",
            self.pci_slot_name
        ))
    }

    pub fn open_drm_render(&self) -> io::Result<OwnedFd> {
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(self.get_drm_render()?)
            .map(OwnedFd::from)
    }

    pub fn get_drm_card(&self) -> io::Result<PathBuf> {
        fs::canonicalize(format!("/dev/dri/by-path/pci-{}-card", self.pci_slot_name))
    }
}

#[derive(Debug, PartialEq)]
pub struct PciSlotInfo {
    pub domain: u16,
    pub bus: u16,
    pub dev: u16,
    pub func: u16,
}

pub(crate) fn build_controller_info(
    path: PathBuf,
    pci_db: &pciid_parser::Database,
) -> anyhow::Result<CommonControllerInfo> {
    let uevent_path = path.join("uevent");
    let uevent = fs::read_to_string(uevent_path).context("Could not read 'uevent'")?;
    let mut uevent_map = parse_uevent(&uevent);

    let driver = uevent_map
        .remove("DRIVER")
        .context("DRIVER entry missing in 'uevent'")?
        .to_owned();
    let pci_slot_name = uevent_map
        .remove("PCI_SLOT_NAME")
        .context("PCI_SLOT_NAME entry missing in 'uevent'")?
        .to_owned();

    let (vendor_id, device_id) = uevent_map
        .get("PCI_ID")
        .and_then(|id_line| id_line.split_once(':'))
        .context("PCI_ID entry missing in 'uevent'")?;

    let subsystem_entry = uevent_map
        .get("PCI_SUBSYS_ID")
        .and_then(|id_line| id_line.split_once(':'));

    let (subsystem_vendor_id, subsystem_device_id) = subsystem_entry
        .map(|(vendor, device)| (Some(vendor), Some(device)))
        .unwrap_or_default();

    let subsystem_info = subsystem_entry
        .and_then(|(subsys_vendor_id, subsys_device_id)| {
            Some(pci_db.get_device_info(
                u16::from_str_radix(vendor_id, 16).ok()?,
                u16::from_str_radix(device_id, 16).ok()?,
                u16::from_str_radix(subsys_vendor_id, 16).ok()?,
                u16::from_str_radix(subsys_device_id, 16).ok()?,
            ))
        })
        .unwrap_or_default();

    let vendor = pci_db.vendors.get(&u16::from_str_radix(vendor_id, 16)?);

    let mut pci_info = GpuPciInfo {
        device_pci_info: PciInfo {
            vendor_id: vendor_id.to_owned(),
            vendor: vendor.map(|vendor| vendor.name.clone()),
            model_id: device_id.to_owned(),
            model: vendor.and_then(|vendor| {
                vendor
                    .devices
                    .get(&u16::from_str_radix(device_id, 16).ok()?)
                    .map(|device| device.name.clone())
            }),
        },
        subsystem_pci_info: PciInfo {
            vendor_id: subsystem_vendor_id.unwrap_or_default().to_owned(),
            vendor: subsystem_info.subvendor_name.map(str::to_owned),
            model_id: subsystem_device_id.unwrap_or_default().to_owned(),
            model: subsystem_info.subdevice_name.map(str::to_owned),
        },
    };
    pci_info.subsystem_pci_info.model =
        get_embedded_device_name(&pci_info).or(pci_info.subsystem_pci_info.model);

    Ok(CommonControllerInfo {
        sysfs_path: path,
        pci_info,
        pci_slot_name,
        driver,
    })
}

#[cfg_attr(not(feature = "nvidia"), allow(unused_variables))]
pub(crate) fn init_controller(
    common: CommonControllerInfo,
    config: &Config,
) -> anyhow::Result<Box<dyn GpuController>> {
    static INIT_MUTEX: Mutex<()> = Mutex::new(());

    #[cfg(not(feature = "nvidia"))]
    let _ = config;

    // SAFETY: We use global LazyLock to make sure it's safe.
    // Loading of shared libaries is unsafe
    // https://docs.rs/libloading/0.8.8/libloading/struct.Library.html#method.new
    let _guard = INIT_MUTEX.lock().unwrap();

    #[cfg(feature = "nvidia")]
    #[allow(unused_unsafe)]
    let nvml = LazyLock::new(|| unsafe {
        use nvml_wrapper::Nvml;
        use tracing::info;

        Nvml::init()
            .map(|nvml| {
                info!(
                    "Nvidia management library {} loaded",
                    nvml.sys_nvml_version()
                        .unwrap_or_else(|err| err.to_string())
                );
                Rc::new(nvml)
            })
            .inspect_err(|err| {
                error!("could not load Nvidia management library: {err}");
            })
            .ok()
    });

    #[cfg(not(feature = "nvidia"))]
    let nvml: LazyLock<Option<()>> = LazyLock::new(|| None);

    #[cfg(feature = "nvidia")]
    let nvapi = LazyLock::new(|| {
        use crate::server::gpu_controller::nvidia::nvapi::NvApi;
        use tracing::info;

        if config.daemon.disable_nvapi == Some(true) {
            info!("NvAPI support is disabled");
            None
        } else {
            NvApi::new()
                .map(|nvapi| {
                    info!("NvAPI library loaded");
                    Rc::new(nvapi)
                })
                .inspect_err(|err| {
                    warn!("could not load NvAPI library: {err:#}");
                })
                .ok()
        }
    });

    #[cfg(not(feature = "nvidia"))]
    let nvapi: LazyLock<Option<()>> = LazyLock::new(|| None);

    match common.driver.as_str() {
        "amdgpu" | "radeon" => {
            match AmdGpuController::new_from_path(common.clone(), AMD_DRM.as_ref()) {
                Ok(controller) => return Ok(Box::new(controller)),
                Err(err) => error!("could not initialize AMD controller: {err:#}"),
            }
        }
        "i915" | "xe" => {
            if let Some(drm) = INTEL_DRM.as_ref() {
                match IntelGpuController::new(common.clone(), drm) {
                    Ok(controller) => return Ok(Box::new(controller)),
                    Err(err) => error!("could not initialize Intel controller: {err:#}"),
                }
            } else {
                error!("Intel DRM library missing, Intel controls will not be available");
            }
        }
        #[cfg(any(feature = "nvidia", feature = "mock"))]
        "nvidia" => {
            #[cfg(feature = "mock")]
            if let Some(controller) = MockGpuController::new(common.clone()) {
                return Ok(Box::new(controller));
            }

            if is_real_sysfs_path(&common.sysfs_path) {
                #[cfg(feature = "nvidia")]
                if let Some(nvml) = nvml.clone() {
                    match NvidiaGpuController::new(common.clone(), nvml, nvapi.clone()) {
                        Ok(controller) => {
                            return Ok(Box::new(controller));
                        }
                        Err(err) => error!("could not initialize Nvidia controller: {err:#}"),
                    }
                } else {
                    error!("NVML is missing, Nvidia controls will not be available");
                }

                #[cfg(not(feature = "nvidia"))]
                warn!(
                    "GPU at '{}' has unsupported driver '{}', functionality will be limited",
                    common.sysfs_path.display(),
                    common.driver,
                );
            } else {
                warn!(
                    "no mock snapshot found for Nvidia GPU at '{}', functionality will be limited",
                    common.sysfs_path.display(),
                );
            }
        }
        _ => {
            warn!(
                "GPU at '{}' has unsupported driver '{}', functionality will be limited",
                common.sysfs_path.display(),
                common.driver,
            );
        }
    }

    // We use the AMD controller as the fallback even for non-AMD devices, it will at least
    // display basic device information from the SysFS
    Ok(Box::new(
        AmdGpuController::new_from_path(common, None)
            .context("Could initialize fallback controller")?,
    ))
}

fn parse_uevent(data: &str) -> HashMap<&str, &str> {
    data.lines()
        .filter_map(|line| line.split_once('='))
        .collect()
}

fn get_embedded_device_name(pci_info: &GpuPciInfo) -> Option<String> {
    const EXTRA_IDS: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../res/device_ids.json"
    ));
    let extra_ids: serde_json::Value =
        serde_json::from_str(EXTRA_IDS).expect("Could not parse embedded db");

    extra_ids
        .get(pci_info.device_pci_info.vendor_id.to_ascii_lowercase())
        .and_then(|vendor| vendor.get(pci_info.device_pci_info.model_id.to_ascii_lowercase()))
        .and_then(|device| device.get(pci_info.subsystem_pci_info.vendor_id.to_ascii_lowercase()))
        .and_then(|subsys_vendor| {
            subsys_vendor.get(pci_info.subsystem_pci_info.model_id.to_ascii_lowercase())
        })
        .and_then(|subsys_device| subsys_device.as_str())
        .map(str::to_owned)
}

pub(crate) fn is_real_sysfs_path(path: &Path) -> bool {
    path.starts_with("/sys/class/drm")
}

#[cfg(feature = "mock")]
pub(crate) fn read_mock_snapshot(
    common: &CommonControllerInfo,
) -> Option<super::handler::SnapshotDeviceInfo> {
    match try_read_mock_snapshot(common) {
        Ok(snapshot) => snapshot,
        Err(err) => {
            if cfg!(test) {
                panic!("could not load mock snapshot: {err:#}");
            } else {
                error!("could not load mock snapshot: {err:#}");
                None
            }
        }
    }
}

#[cfg(feature = "mock")]
fn try_read_mock_snapshot(
    common: &CommonControllerInfo,
) -> anyhow::Result<Option<super::handler::SnapshotDeviceInfo>> {
    if is_real_sysfs_path(&common.sysfs_path) {
        return Ok(None);
    }

    let Some(base_dir) = common.sysfs_path.parent().and_then(Path::parent) else {
        return Ok(None);
    };

    let mut info_path = base_dir.join("info.json");
    if !info_path.exists()
        && base_dir.ends_with("sys/class/drm")
        && let Some(archive_root) = base_dir
            .parent()
            .and_then(Path::parent)
            .and_then(Path::parent)
    {
        info_path = archive_root.join("info.json");
    }

    let raw_snapshot = match fs::read_to_string(&info_path) {
        Ok(contents) => contents,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(anyhow::Error::new(err).context(format!(
                "could not read snapshot at '{}'",
                info_path.display()
            )));
        }
    };

    let mut value: serde_json::Value = serde_json::from_str(&raw_snapshot)
        .with_context(|| format!("could not parse snapshot at '{}'", info_path.display()))?;

    let device_value = if let Some(devices) = value
        .as_object_mut()
        .and_then(|obj| obj.get_mut("devices"))
        .and_then(serde_json::Value::as_object_mut)
    {
        let id = common.build_id();
        if let Some(device) = devices.remove(&id) {
            device
        } else {
            warn!(
                "mock snapshot at '{}' has no entry for GPU '{id}'",
                info_path.display()
            );
            return Ok(None);
        }
    } else {
        value
    };

    let snapshot = serde_json::from_value(device_value)
        .with_context(|| format!("could not parse snapshot at '{}'", info_path.display()))?;
    Ok(Some(snapshot))
}
