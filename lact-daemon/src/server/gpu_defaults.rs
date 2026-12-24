use crate::{server::gpu_controller::DynGpuController, socket::get_socket_path};
use anyhow::Context;
use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;
use std::{collections::BTreeMap, fs, path::PathBuf};
use tracing::error;

const FILE_NAME: &str = "lactd-defaults.json";

#[skip_serializing_none]
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct GpuDefaults {
    pub power_cap: Option<f64>,
    pub target_temp: Option<u32>,
}

/// Default values of settings which cannot be queried from the driver once they are changed.
///
/// Stored in the runtime directory, so that they survive a daemon crash or restart,
/// but get recorded again after a reboot, when the GPU settings are reset as well.
#[derive(Default)]
pub struct RecordedDefaults(BTreeMap<String, GpuDefaults>);

impl RecordedDefaults {
    pub fn load() -> anyhow::Result<Self> {
        let path = get_path();
        if cfg!(test) || !path.exists() {
            return Ok(Self::default());
        }

        let contents = fs::read_to_string(path).context("Could not read file")?;
        serde_json::from_str(&contents)
            .map(Self)
            .context("Could not deserialize contents")
    }

    /// Restores previously recorded defaults, and records them for GPUs that were not seen before.
    /// Must be called before any settings are applied to the controllers.
    pub fn sync(&mut self, controllers: &mut BTreeMap<String, DynGpuController>) {
        let previous_len = self.0.len();

        for (id, controller) in controllers {
            if let Some(defaults) = self.0.get(id) {
                controller.restore_defaults(defaults);
            } else if let Some(defaults) = controller.defaults() {
                self.0.insert(id.clone(), defaults);
            }
        }

        if self.0.len() != previous_len
            && !cfg!(test)
            && let Err(err) = self.save()
        {
            error!("could not save recorded GPU defaults: {err:#}");
        }
    }

    fn save(&self) -> anyhow::Result<()> {
        fs::write(get_path(), serde_json::to_string(&self.0)?).context("Could not write file")
    }
}

fn get_path() -> PathBuf {
    get_socket_path().with_file_name(FILE_NAME)
}
