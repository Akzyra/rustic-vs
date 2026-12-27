use log::LevelFilter;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use thiserror::Error;

const CONFIG_NAME: &str = "rustic.json5";
pub const DEFAULT_LOG_LEVEL: LevelFilter = LevelFilter::Info;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Theme {
    Light,
    Dark,
}

pub const THEMES: &[Theme] = &[Theme::Light, Theme::Dark];

/// App settings, `U` holds frontend specific data stored in the same file.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(bound(deserialize = "U: Deserialize<'de> + Default"))]
pub struct Settings<U = ()> {
    pub theme: Theme,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_instance: Option<String>,

    /// max level written to the log, for this crate only
    #[serde(default = "default_log_level")]
    pub log_level: LevelFilter,

    #[serde(default)]
    pub ui: U,

    #[serde(skip)]
    pub cwd: PathBuf,
}
#[derive(Error, Debug)]
pub enum SettingsError {
    #[error("writing settings failed: {0}")]
    Io(#[from] io::Error),

    #[error("serializing settings failed: {0}")]
    Serialize(#[from] json5::Error),
}

impl<U: Serialize> Settings<U> {
    pub fn save(&self) -> Result<(), SettingsError> {
        let json = json5::to_string(&self)?;
        std::fs::write(self.cwd.join(CONFIG_NAME), json)?;
        Ok(())
    }
}
fn default_log_level() -> LevelFilter {
    DEFAULT_LOG_LEVEL
}

pub fn load_settings<U: DeserializeOwned + Default>(cwd: &Path) -> Settings<U> {
    let config_path = cwd.join(CONFIG_NAME);
    if let Ok(json) = std::fs::read_to_string(&config_path) {
        if let Ok(mut settings) = json5::from_str::<Settings<U>>(&json) {
            settings.cwd = cwd.to_owned();
            return settings;
        } else {
            log::warn!("failed parsing -> re-init");
        }
    } else {
        log::warn!("missing config -> re-init");
    }

    Settings {
        theme: Theme::Light,
        active_instance: None,
        log_level: DEFAULT_LOG_LEVEL,
        ui: U::default(),
        cwd: cwd.to_owned(),
    }
}
