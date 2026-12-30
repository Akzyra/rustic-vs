use log::LevelFilter;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Deserializer, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use thiserror::Error;

const CONFIG_NAME: &str = "rustic.json5";
/// unparsable config, moved aside before the defaults overwrite it
const BROKEN_CONFIG_NAME: &str = "rustic.broken.json5";
pub const DEFAULT_LOG_LEVEL: LevelFilter = LevelFilter::Info;

#[derive(Debug, Default, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    Light,
    Dark,
    Vintage,
}

pub const THEMES: &[Theme] = &[Theme::Light, Theme::Dark, Theme::Vintage];

/// App settings, `U` holds frontend specific data stored in the same file.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(bound(deserialize = "U: Deserialize<'de> + Default"))]
pub struct Settings<U = ()> {
    // each field falls back on its own, a changed format must not reset the others
    #[serde(default, deserialize_with = "or_default")]
    pub theme: Theme,

    #[serde(
        default,
        deserialize_with = "or_default",
        skip_serializing_if = "Option::is_none"
    )]
    pub active_instance: Option<String>,

    /// max level written to the log, for this crate only
    #[serde(
        default = "default_log_level",
        deserialize_with = "log_level_or_default"
    )]
    pub log_level: LevelFilter,

    #[serde(default, deserialize_with = "or_default")]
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

fn log_level_or_default<'de, D: Deserializer<'de>>(d: D) -> Result<LevelFilter, D::Error> {
    Ok(lenient(d)?.unwrap_or(DEFAULT_LOG_LEVEL))
}

/// Value as `T`, `None` if it does not match, for example after a format change.
/// Syntax errors still fail the whole file.
pub fn lenient<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Lenient<T> {
        Valid(T),
        Invalid(IgnoredAny),
    }
    Ok(match Lenient::<T>::deserialize(d)? {
        Lenient::Valid(value) => Some(value),
        Lenient::Invalid(_) => {
            log::warn!(
                "invalid {} in settings, using the default",
                std::any::type_name::<T>()
            );
            None
        }
    })
}

/// [`lenient`] with the default of `T`.
pub fn or_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(lenient(d)?.unwrap_or_default())
}

pub fn load_settings<U: DeserializeOwned + Default>(cwd: &Path) -> Settings<U> {
    let config_path = cwd.join(CONFIG_NAME);
    match std::fs::read_to_string(&config_path) {
        Ok(json) => match json5::from_str::<Settings<U>>(&json) {
            Ok(mut settings) => {
                settings.cwd = cwd.to_owned();
                return settings;
            }
            Err(e) => {
                log::warn!("failed parsing settings: {e}");
                // keep the file for manual recovery, the next save writes the defaults
                if let Err(e) = std::fs::rename(&config_path, cwd.join(BROKEN_CONFIG_NAME)) {
                    log::error!("moving broken settings failed: {e}");
                }
            }
        },
        Err(_) => log::warn!("missing settings, using defaults"),
    }

    Settings {
        theme: Theme::default(),
        active_instance: None,
        log_level: DEFAULT_LOG_LEVEL,
        ui: U::default(),
        cwd: cwd.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_settings_kept_and_defaults_used() -> io::Result<()> {
        let cwd = tempfile::tempdir()?;
        std::fs::write(cwd.path().join(CONFIG_NAME), "{ theme: ")?;
        let settings: Settings = load_settings(cwd.path());
        assert_eq!(settings.theme, Theme::default());
        assert_eq!(settings.cwd, cwd.path());
        assert!(!cwd.path().join(CONFIG_NAME).exists());
        let broken = std::fs::read_to_string(cwd.path().join(BROKEN_CONFIG_NAME))?;
        assert_eq!(broken, "{ theme: ");
        Ok(())
    }
}
