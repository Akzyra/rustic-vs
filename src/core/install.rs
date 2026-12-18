use crate::core::utils::get_folder_size;
use filenamify::filenamify;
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
pub struct Install {
    pub id: String,
    pub game_version: Option<String>,
    pub path: PathBuf,
    pub size: Option<String>,
}

#[derive(Error, Debug)]
pub enum InstallError {
    #[error("Instance path not a directory")]
    NotDir(),

    #[error("Instance path has bad name: {0:?}")]
    BadDirName(OsString),

    #[error("Missing game executable (exe/dll)")]
    MissingExecutable(),
}
impl Install {
    pub fn create(cwd: &Path, unsafe_id: String, game_version: Option<String>) -> Self {
        let id = filenamify(&unsafe_id);
        Self {
            path: cwd.join(DIR_NAME).join(&id),
            id,
            game_version,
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

        if !dir_path.join(GAME_DLL).exists() && !dir_path.join(GAME_EXE).exists() {
            return Err(InstallError::MissingExecutable());
        }

        let id = dir_name_str.to_string();
        let game_version = get_game_version(&dir_path);
        let size = get_folder_size(&dir_path);

        Ok(Install {
            id,
            game_version,
            path: dir_path,
            size,
        })
    }

    pub fn reload(&mut self) {
        self.game_version = get_game_version(&self.path);
        self.size = get_folder_size(&self.path);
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

pub fn load_installs(cwd: &Path) -> Vec<Install> {
    let install_dir = cwd.join(DIR_NAME);
    if let Err(e) = std::fs::create_dir_all(&install_dir) {
        log::warn!("failed to ensure dir: {}", e);
        return Vec::new();
    }

    match install_dir.read_dir() {
        Ok(read_dir) => {
            let installs: Vec<Install> = read_dir
                .flatten()
                .filter(|e| e.file_type().map(|ft| ft.is_dir()).unwrap_or(false))
                .map(|e| e.file_name())
                .filter_map(|dir_name| match Install::load_from_dir(cwd, &dir_name) {
                    Ok(install) => {
                        log::debug!("loaded `{}`", install.id);
                        Some(install)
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
            Vec::new()
        }
    }
}
