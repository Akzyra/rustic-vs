use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const CONFIG_NAME: &str = "rustic.json5";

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

    #[serde(default)]
    pub ui: U,

    #[serde(skip)]
    pub cwd: PathBuf,
}
impl<U: Serialize> Settings<U> {
    pub fn save(&self) {
        let config_path = self.cwd.join(CONFIG_NAME);
        json5::to_string(&self)
            .map(|json| {
                std::fs::write(&config_path, json).expect("write json works");
            })
            .expect("serde works");
    }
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
        ui: U::default(),
        cwd: cwd.to_owned(),
    }
}
