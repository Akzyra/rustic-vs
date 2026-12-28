//! The game's `clientsettings.json` of an instance.
//!
//! Read and written as plain JSON: unknown and secret fields, key order and formatting stay
//! as the game wrote them, only edited values change.

use serde::Serialize;
use serde_json::ser::PrettyFormatter;
use serde_json::{Map, Serializer, Value};
use std::fs;
use std::io;
use std::ops::RangeInclusive;
use std::path::Path;
use thiserror::Error;

pub const FILE_NAME: &str = "clientsettings.json";
/// written first and renamed over the file, a failed write keeps the old file
const TEMP_FILE_NAME: &str = "clientsettings.json.rustic.tmp";
const BOM: char = '\u{feff}';
/// indent of the game's JSON writer, used when the file has no indented line
const DEFAULT_INDENT: &str = "  ";

const BOOL_SETTINGS: &str = "boolSettings";
const INT_SETTINGS: &str = "intSettings";
const FLOAT_SETTINGS: &str = "floatSettings";
const STRING_LIST_SETTINGS: &str = "stringListSettings";
const MULTIPLE_INSTANCES: &str = "multipleInstances";
const SCREEN_WIDTH: &str = "screenWidth";
const SCREEN_HEIGHT: &str = "screenHeight";
const GUI_SCALE: &str = "guiScale";
const GAME_WINDOW_MODE: &str = "gameWindowMode";
const WINDOW_BORDER: &str = "windowBorder";
const MOD_PATHS: &str = "modPaths";
/// entries are `modid@version`, older files may have only `modid`
const DISABLED_MODS: &str = "disabledMods";

/// relative entry of `modPaths`, the Mods folder of the install
pub const GAME_MODS_PATH: &str = "Mods";
/// shown for a missing value, written only when the user changes it
pub const DEFAULT_SCREEN_SIZE: [i64; 2] = [1280, 850];
pub const DEFAULT_GUI_SCALE: f64 = 1.0;
pub const SCREEN_SIZE_RANGE: RangeInclusive<i64> = 320..=16384;
/// the game's options show `guiScale` times this, 1.0 is 8
pub const GUI_SCALE_GAME_FACTOR: f64 = 8.0;
/// slider range of the game's options, in its units
pub const GAME_GUI_SCALE_RANGE: RangeInclusive<i64> = 4..=24;
/// above this the menus may go off screen, depending on the resolution
pub const GAME_GUI_SCALE_OFFSCREEN: i64 = 14;

/// `gameWindowMode` values
pub const WINDOWED: i64 = 0;
pub const FULLSCREEN: i64 = 1;
/// maximized without border, the taskbar stays visible
pub const MAXIMIZED_BORDERLESS: i64 = 2;
pub const FULLSCREEN_ON_TOP: i64 = 3;
/// modes with the names of the game's options
pub const WINDOW_MODES: [(i64, &str); 4] = [
    (WINDOWED, "Windowed"),
    (FULLSCREEN, "Fullscreen"),
    (MAXIMIZED_BORDERLESS, "Maximized borderless"),
    (FULLSCREEN_ON_TOP, "Fullscreen + always on top"),
];
/// `windowBorder` values the game writes with a window mode
const BORDER_NORMAL: i64 = 0;
const BORDER_NONE: i64 = 2;

#[derive(Error, Debug)]
pub enum ClientSettingsError {
    #[error("{0}")]
    Io(#[from] io::Error),

    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("{0} is not a JSON object")]
    NotObject(String),

    #[error("{FILE_NAME} was not created yet, start the game once")]
    Missing,

    #[error("written JSON differs after reading it back, not saved")]
    Verify,
}

/// Values Rustic edits, missing ones use their defaults.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClientValues {
    pub multiple_instances: bool,
    pub screen_width: i64,
    pub screen_height: i64,
    /// as stored, see [`GUI_SCALE_GAME_FACTOR`]
    pub gui_scale: f64,
    /// one of [`WINDOW_MODES`], an unknown value is kept
    pub window_mode: i64,
}

impl Default for ClientValues {
    fn default() -> Self {
        let [screen_width, screen_height] = DEFAULT_SCREEN_SIZE;
        Self {
            multiple_instances: false,
            screen_width,
            screen_height,
            gui_scale: DEFAULT_GUI_SCALE,
            window_mode: WINDOWED,
        }
    }
}

/// State of the file in an instance folder.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum ClientFile {
    /// the game creates it on first launch
    #[default]
    Missing,
    Unreadable(String),
    Loaded(ClientSettings),
}

impl ClientFile {
    pub fn load(instance_path: &Path) -> Self {
        match ClientSettings::load(instance_path) {
            Ok(settings) => Self::Loaded(settings),
            Err(ClientSettingsError::Missing) => Self::Missing,
            Err(e) => {
                log::warn!("reading {}: {e}", instance_path.join(FILE_NAME).display());
                Self::Unreadable(e.to_string())
            }
        }
    }

    pub fn settings(&self) -> Option<&ClientSettings> {
        match self {
            Self::Loaded(settings) => Some(settings),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClientSettings {
    root: Map<String, Value>,
    /// formatting of the read file, reproduced on save
    crlf: bool,
    bom: bool,
    indent: String,
    trailing: String,
}

impl ClientSettings {
    pub fn load(instance_path: &Path) -> Result<Self, ClientSettingsError> {
        match fs::read_to_string(instance_path.join(FILE_NAME)) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Err(ClientSettingsError::Missing),
            Err(e) => Err(e.into()),
        }
    }

    fn parse(text: &str) -> Result<Self, ClientSettingsError> {
        let body = text.strip_prefix(BOM).unwrap_or(text);
        let Value::Object(root) = serde_json::from_str(body)? else {
            return Err(ClientSettingsError::NotObject(FILE_NAME.to_string()));
        };
        let content = body.trim_end();
        // first indented line, the game indents with a fixed width
        let indent = content
            .lines()
            .skip(1)
            .map(|line| &line[..line.len() - line.trim_start().len()])
            .find(|indent| !indent.is_empty())
            .unwrap_or(DEFAULT_INDENT)
            .to_string();
        Ok(Self {
            root,
            crlf: body.contains("\r\n"),
            bom: text.starts_with(BOM),
            indent,
            trailing: body[content.len()..].to_string(),
        })
    }

    fn to_text(&self) -> Result<String, ClientSettingsError> {
        let mut out = Vec::new();
        let formatter = PrettyFormatter::with_indent(self.indent.as_bytes());
        self.root
            .serialize(&mut Serializer::with_formatter(&mut out, formatter))?;
        let json = String::from_utf8_lossy(&out);
        // JSON strings escape line breaks, every raw one is formatting
        let json = match self.crlf {
            true => json.replace('\n', "\r\n"),
            false => json.into_owned(),
        };
        let bom = match self.bom {
            true => BOM.to_string(),
            false => String::new(),
        };
        Ok(format!("{bom}{json}{}", self.trailing))
    }

    /// Writes the file, checked to read back to the same values.
    pub fn save(&self, instance_path: &Path) -> Result<(), ClientSettingsError> {
        let text = self.to_text()?;
        if Self::parse(&text)?.root != self.root {
            return Err(ClientSettingsError::Verify);
        }
        let temp = instance_path.join(TEMP_FILE_NAME);
        fs::write(&temp, text)?;
        fs::rename(&temp, instance_path.join(FILE_NAME)).inspect_err(|_| {
            // best effort, a leftover temp file is harmless
            let _ = fs::remove_file(&temp);
        })?;
        Ok(())
    }

    fn get(&self, group: &str, key: &str) -> Option<&Value> {
        self.root.get(group)?.get(key)
    }

    /// Replaces the value in place, a missing group or key is appended.
    fn set(&mut self, group: &str, key: &str, value: Value) -> Result<(), ClientSettingsError> {
        let Value::Object(map) = self
            .root
            .entry(group)
            .or_insert_with(|| Value::Object(Map::new()))
        else {
            return Err(ClientSettingsError::NotObject(group.to_string()));
        };
        map.insert(key.to_string(), value);
        Ok(())
    }

    pub fn values(&self) -> ClientValues {
        let defaults = ClientValues::default();
        let int = |key| self.get(INT_SETTINGS, key).and_then(Value::as_i64);
        ClientValues {
            multiple_instances: self
                .get(BOOL_SETTINGS, MULTIPLE_INSTANCES)
                .and_then(Value::as_bool)
                .unwrap_or(defaults.multiple_instances),
            screen_width: int(SCREEN_WIDTH).unwrap_or(defaults.screen_width),
            screen_height: int(SCREEN_HEIGHT).unwrap_or(defaults.screen_height),
            gui_scale: self
                .get(FLOAT_SETTINGS, GUI_SCALE)
                .and_then(Value::as_f64)
                .unwrap_or(defaults.gui_scale),
            window_mode: int(GAME_WINDOW_MODE).unwrap_or(defaults.window_mode),
        }
    }

    /// Sets the values that differ from the file, the others stay untouched.
    pub fn apply(&mut self, values: &ClientValues) -> Result<(), ClientSettingsError> {
        let current = self.values();
        if values.multiple_instances != current.multiple_instances {
            self.set(
                BOOL_SETTINGS,
                MULTIPLE_INSTANCES,
                values.multiple_instances.into(),
            )?;
        }
        if values.screen_width != current.screen_width {
            self.set(INT_SETTINGS, SCREEN_WIDTH, values.screen_width.into())?;
        }
        if values.screen_height != current.screen_height {
            self.set(INT_SETTINGS, SCREEN_HEIGHT, values.screen_height.into())?;
        }
        if values.gui_scale != current.gui_scale {
            self.set(FLOAT_SETTINGS, GUI_SCALE, values.gui_scale.into())?;
        }
        if values.window_mode != current.window_mode {
            self.set(INT_SETTINGS, GAME_WINDOW_MODE, values.window_mode.into())?;
            // as the game's options do, fullscreen on top keeps the border of the previous mode
            let border = match values.window_mode {
                MAXIMIZED_BORDERLESS => Some(BORDER_NONE),
                FULLSCREEN_ON_TOP => None,
                _ => Some(BORDER_NORMAL),
            };
            let current_border = self
                .get(INT_SETTINGS, WINDOW_BORDER)
                .and_then(Value::as_i64);
            if let Some(border) = border
                && current_border != Some(border)
            {
                self.set(INT_SETTINGS, WINDOW_BORDER, border.into())?;
            }
        }
        Ok(())
    }

    fn string_list(&self, key: &str) -> Vec<String> {
        self.get(STRING_LIST_SETTINGS, key)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn mod_paths(&self) -> Vec<String> {
        self.string_list(MOD_PATHS)
    }

    pub fn disabled_mods(&self) -> Vec<String> {
        self.string_list(DISABLED_MODS)
    }

    /// Removes every entry of the mod, disabling adds it as `modid@version`.
    pub fn set_mod_enabled(
        &mut self,
        mod_id: &str,
        version: &str,
        enabled: bool,
    ) -> Result<(), ClientSettingsError> {
        let entry = disabled_mod_entry(mod_id, version);
        let mut disabled: Vec<String> = self
            .disabled_mods()
            .into_iter()
            .filter(|disabled| disabled != &entry && disabled != mod_id)
            .collect();
        if !enabled {
            disabled.push(entry);
        }
        self.set(STRING_LIST_SETTINGS, DISABLED_MODS, disabled.into())
    }

    /// Problems of `modPaths`, empty when it has the game and the instance Mods folder.
    pub fn mod_path_problems(&self, instance_mods: &Path) -> Vec<String> {
        let paths = self.mod_paths();
        let mut problems = Vec::new();
        if !paths.iter().any(|path| path == GAME_MODS_PATH) {
            problems.push(format!("\"{GAME_MODS_PATH}\" of the game is missing"));
        }
        if !paths.iter().any(|path| is_own_mods(path, instance_mods)) {
            problems.push(format!("{} is missing", instance_mods.display()));
        }
        paths.iter().for_each(|path| {
            if is_relative_instance_path(path, instance_mods) {
                problems.push(format!(
                    "{path} is relative, the game reads it from its install folder"
                ));
            } else if is_stale(path, instance_mods) {
                problems.push(format!("{path} is not this instance"));
            }
        });
        problems
    }

    /// Sets `modPaths` to the game and the instance Mods folder, keeps other existing folders.
    pub fn fix_mod_paths(&mut self, instance_mods: &Path) -> Result<(), ClientSettingsError> {
        let own = instance_mods.display().to_string();
        let others = self.mod_paths().into_iter().filter(|path| {
            path != GAME_MODS_PATH
                && !is_own_mods(path, instance_mods)
                && !is_relative_instance_path(path, instance_mods)
                && !is_stale(path, instance_mods)
        });
        let paths: Vec<Value> = [GAME_MODS_PATH.to_string(), own]
            .into_iter()
            .chain(others)
            .map(Value::from)
            .collect();
        self.set(STRING_LIST_SETTINGS, MOD_PATHS, paths.into())
    }
}

pub fn is_mod_disabled(disabled: &[String], mod_id: &str, version: &str) -> bool {
    let entry = disabled_mod_entry(mod_id, version);
    disabled
        .iter()
        .any(|disabled| disabled == &entry || disabled == mod_id)
}

fn disabled_mod_entry(mod_id: &str, version: &str) -> String {
    format!("{mod_id}@{version}")
}

/// The game resolves relative entries from its install folder, only an absolute path can be
/// the instance Mods folder.
fn is_own_mods(path: &str, instance_mods: &Path) -> bool {
    let path = Path::new(path);
    path.is_absolute()
        && (path == instance_mods
            || fs::canonicalize(path)
                .ok()
                .zip(fs::canonicalize(instance_mods).ok())
                .is_some_and(|(path, own)| path == own))
}

/// Folder of all instances, `<data>/instances/<id>/Mods` up two levels.
fn instances_dir(instance_mods: &Path) -> Option<&Path> {
    instance_mods.parent().and_then(Path::parent)
}

/// `path` lies in the instances folder, both canonical so different spellings match.
fn is_in_instances(path: &Path, instance_mods: &Path) -> bool {
    fs::canonicalize(path)
        .ok()
        .zip(instances_dir(instance_mods).and_then(|dir| fs::canonicalize(dir).ok()))
        .is_some_and(|(path, dir)| path.starts_with(dir))
}

/// Relative entry meant for an instance: from this app's data folder it points into the
/// instances folder, the game resolves it from its install folder and finds nothing.
fn is_relative_instance_path(path: &str, instance_mods: &Path) -> bool {
    let path = Path::new(path);
    let data_dir = instances_dir(instance_mods).and_then(Path::parent);
    !path.is_absolute()
        && path != Path::new(GAME_MODS_PATH)
        && data_dir.is_some_and(|dir| is_in_instances(&dir.join(path), instance_mods))
}

/// Absolute entry that is gone, or the Mods folder of another instance (copied or moved).
fn is_stale(path: &str, instance_mods: &Path) -> bool {
    let path = Path::new(path);
    if !path.is_absolute() || is_own_mods(&path.to_string_lossy(), instance_mods) {
        return false;
    }
    !path.exists() || is_in_instances(path, instance_mods)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "{\r\n  \"keyMapping\": {},\r\n  \"intSettings\": {\r\n    \"screenWidth\": 2000,\r\n    \"screenHeight\": 850\r\n  },\r\n  \"boolSettings\": {\r\n    \"multipleInstances\": false\r\n  },\r\n  \"floatSettings\": {\r\n    \"guiScale\": 1.5,\r\n    \"fontSize\": 1.0,\r\n    \"lodBias\": 0.33,\r\n    \"gameTickFrameRate\": -1.0\r\n  },\r\n  \"stringSettings\": {\r\n    \"language\": \"\u{e4}\u{f6}\",\r\n    \"quote\": \"a\\\"b\\nc\"\r\n  },\r\n  \"stringListSettings\": {\r\n    \"modPaths\": [\r\n      \"Mods\"\r\n    ],\r\n    \"disabledMods\": []\r\n  }\r\n}";

    #[test]
    fn toggle_mod_keeps_other_entries() {
        let Ok(mut settings) = ClientSettings::parse(SAMPLE) else {
            panic!("sample does not parse");
        };
        let toggle = |settings: &mut ClientSettings, id, enabled| {
            assert!(settings.set_mod_enabled(id, "1.0.0", enabled).is_ok());
        };
        toggle(&mut settings, "a", false);
        toggle(&mut settings, "b", false);
        assert_eq!(settings.disabled_mods(), ["a@1.0.0", "b@1.0.0"]);
        toggle(&mut settings, "a", true);
        assert_eq!(settings.disabled_mods(), ["b@1.0.0"]);
        // repeated disabling does not duplicate
        toggle(&mut settings, "b", false);
        assert_eq!(settings.disabled_mods(), ["b@1.0.0"]);
    }

    #[test]
    fn disabled_mod_matches_id_with_or_without_version() {
        let disabled = ["a@1.0.0".to_string(), "b".to_string()];
        assert!(is_mod_disabled(&disabled, "a", "1.0.0"));
        assert!(!is_mod_disabled(&disabled, "a", "2.0.0"));
        assert!(is_mod_disabled(&disabled, "b", "3.0.0"));
        assert!(!is_mod_disabled(&disabled, "c", "1.0.0"));
    }

    #[test]
    fn unchanged_file_writes_identical() {
        let settings = ClientSettings::parse(SAMPLE).ok();
        let text = settings.and_then(|settings| settings.to_text().ok());
        assert_eq!(text.as_deref(), Some(SAMPLE));
    }

    #[test]
    fn bom_and_trailing_newline_kept() {
        let input = format!("{BOM}{}\n", SAMPLE.replace("\r\n", "\n"));
        let text = ClientSettings::parse(&input)
            .ok()
            .and_then(|settings| settings.to_text().ok());
        assert_eq!(text, Some(input));
    }

    #[test]
    fn apply_changes_only_edited_values() {
        let Ok(mut settings) = ClientSettings::parse(SAMPLE) else {
            panic!("sample does not parse");
        };
        let values = ClientValues {
            gui_scale: 1.25,
            ..settings.values()
        };
        assert!(settings.apply(&values).is_ok());
        let expected = SAMPLE.replace("\"guiScale\": 1.5", "\"guiScale\": 1.25");
        assert_eq!(settings.to_text().ok(), Some(expected));
    }

    #[test]
    fn window_mode_sets_border_like_the_game() {
        let input =
            "{\n  \"intSettings\": {\n    \"gameWindowMode\": 0,\n    \"windowBorder\": 0\n  }\n}";
        let Ok(mut settings) = ClientSettings::parse(input) else {
            panic!("input does not parse");
        };
        let border = |settings: &ClientSettings| {
            settings
                .get(INT_SETTINGS, WINDOW_BORDER)
                .and_then(Value::as_i64)
        };
        let set_mode = |settings: &mut ClientSettings, window_mode| {
            let values = ClientValues {
                window_mode,
                ..settings.values()
            };
            assert!(settings.apply(&values).is_ok());
        };
        set_mode(&mut settings, MAXIMIZED_BORDERLESS);
        assert_eq!(border(&settings), Some(BORDER_NONE));
        set_mode(&mut settings, FULLSCREEN_ON_TOP);
        assert_eq!(border(&settings), Some(BORDER_NONE));
        set_mode(&mut settings, FULLSCREEN);
        assert_eq!(border(&settings), Some(BORDER_NORMAL));
        assert_eq!(settings.values().window_mode, FULLSCREEN);
    }

    #[test]
    fn missing_values_appended_only_when_changed() {
        let Ok(mut settings) = ClientSettings::parse("{\n  \"intSettings\": {}\n}") else {
            panic!("input does not parse");
        };
        assert!(settings.apply(&settings.values()).is_ok());
        assert_eq!(
            settings.to_text().ok().as_deref(),
            Some("{\n  \"intSettings\": {}\n}")
        );
        let values = ClientValues {
            multiple_instances: true,
            ..settings.values()
        };
        assert!(settings.apply(&values).is_ok());
        assert!(settings.values().multiple_instances);
    }

    #[test]
    fn relative_instance_path_is_a_problem() {
        // relative to the data folder, as the user may write it
        let data_dir = std::env::temp_dir().join("rustic-vs-test-relative");
        let mods = data_dir.join("instances").join("test").join("Mods");
        let dir_created = fs::create_dir_all(&mods).is_ok();
        let relative = Path::new("instances")
            .join("test")
            .join("Mods")
            .display()
            .to_string();
        let input = format!(
            "{{\n  \"stringListSettings\": {{\n    \"modPaths\": [\n      \"Mods\",\n      {}\n    ]\n  }}\n}}",
            serde_json::to_string(&relative).unwrap_or_default()
        );
        let settings = ClientSettings::parse(&input);
        let problems = settings
            .as_ref()
            .map(|settings| settings.mod_path_problems(&mods))
            .unwrap_or_default();
        let fixed = settings.ok().and_then(|mut settings| {
            settings.fix_mod_paths(&mods).ok()?;
            Some(settings.mod_paths())
        });
        if dir_created {
            fs::remove_dir_all(&data_dir).ok();
        }
        assert!(dir_created);
        // missing absolute path and the relative entry
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert_eq!(
            fixed,
            Some(vec![GAME_MODS_PATH.to_string(), mods.display().to_string()])
        );
    }

    #[test]
    fn fix_mod_paths_adds_game_and_instance() {
        let Ok(mut settings) = ClientSettings::parse(SAMPLE) else {
            panic!("sample does not parse");
        };
        let mods = std::env::temp_dir()
            .join("rustic-vs-test-mods-instance")
            .join("Mods");
        assert_eq!(settings.mod_path_problems(&mods).len(), 1);
        assert!(settings.fix_mod_paths(&mods).is_ok());
        assert!(settings.mod_path_problems(&mods).is_empty());
        assert_eq!(
            settings.mod_paths(),
            [GAME_MODS_PATH.to_string(), mods.display().to_string()]
        );
    }
}
