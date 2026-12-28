use serde_json::{Map, Value};
use std::{
    fs,
    io::{self, Read},
    path::Path,
};
use thiserror::Error;
use zip::ZipArchive;

const MODINFO_NAME: &str = "modinfo.json";
const ZIP_EXTENSION: &str = "zip";
const BOM: char = '\u{feff}';
const MAX_MODINFO_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModKind {
    Archive,
    Folder,
}

impl ModKind {
    fn of(path: &Path) -> Option<Self> {
        if path.is_dir() {
            Some(Self::Folder)
        } else {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case(ZIP_EXTENSION))
                .then_some(Self::Archive)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ModInfo {
    pub mod_id: Option<String>,
    pub name: Option<String>,
    pub version: Option<String>,
    pub description: Option<String>,
    pub authors: Vec<String>,
}

#[derive(Error, Debug, Clone, PartialEq)]
pub enum ModError {
    #[error("{MODINFO_NAME} missing")]
    MissingInfo,

    #[error("failed reading: {0}")]
    Read(String),

    #[error("failed parsing {MODINFO_NAME}: {0}")]
    Parse(String),
}

impl From<io::Error> for ModError {
    fn from(e: io::Error) -> Self {
        Self::Read(e.to_string())
    }
}

impl From<zip::result::ZipError> for ModError {
    fn from(e: zip::result::ZipError) -> Self {
        Self::Read(e.to_string())
    }
}

impl From<json5::Error> for ModError {
    fn from(e: json5::Error) -> Self {
        Self::Parse(e.to_string())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mod {
    pub file_name: String,
    pub kind: ModKind,
    pub info: Result<ModInfo, ModError>,
}

impl Mod {
    pub fn name(&self) -> &str {
        self.info
            .as_ref()
            .ok()
            .and_then(|info| info.name.as_deref())
            .unwrap_or(&self.file_name)
    }

    fn load(path: &Path) -> Option<Self> {
        let kind = ModKind::of(path)?;
        let file_name = path.file_name()?.to_string_lossy().into_owned();
        let info = match kind {
            ModKind::Archive => read_archive(path),
            ModKind::Folder => read_folder(path),
        }
        .inspect_err(|e| log::debug!("mod `{file_name}`: {e}"));
        Some(Self {
            file_name,
            kind,
            info,
        })
    }
}

impl ModInfo {
    fn parse(bytes: &[u8]) -> Result<Self, ModError> {
        let json = String::from_utf8_lossy(bytes);
        let fields: Map<String, Value> = json5::from_str(json.trim_start_matches(BOM))?;
        // the game reads the keys case-insensitively
        let fields: Map<String, Value> = fields
            .into_iter()
            .map(|(key, value)| (key.to_lowercase(), value))
            .collect();
        let text = |key: &str| fields.get(key).and_then(as_text);
        let name = text("name");
        Ok(Self {
            // the game derives a missing id from the name
            mod_id: text("modid").or_else(|| name.as_deref().map(mod_id_from_name)),
            name,
            version: text("version"),
            description: text("description"),
            // older mods have a single `author`
            authors: ["authors", "author"]
                .into_iter()
                .filter_map(|key| fields.get(key))
                .flat_map(|value| match value {
                    Value::Array(items) => items.iter().filter_map(as_text).collect(),
                    other => as_text(other).into_iter().collect::<Vec<_>>(),
                })
                .collect(),
        })
    }
}

/// Lowercase ASCII letters and digits of `name`, as the game does.
fn mod_id_from_name(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn as_text(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(String::from)
}

fn read_limited(reader: impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(MAX_MODINFO_BYTES).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn read_archive(path: &Path) -> Result<ModInfo, ModError> {
    let mut zip = ZipArchive::new(fs::File::open(path)?)?;
    let index = zip
        .file_names_raw()
        .position(|name| name.eq_ignore_ascii_case(MODINFO_NAME.as_bytes()))
        .ok_or(ModError::MissingInfo)?;
    ModInfo::parse(&read_limited(zip.by_index(index)?)?)
}

fn read_folder(path: &Path) -> Result<ModInfo, ModError> {
    let info_path = fs::read_dir(path)?
        .flatten()
        .find(|entry| entry.file_name().eq_ignore_ascii_case(MODINFO_NAME))
        .ok_or(ModError::MissingInfo)?
        .path();
    ModInfo::parse(&read_limited(fs::File::open(info_path)?)?)
}

/// Mods with an unreadable info are kept, the game still tries to load them.
pub fn load_mods(dir: &Path) -> io::Result<Vec<Mod>> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut mods: Vec<Mod> = entries
        .flatten()
        .filter_map(|entry| Mod::load(&entry.path()))
        .collect();
    mods.sort_by_cached_key(|m| m.file_name.to_lowercase());
    Ok(mods)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn parse_mixed_case_json5() -> Result<(), ModError> {
        let json = "\u{feff}{ ModID: 'foo', \"Name\": \" Foo \", version: '1.0.0',\
            // comment\n author: 'a', Description: 42, }";
        let info = ModInfo::parse(json.as_bytes())?;
        assert_eq!(info.mod_id.as_deref(), Some("foo"));
        assert_eq!(info.name.as_deref(), Some("Foo"));
        assert_eq!(info.version.as_deref(), Some("1.0.0"));
        assert_eq!(info.description, None);
        assert_eq!(info.authors, ["a"]);
        Ok(())
    }

    #[test]
    fn missing_mod_id_from_name() -> Result<(), ModError> {
        let info = ModInfo::parse(b"{ name: 'High Contrast-Clay 2' }")?;
        assert_eq!(info.mod_id.as_deref(), Some("highcontrastclay2"));
        Ok(())
    }

    #[test]
    fn parse_author_list() -> Result<(), ModError> {
        let info = ModInfo::parse(br#"{"authors": ["a", "", "b"]}"#)?;
        assert_eq!(info.authors, ["a", "b"]);
        Ok(())
    }

    #[test]
    fn parse_invalid() {
        assert!(matches!(
            ModInfo::parse(b"{ name: "),
            Err(ModError::Parse(_))
        ));
        assert!(matches!(ModInfo::parse(b"[]"), Err(ModError::Parse(_))));
    }

    #[test]
    fn load_mods_reads_folders_and_archives() -> TestResult {
        let dir = tempfile::tempdir()?;
        let mut zip = ZipWriter::new(fs::File::create(dir.path().join("a.ZIP"))?);
        zip.start_file("ModInfo.json", SimpleFileOptions::default())?;
        zip.write_all(b"{ modid: 'a', name: 'Alpha' }")?;
        zip.finish()?;
        fs::create_dir(dir.path().join("B"))?;
        fs::write(
            dir.path().join("B").join("MODINFO.JSON"),
            "{ name: 'Beta' }",
        )?;
        fs::create_dir(dir.path().join("c-no-info"))?;
        fs::write(dir.path().join("d-broken.zip"), "not a zip")?;
        fs::write(dir.path().join("notes.txt"), "")?;

        let mods = load_mods(dir.path())?;
        let names: Vec<_> = mods.iter().map(Mod::name).collect();
        assert_eq!(names, ["Alpha", "Beta", "c-no-info", "d-broken.zip"]);
        let kinds: Vec<_> = mods.iter().map(|m| m.kind).collect();
        use ModKind::{Archive, Folder};
        assert_eq!(kinds, [Archive, Folder, Folder, Archive]);
        assert_eq!(mods[2].info, Err(ModError::MissingInfo));
        assert!(matches!(mods[3].info, Err(ModError::Read(_))));
        Ok(())
    }

    #[test]
    fn missing_mods_folder_is_empty() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        assert!(load_mods(&dir.path().join("Mods"))?.is_empty());
        Ok(())
    }
}
