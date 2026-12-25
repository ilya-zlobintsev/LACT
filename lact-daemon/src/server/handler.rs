use super::{
    gpu_controller::{DynGpuController, GpuController, common::fan_control::FanCurveExt},
    profiles::ProfileWatcherCommand,
    system::{self},
};
#[cfg(feature = "display-info")]
use crate::server::display;
use crate::system::{
    polkit::{self, PolkitWrapper},
    run_command,
};
use crate::{
    bindings::intel::IntelDrm,
    config::Config,
    server::{
        ClientContext,
        gpu_controller::{build_controller_info, init_controller},
        profiles,
        system::DAEMON_VERSION,
    },
};
use amdgpu_sysfs::gpu_handle::{
    PerformanceLevel, PowerLevelKind, power_profile_mode::PowerProfileModesTable,
};
use anyhow::{Context, anyhow, bail};
use lact_schema::{
    ClocksInfo, DeviceApiInfo, DeviceInfo, DeviceListEntry, DeviceStats, DisplaysInfo,
    FanControlMode, FanOptions, GpuPciInfo, PmfwOptions, PowerStates, ProcessList, ProfileRule,
    ProfileWatcherState, ProfilesInfo,
    config::{
        FanControlSettings, FanCurve, GpuConfig, Profile, ProfileHooks, default_fan_static_speed,
    },
    default_fan_curve,
    request::{ClockspeedType, ConfirmCommand, ProfileBase, SetClocksCommand},
};
use libdrm_amdgpu_sys::LibDrmAmdgpu;
use libflate::gzip;
use nix::libc;
use pciid_parser::Database;
use serde::Serialize;
use serde_json::json;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap},
    env,
    fs::{self, File, Permissions},
    io::{BufWriter, Cursor, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    rc::Rc,
    sync::LazyLock,
    time::{Duration, Instant},
};
use tokio::{
    process::Command,
    select,
    sync::{RwLock, RwLockReadGuard, mpsc, oneshot},
    task::JoinHandle,
    time::{sleep, timeout},
};
use tracing::{debug, error, info, trace, warn};
use zbus_polkit::policykit1;

const CONTROLLERS_LOAD_RETRY_ATTEMPTS: u8 = 5;
const CONTROLLERS_LOAD_RETRY_INTERVAL: u64 = 3;

const PROFILE_WATCHER_EXIT_TIMEOUT: Duration = Duration::from_secs(1);

const SNAPSHOT_GLOBAL_PATHS: &[&str] = &[
    "/sys/module/amdgpu/parameters",
    "/etc/lact/config.yaml",
    "/run/host/root/etc/lact/config.yaml",
    "/proc/version",
    "/proc/cmdline",
    "/sys/class/kfd/kfd",
    "/etc/os-release",
];
const SNAPSHOT_EXCLUDED_FILENAME_PREFIXES: &[&str] = &[
    "serial_number",
    "autosuspend_delay_ms",
    "new_device",
    "delete_device",
    "remove",
    "rescan",
    "reset",
    "rom",
    "resource",
    "i2c",
    "drm",
    "graphics",
    "pcie_bw",
    "msi_irqs",
    "mtd",
    "intel_pmt",
];
const CONFIG_RESET_CMDLINE_ARG: &str = "lact-reset";

type ProfileHolds = Rc<RefCell<Vec<(u64, Rc<str>, mpsc::Sender<()>)>>>;
type ProfileHoldSnapshot = Rc<RefCell<Option<(Option<Rc<str>>, bool)>>>;

#[derive(Clone)]
pub struct Handler {
    pub config: Rc<RwLock<Config>>,
    gpu_controllers: Rc<RwLock<BTreeMap<String, DynGpuController>>>,
    confirm_config_tx: Rc<RefCell<Option<oneshot::Sender<ConfirmCommand>>>>,
    pub config_last_saved: Rc<Cell<Instant>>,
    profile_watcher_tx: Rc<RefCell<Option<mpsc::Sender<ProfileWatcherCommand>>>>,
    pub profile_watcher_state: Rc<RefCell<Option<ProfileWatcherState>>>,
    profile_watcher_join_handle: Rc<RefCell<Option<JoinHandle<()>>>>,
    profile_holds: ProfileHolds,
    profile_hold_snapshot: ProfileHoldSnapshot,
    next_hold_cookie: Rc<Cell<u64>>,
    polkit_wrapper: Option<PolkitWrapper>,
    ignored_gpu_ids: Rc<RwLock<Vec<String>>>,
    reload_tx: Rc<mpsc::Sender<Duration>>,
}

impl<'a> Handler {
    pub async fn new(
        config: Config,
        polkit_wrapper: Option<PolkitWrapper>,
    ) -> anyhow::Result<Self> {
        let base_path = drm_base_path();
        let pci_db = read_pci_db();

        Self::with_base_path(&base_path, config, &pci_db, polkit_wrapper).await
    }

    pub(crate) async fn with_base_path(
        base_path: &Path,
        mut config: Config,
        pci_db: &Database,
        polkit_proxy: Option<PolkitWrapper>,
    ) -> anyhow::Result<Self> {
        let mut controllers = BTreeMap::new();

        // Sometimes LACT starts too early in the boot process, before the sysfs is initialized.
        // For such scenarios there is a retry logic when no GPUs were found,
        // or if some of the PCI devices don't have a drm entry yet.
        for i in 1..=CONTROLLERS_LOAD_RETRY_ATTEMPTS {
            controllers = load_controllers(base_path, pci_db, &[], &config)?;

            let mut should_retry = false;

            if controllers.is_empty() {
                warn!("no GPUs were found");
                should_retry = true;
            }

            if should_retry {
                info!(
                    "retrying in {CONTROLLERS_LOAD_RETRY_INTERVAL}s (attempt {i}/{CONTROLLERS_LOAD_RETRY_ATTEMPTS})"
                );
                sleep(Duration::from_secs(CONTROLLERS_LOAD_RETRY_INTERVAL)).await;
            } else {
                break;
            }
        }
        info!("initialized {} GPUs", controllers.len());

        match fs::read_to_string("/proc/cmdline") {
            Ok(cmdline) => {
                if cmdline
                    .split_ascii_whitespace()
                    .any(|item| item == CONFIG_RESET_CMDLINE_ARG)
                {
                    // Save old config in a different file
                    let datetime = jiff::ZonedDateTime::now().strftime("%Y%m%d-%H%M%S");
                    let backup_filename = format!("config.reset-{datetime}.yaml");

                    if let Err(err) =
                        config.save_with_name(&Cell::new(Instant::now()), &backup_filename)
                    {
                        error!("could not back up old config: {err:#}");
                    }

                    info!(
                        "detected reset boot argument, resetting config (old config backed up to {backup_filename})"
                    );
                    config = Config::default();
                    if let Err(err) = config.save(&Cell::new(Instant::now())) {
                        error!("could not save config: {err:#}");
                    }
                }
            }
            Err(err) => {
                warn!("could not read kernel cmdline: {err}");
            }
        }

        let original_config_version = config.version;
        config.migrate_versions(&controllers);
        let live_ids = controllers.keys().cloned().collect::<Vec<_>>();
        let gpu_ids_rebound = config.rebind_gpu_ids(&live_ids);
        if config.version != original_config_version || gpu_ids_rebound {
            config.save(&Cell::new(Instant::now()))?;
        }

        let (reload_tx, reload_rx) = mpsc::channel(16);

        let handler = Self {
            gpu_controllers: Rc::new(RwLock::new(controllers)),
            config: Rc::new(RwLock::new(config)),
            confirm_config_tx: Rc::new(RefCell::new(None)),
            config_last_saved: Rc::new(Cell::new(Instant::now())),
            profile_watcher_tx: Rc::new(RefCell::new(None)),
            profile_watcher_state: Rc::new(RefCell::new(None)),
            profile_watcher_join_handle: Rc::new(RefCell::new(None)),
            profile_holds: Rc::new(RefCell::new(Vec::new())),
            profile_hold_snapshot: Rc::new(RefCell::new(None)),
            next_hold_cookie: Rc::new(Cell::new(1)),
            polkit_wrapper: polkit_proxy,
            ignored_gpu_ids: Rc::new(RwLock::new(Vec::new())),
            reload_tx: Rc::new(reload_tx),
        };

        if let Err(err) = handler.apply_current_config().await {
            error!("could not apply config: {err:#}");
        }

        if let Some(profile_name) = &handler.config.read().await.current_profile {
            info!("using profile '{profile_name}'");
        }

        if handler.config.read().await.auto_switch_profiles {
            handler.start_profile_watcher().await;
        }

        tokio::task::spawn_local(handle_reload_events(handler.clone(), reload_rx));

        // Eagerly release memory
        // `load_controllers` allocates and deallocates the entire PCI ID database,
        // this tells the os to release it right away, lowering measured memory usage (the actual usage is low regardless as it was already deallocated)
        #[cfg(target_env = "gnu")]
        unsafe {
            libc::malloc_trim(0);
        }

        Ok(handler)
    }

    pub async fn apply_current_config(&self) -> anyhow::Result<()> {
        let config = self.config.read().await;
        let controllers = self.gpu_controllers.read().await;
        apply_config_to_controllers(&controllers, &config).await
    }

    pub async fn notify_reload_gpus(&self, accum_interval: Duration) {
        self.reload_tx.send(accum_interval).await.unwrap();
    }

    async fn reload_gpus(&self) {
        // Every path that needs both locks takes configuration first, then the
        // controller set. Keep hotplug on that order so a concurrent config
        // request cannot deadlock against GPU reload.
        let mut config = self.config.write().await;
        let mut controllers_guard = self.gpu_controllers.write().await;
        let detached_ids = self.ignored_gpu_ids.read().await;

        let base_path = drm_base_path();
        let pci_db = read_pci_db();
        match load_controllers(&base_path, &pci_db, &detached_ids, &config) {
            Ok(new_controllers) => {
                info!(
                    "GPU list reloaded with {} devices, reapplying configuration",
                    new_controllers.len()
                );

                let live_ids = new_controllers.keys().cloned().collect::<Vec<_>>();
                if config.rebind_gpu_ids(&live_ids)
                    && let Err(err) = config.save(&self.config_last_saved)
                {
                    error!("could not save rebound GPU configuration: {err:#}");
                }

                for old_controller in controllers_guard.values() {
                    old_controller.cleanup().await;
                    let _ = old_controller.reset_clocks();
                }

                *controllers_guard = new_controllers;

                match apply_config_to_controllers(&controllers_guard, &config).await {
                    Ok(()) => {
                        info!("configuration applied");
                    }
                    Err(err) => {
                        error!("could not reapply config: {err:#}");
                    }
                }
            }
            Err(err) => {
                error!("could not load GPU controllers: {err:#}");
            }
        }
    }

    async fn stop_profile_watcher(&self) {
        let tx = self.profile_watcher_tx.borrow_mut().take();
        let join_handle = self.profile_watcher_join_handle.borrow_mut().take();
        if let (Some(existing_stop_notify), Some(join_handle)) = (tx, join_handle) {
            let _ = existing_stop_notify.send(ProfileWatcherCommand::Stop).await;
            let _ = join_handle.await;
        }
    }

    pub async fn start_profile_watcher(&self) {
        self.stop_profile_watcher().await;

        let (profile_watcher_tx, profile_watcher_rx) = mpsc::channel(5);
        *self.profile_watcher_tx.borrow_mut() = Some(profile_watcher_tx);
        *self.profile_watcher_join_handle.borrow_mut() = Some(tokio::task::spawn_local(
            profiles::run_watcher(self.clone(), profile_watcher_rx),
        ));
        info!("started new profile watcher");
    }

    async fn edit_gpu_config<F: FnOnce(&mut GpuConfig)>(
        &self,
        id: String,
        f: F,
    ) -> anyhow::Result<u64> {
        if self
            .confirm_config_tx
            .try_borrow_mut()
            .map_err(|err| anyhow!("{err}"))?
            .is_some()
        {
            return Err(anyhow!(
                "There is an unconfirmed configuration change pending"
            ));
        }

        let (previous_config, apply_timer) = {
            let config = self.config.read().await;
            let apply_timer = config.apply_settings_timer;
            let gpu_config = config.gpus()?.get(&id).cloned().unwrap_or_default();
            (gpu_config, apply_timer)
        };

        let mut new_config = previous_config.clone();
        f(&mut new_config);

        let controller = self.controller_by_id(&id).await?;

        match controller.apply_config(&new_config).await {
            Ok(()) => {
                self.config
                    .write()
                    .await
                    .gpus_mut()?
                    .insert(id.clone(), new_config);
                self.wait_config_confirm(id, previous_config, apply_timer)?;

                Ok(apply_timer)
            }
            Err(apply_err) => {
                error!("could not apply settings: {apply_err:?}");
                match controller.apply_config(&previous_config).await {
                    Ok(()) => Err(apply_err.context("Could not apply settings")),
                    Err(err) => Err(apply_err.context(err.context(
                        "Could not apply settings, and could not reset to previous settings",
                    ))),
                }
            }
        }
    }

    /// Should be called after applying new config without writing it
    fn wait_config_confirm(
        &self,
        id: String,
        previous_config: GpuConfig,
        apply_timer: u64,
    ) -> anyhow::Result<()> {
        let (tx, rx) = oneshot::channel();
        *self
            .confirm_config_tx
            .try_borrow_mut()
            .map_err(|err| anyhow!("{err}"))? = Some(tx);

        let handler = self.clone();

        tokio::task::spawn_local(async move {
            let controller = handler
                .controller_by_id(&id)
                .await
                .expect("GPU controller disappeared");

            tokio::select! {
                () = tokio::time::sleep(Duration::from_secs(apply_timer)) => {
                    info!("no confirmation received, reverting settings");

                    let mut config_guard = handler.config.write().await;
                    match config_guard.gpus_mut() {
                        Ok(gpus) => {
                            gpus.insert(id, previous_config.clone());
                        }
                        Err(err) => {
                            error!("could not revert config: {err}") ;
                        }
                    }

                    if let Err(err) = controller.apply_config(&previous_config).await {
                        error!("could not revert settings: {err:#}");
                    }
                }
                result = rx => {
                    match result {
                        Ok(ConfirmCommand::Confirm) => {
                            info!("saving updated config");

                            if let Err(err) = handler.config.read().await.save(&handler.config_last_saved) {
                                error!("{err:#}");
                            }
                        }
                        Ok(ConfirmCommand::Revert) | Err(_) => {
                            let mut config_guard = handler.config.write().await;
                            match config_guard.gpus_mut() {
                                Ok(gpus) => {
                                    gpus.insert(id, previous_config.clone());
                                }
                                Err(err) => {
                                    error!("could not revert config: {err}") ;
                                }
                            }

                            if let Err(err) = controller.apply_config(&previous_config).await {
                                error!("could not revert settings: {err:#}");
                            }
                        }
                    }
                }
            }

            match handler.confirm_config_tx.try_borrow_mut() {
                Ok(mut guard) => *guard = None,
                Err(err) => error!("{err}"),
            }
        });

        Ok(())
    }

    async fn controller_by_id(
        &self,
        id: &str,
    ) -> anyhow::Result<RwLockReadGuard<'_, dyn GpuController>> {
        let guard = self.gpu_controllers.read().await;
        RwLockReadGuard::try_map(guard, |controllers| controllers.get(id).map(Box::as_ref))
            .map_err(|_| anyhow!("Controller '{id}' not found"))
    }

    pub async fn list_devices(&'a self) -> Vec<DeviceListEntry> {
        let mut entries = Vec::new();

        let controllers = self.gpu_controllers.read().await;

        for (id, controller) in controllers.iter() {
            entries.push(DeviceListEntry {
                id: id.to_owned(),
                name: controller.friendly_name(),
                device_type: controller.device_type(),
            });
        }

        entries
    }

    pub async fn get_device_info(
        &'a self,
        id: &str,
        include_api_info: Option<bool>,
    ) -> anyhow::Result<DeviceInfo> {
        let controllers = self.gpu_controllers.read().await;
        let controller = controllers
            .get(id)
            .ok_or_else(|| anyhow!("Controller '{id}' not found"))?;

        let unique_vendor = controller_vendor_is_unique(controller, id, &controllers);
        let include_api_info = include_api_info.unwrap_or(true);

        Ok(controller.get_info(unique_vendor, include_api_info).await)
    }

    pub async fn get_device_api_info(&'a self, id: &str) -> anyhow::Result<DeviceApiInfo> {
        let controllers = self.gpu_controllers.read().await;
        let controller = controllers
            .get(id)
            .ok_or_else(|| anyhow!("Controller '{id}' not found"))?;

        let unique_vendor = controller_vendor_is_unique(controller, id, &controllers);

        Ok(controller.get_api_info(unique_vendor).await)
    }

    pub async fn get_gpu_stats(&'a self, id: &str) -> anyhow::Result<DeviceStats> {
        let config = self.config.read().await;
        let gpu_config = config.gpus()?.get(id);
        Ok(self.controller_by_id(id).await?.get_stats(gpu_config))
    }

    pub async fn get_clocks_info(&'a self, id: &str) -> anyhow::Result<ClocksInfo> {
        let config = self.config.read().await;
        let gpu_config = config.gpus()?.get(id);
        self.controller_by_id(id).await?.get_clocks_info(gpu_config)
    }

    #[cfg(feature = "display-info")]
    pub async fn get_displays_info(&'a self, id: &str) -> anyhow::Result<DisplaysInfo> {
        let controller = self.controller_by_id(id).await?;
        let common = controller.controller_info();

        let mut info = display::get_base_displays_info(&common.sysfs_path)?;
        if let Err(err) = controller.populate_displays_info(&mut info) {
            warn!("failed to populate displays info: {err:#}");
        }

        Ok(info)
    }

    #[cfg(not(feature = "display-info"))]
    #[expect(clippy::unused_async)]
    pub async fn get_displays_info(&'a self, _id: &str) -> anyhow::Result<DisplaysInfo> {
        Err(anyhow!("Daemon is compiled without display info support"))
    }

    pub async fn set_fan_control(&'a self, opts: FanOptions<'_>) -> anyhow::Result<u64> {
        let settings = {
            let mut config_guard = self.config.write().await;
            let gpu_config = config_guard
                .gpus_mut()?
                .entry(opts.id.to_owned())
                .or_default();

            match opts.mode {
                Some(mode) => match mode {
                    FanControlMode::Static => {
                        if matches!(opts.static_speed, Some(speed) if !(0.0..=1.0).contains(&speed))
                        {
                            return Err(anyhow!("static speed value out of range"));
                        }

                        if let Some(mut existing_settings) = gpu_config.fan_control_settings.clone()
                        {
                            existing_settings.mode = mode;
                            if let Some(static_speed) = opts.static_speed {
                                existing_settings.static_speed = Some(static_speed);
                            } else if existing_settings.static_speed.is_none() {
                                existing_settings.static_speed = Some(default_fan_static_speed());
                            }
                            Some(existing_settings)
                        } else {
                            Some(FanControlSettings {
                                mode,
                                static_speed: Some(
                                    opts.static_speed.unwrap_or_else(default_fan_static_speed),
                                ),
                                ..Default::default()
                            })
                        }
                    }
                    FanControlMode::Curve => {
                        if let Some(mut existing_settings) = gpu_config.fan_control_settings.clone()
                        {
                            existing_settings.mode = mode;
                            if let Some(change_threshold) = opts.change_threshold {
                                existing_settings.change_threshold = Some(change_threshold);
                            }
                            if let Some(spindown_delay) = opts.spindown_delay_ms {
                                existing_settings.spindown_delay_ms = Some(spindown_delay);
                            }

                            if let Some(raw_curve) = opts.curve {
                                let curve = FanCurve(raw_curve);
                                curve.validate()?;
                                existing_settings.curve = Some(curve);
                            } else if existing_settings.curve.is_none() {
                                existing_settings.curve = Some(FanCurve(default_fan_curve()));
                            }
                            Some(existing_settings)
                        } else {
                            let curve = FanCurve(opts.curve.unwrap_or_else(default_fan_curve));
                            curve.validate()?;
                            Some(FanControlSettings {
                                mode,
                                curve: Some(curve),
                                change_threshold: opts.change_threshold,
                                spindown_delay_ms: opts.spindown_delay_ms,
                                ..Default::default()
                            })
                        }
                    }
                },
                None => None,
            }
        };

        self.edit_gpu_config(opts.id.to_owned(), |config| {
            config.fan_control_enabled = opts.enabled;
            if let Some(settings) = settings {
                config.fan_control_settings = Some(settings);
            }
            config.pmfw_options = opts.pmfw;
        })
        .await
        .context("Failed to edit GPU config")
    }

    pub async fn reset_pmfw(&self, id: &str) -> anyhow::Result<u64> {
        info!("Resetting PMFW settings");
        self.controller_by_id(id).await?.reset_pmfw_settings();

        self.edit_gpu_config(id.to_owned(), |config| {
            config.pmfw_options = PmfwOptions::default();
        })
        .await
        .context("Failed to edit GPU config and reset pmfw")
    }

    pub async fn set_power_cap(&'a self, id: &str, maybe_cap: Option<f64>) -> anyhow::Result<u64> {
        self.edit_gpu_config(id.to_owned(), |gpu_config| {
            gpu_config.power_cap = maybe_cap;
        })
        .await
        .context("Failed to edit GPU config and set power cap")
    }

    pub async fn get_power_states(&self, id: &str) -> anyhow::Result<PowerStates> {
        let config = self.config.read().await;
        let gpu_config = config.gpus()?.get(id);

        let states = self
            .controller_by_id(id)
            .await?
            .get_power_states(gpu_config);
        Ok(states)
    }

    pub async fn set_performance_level(
        &self,
        id: &str,
        level: PerformanceLevel,
    ) -> anyhow::Result<u64> {
        self.edit_gpu_config(id.to_owned(), |gpu_config| {
            gpu_config.performance_level = Some(level);

            if level != PerformanceLevel::Manual {
                gpu_config.power_states.clear();
            }
        })
        .await
        .context("Failed to edit GPU config and set performance level")
    }

    pub async fn set_clocks_value(
        &self,
        id: &str,
        command: SetClocksCommand,
    ) -> anyhow::Result<u64> {
        if let ClockspeedType::Reset = command.r#type {
            self.controller_by_id(id).await?.reset_clocks()?;
        }

        self.edit_gpu_config(id.to_owned(), |gpu_config| {
            gpu_config
                .clocks_configuration
                .apply_clocks_command(&command);
        })
        .await
        .context("Failed to edit GPU config and set clocks value")
    }

    pub async fn batch_set_clocks_value(
        &self,
        id: &str,
        commands: Vec<SetClocksCommand>,
    ) -> anyhow::Result<u64> {
        self.edit_gpu_config(id.to_owned(), |gpu_config| {
            for command in commands {
                gpu_config
                    .clocks_configuration
                    .apply_clocks_command(&command);
            }
        })
        .await
        .context("Failed to edit GPU config and batch set clocks")
    }

    pub async fn get_power_profile_modes(
        &self,
        id: &str,
    ) -> anyhow::Result<PowerProfileModesTable> {
        let modes_table = self.controller_by_id(id).await?.get_power_profile_modes()?;
        Ok(modes_table)
    }

    pub async fn set_power_profile_mode(
        &self,
        id: &str,
        index: Option<u16>,
        custom_heuristics: Vec<Vec<Option<i32>>>,
    ) -> anyhow::Result<u64> {
        self.edit_gpu_config(id.to_owned(), |gpu_config| {
            gpu_config.power_profile_mode_index = index;
            gpu_config.custom_power_profile_mode_hueristics = custom_heuristics;
        })
        .await
        .context("Failed to edit GPU config and set power profile mode")
    }

    pub async fn set_enabled_power_states(
        &self,
        id: &str,
        kind: PowerLevelKind,
        enabled_states: Vec<u8>,
    ) -> anyhow::Result<u64> {
        self.edit_gpu_config(id.to_owned(), |gpu| {
            if enabled_states.is_empty() {
                gpu.power_states.shift_remove(&kind);
            } else {
                gpu.power_states.insert(kind, enabled_states);
            }
        })
        .await
        .context("Failed to edit GPU config and set enabled power states")
    }

    pub async fn vbios_dump(&self, id: &str) -> anyhow::Result<Vec<u8>> {
        self.controller_by_id(id).await?.vbios_dump()
    }

    pub async fn generate_snapshot(&self) -> anyhow::Result<String> {
        let datetime = jiff::ZonedDateTime::now().strftime("%Y%m%d-%H%M%S");
        let out_path = format!("/tmp/LACT-v{DAEMON_VERSION}-snapshot-{datetime}.tar.gz");

        let out_file = File::create_new(&out_path)
            .with_context(|| "Could not create output file at {out_path}")?;
        let out_writer = gzip::Encoder::new(BufWriter::new(out_file))
            .context("Could not create GZIP encoder")?;

        let mut archive = tar::Builder::new(out_writer);

        for path in SNAPSHOT_GLOBAL_PATHS {
            let path = Path::new(path);
            add_path_recursively(&mut archive, path, Path::new("/"))?;
        }

        let controllers = self.gpu_controllers.read().await;
        for controller in controllers.values() {
            let controller_path = &controller.controller_info().sysfs_path;

            add_path_recursively(&mut archive, controller_path, controller_path)?;

            let card_path = controller_path.parent().unwrap();
            let card_files = fs::read_dir(card_path)
                .context("Could not read device dir")?
                .flatten();
            for card_entry in card_files {
                if let Ok(metadata) = card_entry.metadata()
                    && metadata.is_file()
                {
                    let full_path = controller_path.join(card_entry.path());
                    add_path_to_archive(&mut archive, &full_path)?;
                }
            }

            let gt_path = card_path.join("gt");
            if gt_path.exists() {
                add_path_recursively(&mut archive, &gt_path, card_path)?;
            }

            let gpu_od_path = controller_path.join("gpu_od");
            if gpu_od_path.exists() {
                add_path_recursively(&mut archive, &gpu_od_path, controller_path)?;
            }
        }

        let service_journal_output =
            run_command("journalctl", &["--no-hostname", "-u", "lactd", "-b"]).await;

        match service_journal_output {
            Ok(output) => {
                if !output.status.success() {
                    warn!("service log output has status code {}", output.status);
                }
                let mut header = tar::Header::new_gnu();
                header.set_size(output.stdout.len().try_into().unwrap());
                header.set_mode(0o755);
                header.set_cksum();

                archive
                    .append_data(&mut header, "lactd.log", Cursor::new(output.stdout))
                    .context("Could not write data to archive")?;
            }
            Err(err) => warn!("could not read service log: {err:#}"),
        }

        let system_info = system::info()
            .await
            .ok()
            .map(|info| serde_json::to_value(info).unwrap());

        let info = json!({
            "system_info": system_info,
            "devices": self.generate_snapshot_device_info().await,
        });
        let info_data = serde_json::to_vec_pretty(&info).unwrap();

        let mut info_header = tar::Header::new_gnu();
        info_header.set_size(info_data.len().try_into().unwrap());
        info_header.set_mode(0o755);
        info_header.set_cksum();

        archive.append_data(&mut info_header, "info.json", Cursor::new(info_data))?;

        if let Ok(clinfo_output) = Command::new("clinfo").arg("--json").output().await {
            let mut clinfo_header = tar::Header::new_gnu();
            clinfo_header.set_size(clinfo_output.stdout.len().try_into().unwrap());
            clinfo_header.set_mode(0o755);
            clinfo_header.set_cksum();

            archive.append_data(
                &mut clinfo_header,
                "clinfo.json",
                Cursor::new(clinfo_output.stdout),
            )?;
        }

        let mut writer = archive.into_inner().context("Could not finish archive")?;
        writer.flush().context("Could not flush output file")?;

        writer
            .finish()
            .into_result()
            .context("Could not finish GZIP archive")?
            .into_inner()?
            .set_permissions(Permissions::from_mode(0o775))
            .context("Could not set permissions on output file")?;

        Ok(out_path)
    }

    pub(crate) async fn generate_snapshot_device_info(
        &self,
    ) -> BTreeMap<String, SnapshotDeviceInfo> {
        let controllers = self.gpu_controllers.read().await;
        let config = self.config.read().await;

        let mut map = BTreeMap::new();

        for (id, controller) in controllers.iter() {
            let gpu_config = config.gpus().ok().and_then(|gpus| gpus.get(id));

            let unique_vendor = controller_vendor_is_unique(controller, id, &controllers);

            let data = SnapshotDeviceInfo {
                pci_info: controller.controller_info().pci_info.clone(),
                info: controller.get_info(unique_vendor, true).await,
                stats: controller.get_stats(gpu_config),
                clocks_info: controller.get_clocks_info(gpu_config).ok(),
                power_profile_modes: controller.get_power_profile_modes().ok(),
                power_states: controller.get_power_states(gpu_config),
            };

            map.insert(id.clone(), data);
        }

        map
    }

    pub async fn list_profiles(&self, include_state: bool) -> ProfilesInfo {
        let watcher_state = if include_state {
            self.profile_watcher_state.borrow().as_ref().cloned()
        } else {
            None
        };

        let config = self.config.read().await;
        ProfilesInfo {
            profiles: config
                .profiles
                .iter()
                .map(|(name, profile)| (name.to_string(), profile.rule.clone()))
                .collect(),
            profile_hooks: config
                .profiles
                .iter()
                .map(|(name, profile)| (name.to_string(), profile.hooks.clone()))
                .collect(),
            current_profile: config.current_profile.as_ref().map(Rc::to_string),
            auto_switch: config.auto_switch_profiles,
            watcher_state,
        }
    }

    pub async fn get_profile(&self, name: Option<Rc<str>>) -> anyhow::Result<Option<Profile>> {
        let config = self.config.read().await;

        let profile = match name {
            Some(profile) => config.profiles.get(&profile).cloned(),
            None => Some(config.default_profile()),
        };
        Ok(profile)
    }

    pub async fn set_profile(
        &self,
        name: Option<Rc<str>>,
        auto_switch: bool,
    ) -> anyhow::Result<()> {
        if !self.profile_holds.borrow().is_empty() {
            bail!("Cannot change profile while a hold is active");
        }
        if auto_switch {
            self.start_profile_watcher().await;
        } else {
            self.stop_profile_watcher().await;
            self.set_current_profile(name).await?;
        }

        let mut config = self.config.write().await;
        config.auto_switch_profiles = auto_switch;
        config.save(&self.config_last_saved)?;

        Ok(())
    }

    pub(super) async fn set_current_profile(&self, name: Option<Rc<str>>) -> anyhow::Result<()> {
        let mut activation_hook = None;
        let mut deactivation_hook = None;
        {
            let config = self.config.read().await;
            // Make sure the profile exists
            if let Some(name) = &name {
                let new_profile = config.profile(name)?;
                activation_hook.clone_from(&new_profile.hooks.activated);
            }

            if let Some(old_profile) = &config.current_profile
                && let Some(old_profile) = config.profiles.get(old_profile)
            {
                deactivation_hook.clone_from(&old_profile.hooks.deactivated);
            }
        }

        self.cleanup_controllers().await;
        self.config.write().await.current_profile = name;

        self.apply_current_config().await?;

        if let Some(deactivated) = &deactivation_hook {
            run_hook_command(deactivated).await?;
        }
        if let Some(activated) = &activation_hook {
            run_hook_command(activated).await?;
        }

        Ok(())
    }

    pub async fn create_profile(
        &self,
        name: String,
        base: ProfileBase,
        ctx: &ClientContext,
    ) -> anyhow::Result<()> {
        {
            let mut config = self.config.write().await;
            if config.profiles.contains_key(name.as_str()) {
                bail!("Profile {name} already exists");
            }

            let profile = match base {
                ProfileBase::Empty => Profile::default(),
                ProfileBase::Default => config.default_profile(),
                ProfileBase::Profile(name) => config.profile(&name)?.clone(),
                ProfileBase::Provided(profile) => {
                    if !profile.hooks.is_empty() {
                        self.check_auth(
                            polkit::actions::PROFILE_HOOK,
                            "User was not authorized to set profile rule hooks",
                            ctx,
                        )
                        .await?;
                    }

                    profile
                }
            };
            config.profiles.insert(name.into(), profile);
            config.save(&self.config_last_saved)?;
        }

        let tx = self.profile_watcher_tx.borrow().clone();
        if let Some(tx) = tx {
            let _ = tx.send(ProfileWatcherCommand::Update).await;
        }

        Ok(())
    }

    pub async fn delete_profile(&self, name: String) -> anyhow::Result<()> {
        if self
            .profile_holds
            .borrow()
            .iter()
            .any(|(_, n, _)| n.as_ref() == name.as_str())
        {
            bail!("Cannot delete profile '{name}' while it is held");
        }
        if self.config.read().await.current_profile.as_deref() == Some(&name) {
            self.set_current_profile(None).await?;
        }
        self.config
            .write()
            .await
            .profiles
            .shift_remove(name.as_str());

        self.config.write().await.save(&self.config_last_saved)?;

        let tx = self.profile_watcher_tx.borrow().clone();
        if let Some(tx) = tx {
            let _ = tx.send(ProfileWatcherCommand::Update).await;
        }

        Ok(())
    }

    pub async fn move_profile(&self, name: &str, new_position: usize) -> anyhow::Result<()> {
        {
            let mut config = self.config.write().await;

            let current_index = config
                .profiles
                .get_index_of(name)
                .with_context(|| format!("Profile {name} not found"))?;

            if new_position >= config.profiles.len() {
                bail!("Provided index is out of bounds");
            }

            config.profiles.move_index(current_index, new_position);
            config.save(&self.config_last_saved)?;
        }

        let tx = self.profile_watcher_tx.borrow().clone();
        if let Some(tx) = tx {
            let _ = tx.send(ProfileWatcherCommand::Update).await;
        }

        Ok(())
    }

    pub async fn rename_profile(&self, name: &str, new_name: String) -> anyhow::Result<()> {
        if self
            .profile_holds
            .borrow()
            .iter()
            .any(|(_, n, _)| n.as_ref() == name)
        {
            bail!("Cannot rename profile '{name}' while it is held");
        }

        {
            let mut config = self.config.write().await;

            if config.profiles.contains_key(new_name.as_str()) {
                bail!("Profile {new_name} already exists");
            }

            let (index, _, profile) = config
                .profiles
                .shift_remove_full(name)
                .with_context(|| format!("Profile {name} not found"))?;

            let new_name = Rc::<str>::from(new_name);
            config
                .profiles
                .shift_insert(index, new_name.clone(), profile);

            if config.current_profile.as_deref() == Some(name) {
                config.current_profile = Some(new_name);
            }

            config.save(&self.config_last_saved)?;
        }

        let tx = self.profile_watcher_tx.borrow().clone();
        if let Some(tx) = tx {
            let _ = tx.send(ProfileWatcherCommand::Update).await;
        }

        Ok(())
    }

    pub async fn set_profile_rule(
        &self,
        name: &str,
        rule: Option<ProfileRule>,
        hooks: ProfileHooks,
        ctx: &ClientContext,
    ) -> anyhow::Result<()> {
        if !hooks.is_empty() {
            self.check_auth(
                polkit::actions::PROFILE_HOOK,
                "User was not authorized to set profile rule hooks",
                ctx,
            )
            .await?;
        }

        {
            let mut config = self.config.write().await;
            let profile = config
                .profiles
                .get_mut(name)
                .with_context(|| format!("Profile {name} not found"))?;

            profile.rule = rule;
            profile.hooks = hooks;

            config.save(&self.config_last_saved)?;
        }

        let tx = self.profile_watcher_tx.borrow().clone();
        if let Some(tx) = tx {
            let _ = tx.send(ProfileWatcherCommand::Update).await;
        }

        Ok(())
    }

    pub async fn process_list(&self, id: &str) -> anyhow::Result<ProcessList> {
        self.controller_by_id(id).await?.process_list()
    }

    pub async fn get_gpu_config(&self, id: &str) -> anyhow::Result<Option<GpuConfig>> {
        let config = self.config.read().await;
        Ok(config.gpus()?.get(id).cloned())
    }

    pub async fn set_gpu_config(&self, id: &str, new_config: GpuConfig) -> anyhow::Result<u64> {
        self.edit_gpu_config(id.to_owned(), |config| *config = new_config)
            .await
    }

    pub fn evaluate_profile_rule(&self, rule: &ProfileRule) -> anyhow::Result<bool> {
        let profile_watcher_state_guard = self.profile_watcher_state.borrow();
        match profile_watcher_state_guard.as_ref() {
            Some(state) => Ok(profiles::profile_rule_matches(state, rule)),
            None => Err(anyhow!(
                "Automatic profile switching is not currently active"
            )),
        }
    }

    pub async fn detach_gpu(&self, gpu_id: &str) -> anyhow::Result<()> {
        let _ = self.controller_by_id(gpu_id).await?;

        self.ignored_gpu_ids.write().await.push(gpu_id.to_owned());
        self.reload_gpus().await;

        Ok(())
    }

    pub async fn reattach_gpu(&self, gpu_id: &str) -> anyhow::Result<()> {
        self.ignored_gpu_ids.write().await.retain(|id| id != gpu_id);
        self.reload_gpus().await;

        let _ = self.controller_by_id(gpu_id).await?;

        Ok(())
    }

    pub fn confirm_pending_config(&self, command: ConfirmCommand) -> anyhow::Result<()> {
        if let Some(tx) = self
            .confirm_config_tx
            .try_borrow_mut()
            .map_err(|err| anyhow!("{err}"))?
            .take()
        {
            tx.send(command)
                .map_err(|_| anyhow!("Could not confirm config"))
        } else {
            Err(anyhow!("No pending config changes"))
        }
    }

    pub async fn hold_profile(
        &self,
        name: String,
        disconnect_notify: std::sync::Arc<tokio::sync::Notify>,
    ) -> anyhow::Result<u64> {
        {
            let config = self.config.read().await;
            config.profile(&name)?;
        }

        // On the first hold, snapshot the current state and stop the watcher.
        if self.profile_holds.borrow().is_empty() {
            let (snapshot_profile, snapshot_auto_switch) = {
                let config = self.config.read().await;
                (config.current_profile.clone(), config.auto_switch_profiles)
            };
            self.config.write().await.auto_switch_profiles = false;
            self.stop_profile_watcher().await;
            *self.profile_hold_snapshot.borrow_mut() =
                Some((snapshot_profile, snapshot_auto_switch));
        }

        let name_rc: Rc<str> = Rc::from(name.as_str());

        let cookie = self.next_hold_cookie.get();
        self.next_hold_cookie.set(cookie + 1);

        let (release_tx, mut release_rx) = mpsc::channel::<()>(1);
        self.profile_holds
            .borrow_mut()
            .push((cookie, name_rc.clone(), release_tx));

        if let Err(err) = self.set_current_profile(Some(name_rc)).await {
            self.profile_holds
                .borrow_mut()
                .retain(|(c, _, _)| *c != cookie);
            if self.profile_holds.borrow().is_empty() {
                self.profile_hold_snapshot.borrow_mut().take();
            }
            return Err(err);
        }

        info!("profile hold {cookie} acquired for profile '{name}'");

        let handler = self.clone();
        tokio::task::spawn_local(async move {
            tokio::select! {
                () = disconnect_notify.notified() => {
                    debug!("connection for profile hold {cookie} dropped, auto-releasing");
                }
                _ = release_rx.recv() => {
                    return;
                }
            }
            if let Err(err) = handler.release_profile(cookie).await {
                error!("could not auto-release profile hold {cookie}: {err:#}");
            }
        });

        Ok(cookie)
    }

    pub async fn release_profile(&self, cookie: u64) -> anyhow::Result<()> {
        let (idx, was_top) = {
            let holds = self.profile_holds.borrow();
            match holds.iter().rposition(|(c, _, _)| *c == cookie) {
                Some(idx) => (idx, idx == holds.len() - 1),
                None => bail!("Unknown profile hold cookie {cookie}"),
            }
        };

        let (_, _, release_tx) = self.profile_holds.borrow_mut().remove(idx);
        let _ = release_tx.send(()).await;

        info!("releasing profile hold {cookie}");

        if self.profile_holds.borrow().is_empty() {
            // Last hold released, restore the previous state.
            let (profile, auto_switch) = self
                .profile_hold_snapshot
                .borrow_mut()
                .take()
                .expect("snapshot missing while holds were active");

            self.set_current_profile(profile).await?;

            if auto_switch {
                self.start_profile_watcher().await;
            }

            let mut config = self.config.write().await;
            config.auto_switch_profiles = auto_switch;
            config.save(&self.config_last_saved)?;
        } else if was_top {
            // Active hold released, activate the hold beneath it.
            let target = self
                .profile_holds
                .borrow()
                .last()
                .map(|(_, name, _)| name.clone())
                .unwrap();
            self.set_current_profile(Some(target)).await?;
        }

        Ok(())
    }

    pub async fn reset_config(&self) {
        self.cleanup().await;

        let mut config = self.config.write().await;
        config.clear();

        if let Err(err) = config.save(&self.config_last_saved) {
            error!("could not save config: {err:#}");
        }
    }

    pub async fn cleanup(&self) {
        if let Err(err) = timeout(PROFILE_WATCHER_EXIT_TIMEOUT, self.stop_profile_watcher()).await {
            error!("profile watcher cleanup timed out after {err}");
        }

        self.cleanup_controllers().await;
    }

    async fn cleanup_controllers(&self) {
        let disable_clocks_cleanup = self.config.read().await.daemon.disable_clocks_cleanup;

        let controllers = self.gpu_controllers.read().await;
        for (id, controller) in controllers.iter() {
            if !disable_clocks_cleanup {
                debug!("resetting clocks table");
                if let Err(err) = controller.reset_clocks() {
                    error!("could not reset the clocks table: {err}");
                }
            }

            controller.reset_pmfw_settings();

            if let Err(err) = controller.apply_config(&GpuConfig::default()).await {
                error!("Could not reset settings for controller {id}: {err:#}");
            }

            controller.cleanup().await;
        }
    }

    async fn check_auth(
        &self,
        action: &str,
        error_msg: &str,
        ctx: &ClientContext,
    ) -> anyhow::Result<()> {
        let polkit = self
            .polkit_wrapper
            .as_ref()
            .context("Polkit not available, cannot ask for authorization")?;

        let uid = ctx.uid.context("No client UID available")?;
        let pid = ctx.pid.context("No client PID available")?;

        let subject = match &ctx.pid_fd {
            Some(pid_fd) if polkit.supports_pidfd() => {
                policykit1::Subject::new_for_owner(pid_fd, uid)?
            }
            _ => policykit1::Subject::new_for_pid(pid, None, Some(uid))?,
        };

        let result = polkit
            .proxy
            .check_authorization(
                &subject,
                action,
                &HashMap::new(),
                policykit1::CheckAuthorizationFlags::ALLOW_USER_INTERACTION,
                "",
            )
            .await
            .context("Authorization could not be granted")?;

        if result.is_authorized {
            Ok(())
        } else {
            bail!("{error_msg}");
        }
    }
}

#[derive(Serialize)]
#[cfg_attr(feature = "mock", derive(serde::Deserialize))]
pub(crate) struct SnapshotDeviceInfo {
    pub pci_info: GpuPciInfo,
    pub info: DeviceInfo,
    pub stats: DeviceStats,
    #[serde(default)]
    pub clocks_info: Option<ClocksInfo>,
    pub power_profile_modes: Option<PowerProfileModesTable>,
    pub power_states: PowerStates,
}

async fn apply_config_to_controllers(
    controllers: &BTreeMap<String, Box<dyn GpuController>>,
    config: &Config,
) -> anyhow::Result<()> {
    let gpus = config.gpus()?;
    for (id, gpu_config) in gpus {
        if let Some(controller) = controllers.get(id) {
            debug!("applying config {gpu_config:#?} to controller {id}");
            if let Err(err) = controller.apply_config(gpu_config).await {
                error!("could not apply existing config for gpu {id}: {err:#}");
            }
        } else {
            warn!("could not find GPU with id {id} defined in configuration");
        }
    }

    Ok(())
}

#[cfg(all(test, not(miri)))]
pub(crate) fn read_pci_db() -> Database {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/snapshots/pci.ids");
    Database::read_from_file(&path).unwrap()
}

#[cfg(all(test, miri))]
pub(crate) fn read_pci_db() -> Database {
    let bytes = include_bytes!("../../../tests/snapshots/pci.ids");
    Database::parse_db(std::io::Cursor::new(bytes)).unwrap()
}

#[cfg(not(test))]
pub(crate) fn read_pci_db() -> Database {
    let result = if let Some(db_path) = env::var("LACT_PCI_DB_PATH")
        .ok()
        .filter(|value| !value.is_empty())
    {
        Database::read_from_file(db_path)
    } else {
        Database::read()
    };
    result.unwrap_or_else(|err| {
        warn!("could not read PCI ID database: {err}, device information will be limited");
        Database {
            vendors: HashMap::new(),
            classes: HashMap::new(),
        }
    })
}

pub(crate) static AMD_DRM: LazyLock<Option<LibDrmAmdgpu>> = LazyLock::new(|| {
    // SAFETY: We use global LazyLock to make sure it's safe.
    #[allow(unused_unsafe)]
    // Loading of shared libaries is unsafe
    // https://github.com/Umio-Yasuno/libdrm-amdgpu-sys-rs/issues/12
    // https://docs.rs/libloading/0.8.8/libloading/struct.Library.html#method.new
    match unsafe { LibDrmAmdgpu::new() } {
        Ok(drm) => {
            info!("AMDGPU DRM initialized");
            Some(drm)
        }
        Err(err) => {
            error!("failed to initialize AMDGPU DRM: {err}, some functionality will be missing");
            None
        }
    }
});

pub(crate) static INTEL_DRM: LazyLock<Option<IntelDrm>> = LazyLock::new(|| {
    // SAFETY: We use global LazyLock to make sure it's safe.
    match unsafe { IntelDrm::new("libdrm_intel.so.1") } {
        Ok(drm) => {
            info!("Intel DRM initialized");
            Some(drm)
        }
        Err(err) => {
            error!("failed to initialize Intel DRM: {err}");
            None
        }
    }
});

/// `sysfs_only` disables initialization of any external data sources, such as libdrm and nvml
fn load_controllers(
    base_path: &Path,
    pci_db: &Database,
    detached_ids: &[String],
    config: &Config,
) -> anyhow::Result<BTreeMap<String, DynGpuController>> {
    let mut controllers = BTreeMap::new();

    for entry in base_path
        .read_dir()
        .map_err(|error| anyhow!("Failed to read sysfs: {error}"))?
    {
        let entry = entry?;

        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| anyhow!("non-utf path"))?;
        if name.starts_with("card") && !name.contains('-') {
            trace!("trying gpu controller at {:?}", entry.path());
            let device_path = entry.path().join("device");

            let info = match build_controller_info(device_path.clone(), pci_db) {
                Ok(info) => info,
                Err(err) => {
                    error!(
                        "could not read GPU info at '{}': {err:#}",
                        device_path.display()
                    );
                    continue;
                }
            };
            let id = info.build_id();

            if detached_ids.contains(&id) {
                info!("skipping GPU '{id}', as it is currently detached");
                continue;
            }

            match init_controller(info, config) {
                Ok(controller) => {
                    let info = controller.controller_info();

                    info!(
                        "initialized {} controller for GPU {id} at '{}' ({})",
                        controller.controller_type(),
                        info.sysfs_path.display(),
                        info.pci_info
                            .device_pci_info
                            .model
                            .as_deref()
                            .unwrap_or("<Unknown>"),
                    );

                    controllers.insert(id, controller);
                }
                Err(err) => {
                    error!(
                        "could not initialize GPU controller at '{}': {err:#}",
                        device_path.display()
                    );
                }
            }
        }
    }

    Ok(controllers)
}

fn add_path_recursively(
    archive: &mut tar::Builder<impl Write>,
    entry_path: &Path,
    prefix: &Path,
) -> anyhow::Result<()> {
    if let Ok(entries) = fs::read_dir(entry_path) {
        for entry in entries.flatten() {
            if entry.file_name().to_str().is_some_and(|name| {
                SNAPSHOT_EXCLUDED_FILENAME_PREFIXES
                    .iter()
                    .any(|prefix| name.starts_with(prefix))
            }) {
                debug!("skipping path '{}'", entry.path().display());
                continue;
            }

            match entry.metadata() {
                Ok(metadata) => {
                    // Skip symlinks
                    if metadata.is_symlink() {
                        continue;
                    }

                    let full_path = prefix.join(entry.path());
                    if metadata.is_file() {
                        add_path_to_archive(archive, &full_path)?;
                    } else if metadata.is_dir() {
                        add_path_recursively(archive, &full_path, prefix)?;
                    }
                }
                Err(err) => {
                    warn!(
                        "could not include file '{}' in snapshot: {err}",
                        entry.path().display()
                    );
                }
            }
        }
    } else if let Ok(metadata) = fs::metadata(entry_path)
        && metadata.is_file()
    {
        let full_path = prefix.join(entry_path);
        add_path_to_archive(archive, &full_path)?;
    }

    Ok(())
}

fn add_path_to_archive(
    archive: &mut tar::Builder<impl Write>,
    full_path: &Path,
) -> anyhow::Result<()> {
    let archive_path = full_path
        .strip_prefix("/")
        .context("Path should always start at root")?;

    if let Ok(metadata) = std::fs::metadata(full_path) {
        debug!("adding {full_path:?} to snapshot");
        match std::fs::read(full_path) {
            Ok(data) => {
                let mut header = tar::Header::new_gnu();
                header.set_size(data.len().try_into().unwrap());
                header.set_mode(metadata.mode());
                header.set_uid(metadata.uid().into());
                header.set_gid(metadata.gid().into());
                header.set_cksum();

                archive
                    .append_data(&mut header, archive_path, Cursor::new(data))
                    .context("Could not write data to archive")?;
            }
            Err(err) => {
                warn!("file {full_path:?} exists, but could not be added to snapshot: {err}");
            }
        }
    } else {
        trace!("{full_path:?} does not exist, not adding to snapshot");
    }
    Ok(())
}

fn drm_base_path() -> PathBuf {
    match env::var("_LACT_DRM_SYSFS_PATH") {
        Ok(custom_path) => PathBuf::from(custom_path),
        Err(_) => PathBuf::from("/sys/class/drm"),
    }
}

async fn run_hook_command(command: &str) -> anyhow::Result<()> {
    let output = Command::new("sh").arg("-c").arg(command).output().await?;

    if !output.status.success() {
        let mut error_text = String::new();
        error_text.push_str(&String::from_utf8_lossy(&output.stdout));
        error_text.push(' ');
        error_text.push_str(&String::from_utf8_lossy(&output.stderr));

        warn!(
            "command hook exited with status {}: {error_text}",
            output.status
        );
    }

    Ok(())
}

fn controller_vendor_is_unique(
    controller: &DynGpuController,
    id: &str,
    controllers: &BTreeMap<String, DynGpuController>,
) -> bool {
    let vendor_id = &controller
        .controller_info()
        .pci_info
        .device_pci_info
        .vendor_id;

    !controllers.iter().any(|(other_id, controller)| {
        other_id != id
            && controller
                .controller_info()
                .pci_info
                .device_pci_info
                .vendor_id
                == *vendor_id
    })
}

async fn handle_reload_events(handler: Handler, mut rx: mpsc::Receiver<Duration>) {
    // Reload events often come in quick succession (usually from DRM devices initializing),
    // this accumulation avoids unnecessarily reloading multiple times in such cases.
    while let Some(interval) = rx.recv().await {
        let timeout = sleep(interval);
        tokio::pin!(timeout);

        loop {
            select! {
                () = &mut timeout => {
                    break
                },
                Some(new_interval) = rx.recv() => {
                    let new_deadline = tokio::time::Instant::now() + new_interval;
                    if new_deadline > timeout.deadline() {
                        debug!("got another reload event in shrot interval, delaying reload");
                        timeout.as_mut().reset(new_deadline);
                    }
                }
            }
        }

        info!("got reload event, reloading GPUs");
        handler.reload_gpus().await;
    }
}
