use crate::core::utils::get_folder_size;
use filenamify::filenamify;
use indexmap::IndexMap;
use std::path::PathBuf;
use std::process::Command;
use std::{
    ffi::{OsStr, OsString},
    path::Path,
};
use thiserror::Error;

pub const DIR_NAME: &str = "installs";
/// the game of .NET builds, used with a launcher
const GAME_DLL: &str = "Vintagestory.dll";
/// Windows launcher, and the whole game in older Mono based Linux archives
const GAME_PE_EXE: &str = "Vintagestory.exe";
#[cfg(windows)]
const GAME_LAUNCHER: &str = GAME_PE_EXE;
/// native .NET launcher of newer Linux and macOS archives
#[cfg(not(windows))]
const GAME_LAUNCHER: &str = "Vintagestory";
/// runs the game dll when the launcher is missing, needs an installed .NET runtime
const DOTNET: &str = "dotnet";
/// runs the exe of older Mono based Linux archives
#[cfg(not(windows))]
const MONO: &str = "mono";
/// separately installed programs [`game_command`] may start the game with
pub const RUNTIMES: &[&str] = &[
    DOTNET,
    #[cfg(not(windows))]
    MONO,
];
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
    pub size: Option<String>,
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
        if game_command(&self.path).is_none() {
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

    pub fn can_launch(&self) -> bool {
        !matches!(self.state, State::MissingExecutable)
    }
}

/// Command that starts the game of an install, `None` without a launchable file.
/// See <https://wiki.vintagestory.at/Installing_the_game_on_Linux>.
pub fn game_command(game_path: &Path) -> Option<Command> {
    let launcher = game_path.join(GAME_LAUNCHER);
    if launcher.is_file() {
        return Some(Command::new(launcher));
    }
    let with_runtime = |runtime: &str, file: PathBuf| {
        let mut command = Command::new(runtime);
        command.arg(file);
        command
    };
    let dll = game_path.join(GAME_DLL);
    if dll.is_file() {
        return Some(with_runtime(DOTNET, dll));
    }
    #[cfg(not(windows))]
    {
        let exe = game_path.join(GAME_PE_EXE);
        if exe.is_file() {
            return Some(with_runtime(MONO, exe));
        }
    }
    None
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

    // version resource of the PE files, the Linux launcher has none
    // .NET builds keep it in the dll, Mono and old Windows builds in the exe
    let bin_path = [GAME_DLL, GAME_PE_EXE]
        .into_iter()
        .map(|name| path.join(name))
        .find(|bin_path| bin_path.is_file())?;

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// empty install folder in the temp dir, unique per test
    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rustic-vs-test-{name}"));
        // leftovers of an earlier run
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).map(|()| dir).unwrap_or_default()
    }

    #[test]
    fn launcher_preferred_over_dll() {
        let dir = test_dir("launcher");
        fs::write(dir.join(GAME_LAUNCHER), b"").ok();
        fs::write(dir.join(GAME_DLL), b"").ok();
        let program = game_command(&dir).map(|command| command.get_program().to_owned());
        assert_eq!(program, Some(dir.join(GAME_LAUNCHER).into_os_string()));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn dll_runs_on_dotnet() {
        let dir = test_dir("dll");
        fs::write(dir.join(GAME_DLL), b"").ok();
        let command = game_command(&dir);
        let program = command.as_ref().map(Command::get_program);
        let args: Vec<_> = command.iter().flat_map(Command::get_args).collect();
        assert_eq!(program, Some(OsStr::new(DOTNET)));
        assert_eq!(args, [dir.join(GAME_DLL).as_os_str()]);
        fs::remove_dir_all(&dir).ok();
    }

    #[cfg(not(windows))]
    #[test]
    fn mono_exe_runs_on_mono() {
        let dir = test_dir("mono");
        fs::write(dir.join(GAME_PE_EXE), b"").ok();
        let command = game_command(&dir);
        let program = command.as_ref().map(Command::get_program);
        let args: Vec<_> = command.iter().flat_map(Command::get_args).collect();
        assert_eq!(program, Some(OsStr::new(MONO)));
        assert_eq!(args, [dir.join(GAME_PE_EXE).as_os_str()]);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn empty_folder_is_not_launchable() {
        let dir = test_dir("empty");
        assert!(game_command(&dir).is_none());
        fs::remove_dir_all(&dir).ok();
    }
}
