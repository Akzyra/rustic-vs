use crate::core::utils::get_folder_size;
use filenamify::filenamify;
use indexmap::IndexMap;
use std::path::PathBuf;
use std::{
    ffi::{OsStr, OsString},
    path::Path,
};
use thiserror::Error;

const DIR_NAME: &str = "installs";
const GAME_DLL: &str = "Vintagestory.dll";
pub const GAME_EXE: &str = "Vintagestory.exe";
const ASSETS: &str = "assets";
const VERSION_PREFIX: &str = "version-";
const VERSION_SUFFIX: &str = ".txt";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum State {
    Valid { game_version: String },
    UnknownVersion,
    MissingExecutable,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Install {
    pub id: String,
    pub state: State,
    pub path: PathBuf,
    size: Option<String>,
}

pub type Installs = IndexMap<String, Install>;

#[derive(Error, Debug)]
pub enum InstallError {
    #[error("Instance path not a directory")]
    NotDir(),

    #[error("Instance path has bad name: {0:?}")]
    BadDirName(OsString),
}
impl Install {
    pub fn create(cwd: &Path, unsafe_id: String, game_version: Option<String>) -> Self {
        let id = filenamify(&unsafe_id);

        let state = if let Some(game_version) = game_version {
            State::Valid { game_version }
        } else {
            State::UnknownVersion
        };

        Self {
            path: cwd.join(DIR_NAME).join(&id),
            id,
            state,
            size: None,
        }
    }

    pub fn load_from_dir(cwd: &Path, dir_name: &OsStr) -> Result<Install, InstallError> {
        let dir_path = cwd.join(DIR_NAME).join(dir_name);

        // must be a directory...
        if !dir_path.is_dir() {
            return Err(InstallError::NotDir());
        }
        // with an UTF name
        let Some(dir_name_str) = dir_name.to_str() else {
            return Err(InstallError::BadDirName(dir_name.to_os_string()));
        };

        let id = dir_name_str.to_string();
        let mut install = Install {
            id,
            path: dir_path,
            // default to unknown data
            state: State::UnknownVersion,
            size: None,
        };

        // query data from disk
        install.reload();

        Ok(install)
    }

    pub fn reload(&mut self) {
        if !self.path.join(GAME_DLL).exists() && !self.path.join(GAME_EXE).exists() {
            self.state = State::MissingExecutable;
        } else {
            self.state = if let Some(game_version) = get_game_version(&self.path) {
                State::Valid { game_version }
            } else {
                State::UnknownVersion
            };
        }
        self.size = get_folder_size(&self.path);
    }

    pub fn is_valid(&self) -> bool {
        matches!(self.state, State::Valid { .. })
    }

    pub fn can_launch(&self) -> bool {
        !matches!(self.state, State::MissingExecutable)
    }

    pub fn game_version(&self) -> &str {
        match self.state {
            State::Valid {
                ref game_version, ..
            } => game_version,
            _ => "—",
        }
    }

    pub fn size(&self) -> &str {
        match self.size {
            Some(ref size) => size,
            None => "—",
        }
    }
}

fn get_game_version(path: &Path) -> Option<String> {
    // easy TXT check
    let version = path.join(ASSETS).read_dir().ok().and_then(|read_dir| {
        read_dir
            .flatten()
            .filter(|e| e.file_type().map(|ft| ft.is_file()).unwrap_or(false))
            .map(|e| e.file_name())
            .flat_map(|file_name| file_name.into_string())
            .find_map(|file_name| {
                file_name
                    .strip_circumfix(VERSION_PREFIX, VERSION_SUFFIX)
                    .map(String::from)
            })
    });
    if version.is_some() {
        return version;
    }

    // parse EXE/DLL
    let mut bin_path = path.join(GAME_EXE);
    if !bin_path.exists() {
        bin_path = path.join(GAME_DLL);
    }
    if !bin_path.exists() {
        return None;
    }

    let pe = exe::VecPE::from_disk_file(bin_path).ok()?;
    let vi = exe::VSVersionInfo::parse(&pe).ok()?;

    vi.string_file_info?
        .children
        .into_iter()
        .filter_map(|table| table.string_map().ok())
        .find_map(|map| {
            map.get("FileVersion")
                .or_else(|| map.get("ProductVersion"))
                .map(|v| v.to_string())
        })
}

pub fn load_installs(cwd: &Path) -> Installs {
    let install_dir = cwd.join(DIR_NAME);
    if let Err(e) = std::fs::create_dir_all(&install_dir) {
        log::warn!("failed to ensure dir: {}", e);
        return IndexMap::new();
    }

    match install_dir.read_dir() {
        Ok(read_dir) => {
            let installs: Installs = read_dir
                .flatten()
                .filter(|e| e.file_type().map(|ft| ft.is_dir()).unwrap_or(false))
                .map(|e| e.file_name())
                .filter_map(|dir_name| match Install::load_from_dir(cwd, &dir_name) {
                    Ok(install) => {
                        log::debug!("loaded `{}`", install.id);
                        Some((install.id.clone(), install))
                    }
                    Err(e) => {
                        log::error!("loading `{}` failed: {}", dir_name.display(), e);
                        None
                    }
                })
                .collect();
            log::info!("loaded {} installs", installs.len());
            installs
        }
        Err(e) => {
            log::error!("failed reading dir: {}", e);
            IndexMap::new()
        }
    }
}
