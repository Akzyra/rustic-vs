use crate::core::client_settings::ClientFile;
use crate::core::mods::{Mod, load_mods};
use crate::core::utils::get_folder_size;
use filenamify::filenamify;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::{
    ffi::{OsStr, OsString},
    path::Path,
};
use thiserror::Error;

pub const DIR_NAME: &str = "instances";
const CONFIG_NAME: &str = "instance.json5";
/// unreadable config, moved aside so the user can recover it
pub const BROKEN_CONFIG_NAME: &str = "instance.broken.json5";
const MODS_DIR_NAME: &str = "Mods";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Instance {
    #[serde(skip)]
    pub id: String,

    /// empty when missing, replaced by the id on load
    #[serde(default)]
    pub name: String,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_id: Option<String>,

    // runtime values
    #[serde(skip)]
    pub path: PathBuf,
    #[serde(skip)]
    pub size: Option<String>,
    /// [`BROKEN_CONFIG_NAME`] exists, the config was reset
    #[serde(skip)]
    pub has_broken_config: bool,
    /// the game's settings, reloaded when the game exits
    #[serde(skip)]
    pub client: ClientFile,
    #[serde(skip)]
    pub mods: Vec<Mod>,
}

pub type Instances = IndexMap<String, Instance>;

#[derive(Error, Debug)]
pub enum InstanceError {
    #[error("Instance path not a directory")]
    NotDir(),

    #[error("Instance path has bad name: {0:?}")]
    BadDirName(OsString),

    #[error("Failed to create instance dir: {0}")]
    CreateDir(#[source] std::io::Error),

    #[error("Failed to serialize instance config: {0}")]
    Serialize(#[source] json5::Error),

    #[error("Failed to write instance config: {0}")]
    WriteConfig(#[source] std::io::Error),
}

impl Instance {
    pub fn create(cwd: &Path, name: String, install_id: Option<String>) -> Self {
        let id = filenamify(&name);
        Self {
            path: cwd.join(DIR_NAME).join(&id),
            id,
            name,
            install_id,
            size: None,
            has_broken_config: false,
            client: ClientFile::Missing,
            mods: Vec::new(),
        }
    }

    pub fn save(&self) -> Result<(), InstanceError> {
        std::fs::create_dir_all(&self.path).map_err(InstanceError::CreateDir)?;

        let config_path = self.path.join(CONFIG_NAME);
        let json = json5::to_string(self).map_err(InstanceError::Serialize)?;
        std::fs::write(&config_path, json).map_err(InstanceError::WriteConfig)?;
        Ok(())
    }

    pub fn load_from_dir(cwd: &Path, dir_name: &OsStr) -> Result<Instance, InstanceError> {
        let dir_path = cwd.join(DIR_NAME).join(dir_name);

        // must be a directory...
        if !dir_path.is_dir() {
            return Err(InstanceError::NotDir());
        }
        // with an UTF name
        let Some(dir_name_str) = dir_name.to_str() else {
            return Err(InstanceError::BadDirName(dir_name.to_os_string()));
        };

        let id = dir_name_str.to_string();

        // parse config, missing fields use their defaults
        let config_path = dir_path.join(CONFIG_NAME);
        let broken_path = dir_path.join(BROKEN_CONFIG_NAME);
        let parsed = match std::fs::read_to_string(&config_path) {
            Ok(json) => json5::from_str::<Instance>(&json)
                .inspect_err(|e| {
                    log::warn!("failed parsing `{id}`: {e}");
                    // keep the file for manual recovery, replaces an older broken file
                    if let Err(e) = std::fs::rename(&config_path, &broken_path) {
                        log::error!("moving broken config of `{id}` failed: {e}");
                    }
                })
                .ok(),
            Err(_) => {
                log::warn!("missing config `{id}`");
                None
            }
        };

        // fallback: defaults, written on the next save
        let mut instance = parsed.unwrap_or_else(|| Instance {
            id: String::new(),
            name: String::new(),
            install_id: None,
            path: PathBuf::new(),
            size: None,
            has_broken_config: false,
            client: ClientFile::Missing,
            mods: Vec::new(),
        });
        if instance.name.trim().is_empty() {
            instance.name.clone_from(&id);
        }
        instance.id = id;
        instance.size = get_folder_size(&dir_path);
        instance.has_broken_config = broken_path.exists();
        instance.client = ClientFile::load(&dir_path);
        instance.path = dir_path;
        instance.reload_mods();
        Ok(instance)
    }

    pub fn reload(&mut self) {
        self.size = get_folder_size(&self.path);
        self.reload_mods();
    }

    pub fn reload_mods(&mut self) {
        self.mods = load_mods(&self.mods_path())
            .inspect_err(|e| log::warn!("reading mods of `{}` failed: {e}", self.id))
            .unwrap_or_default();
    }

    pub fn mods_path(&self) -> PathBuf {
        self.path.join(MODS_DIR_NAME)
    }
}

pub fn load_instances(cwd: &Path) -> Instances {
    let instance_dir = cwd.join(DIR_NAME);
    if let Err(e) = std::fs::create_dir_all(&instance_dir) {
        log::warn!("failed to ensure dir: {}", e);
        return IndexMap::new();
    }

    match instance_dir.read_dir() {
        Ok(read_dir) => {
            let instances: Instances = read_dir
                .flatten()
                .filter(|e| e.file_type().map(|ft| ft.is_dir()).unwrap_or(false))
                .map(|e| e.file_name())
                .flat_map(|dir_name| match Instance::load_from_dir(cwd, &dir_name) {
                    Ok(instance) => {
                        log::debug!("loaded `{}`: {}", instance.id, instance.name);
                        Some((instance.id.clone(), instance))
                    }
                    Err(e) => {
                        log::error!("loading `{}` failed: {}", dir_name.display(), e);
                        None
                    }
                })
                .collect();
            log::info!("loaded {} instances", instances.len());
            instances
        }
        Err(e) => {
            log::error!("failed reading dir: {}", e);
            IndexMap::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn saved_instance_loads_back() -> TestResult {
        let cwd = tempfile::tempdir()?;
        let instance = Instance::create(cwd.path(), "My: World".to_string(), Some("1.21".into()));
        instance.save()?;
        let loaded = Instance::load_from_dir(cwd.path(), OsStr::new(&instance.id))?;
        assert_eq!(loaded.name, "My: World");
        assert_eq!(loaded.install_id.as_deref(), Some("1.21"));
        assert_eq!(loaded.path, instance.path);
        assert!(!loaded.has_broken_config);
        Ok(())
    }

    #[test]
    fn broken_config_kept_and_name_from_id() -> TestResult {
        let cwd = tempfile::tempdir()?;
        let path = cwd.path().join(DIR_NAME).join("world");
        fs::create_dir_all(&path)?;
        fs::write(path.join(CONFIG_NAME), "{ name: ")?;
        let loaded = Instance::load_from_dir(cwd.path(), OsStr::new("world"))?;
        assert_eq!(loaded.name, "world");
        assert!(loaded.has_broken_config);
        assert!(!path.join(CONFIG_NAME).exists());
        assert_eq!(
            fs::read_to_string(path.join(BROKEN_CONFIG_NAME))?,
            "{ name: "
        );
        Ok(())
    }
}
