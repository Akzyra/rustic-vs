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
    use std::io;

    fn program_and_args(command: &Command) -> (&OsStr, Vec<&OsStr>) {
        (command.get_program(), command.get_args().collect())
    }

    #[test]
    fn launcher_preferred_over_dll() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join(GAME_LAUNCHER), b"")?;
        fs::write(dir.path().join(GAME_DLL), b"")?;
        let command = game_command(dir.path()).ok_or(io::ErrorKind::NotFound)?;
        let launcher = dir.path().join(GAME_LAUNCHER);
        assert_eq!(program_and_args(&command), (launcher.as_os_str(), vec![]));
        Ok(())
    }

    #[test]
    fn dll_runs_on_dotnet() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let dll = dir.path().join(GAME_DLL);
        fs::write(&dll, b"")?;
        let command = game_command(dir.path()).ok_or(io::ErrorKind::NotFound)?;
        assert_eq!(
            program_and_args(&command),
            (OsStr::new(DOTNET), vec![dll.as_os_str()])
        );
        Ok(())
    }

    #[cfg(not(windows))]
    #[test]
    fn mono_exe_runs_on_mono() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let exe = dir.path().join(GAME_PE_EXE);
        fs::write(&exe, b"")?;
        let command = game_command(dir.path()).ok_or(io::ErrorKind::NotFound)?;
        assert_eq!(
            program_and_args(&command),
            (OsStr::new(MONO), vec![exe.as_os_str()])
        );
        Ok(())
    }

    #[test]
    fn load_reads_state_from_disk() -> Result<(), Box<dyn std::error::Error>> {
        let cwd = tempfile::tempdir()?;
        let path = cwd.path().join(DIR_NAME).join("game");
        fs::create_dir_all(path.join(ASSETS))?;
        let load = || Install::load_from_dir(cwd.path(), OsStr::new("game"));
        assert_eq!(load()?.state, State::MissingExecutable);
        assert!(!load()?.can_launch());

        // not a PE file, the version is unknown without the assets file
        fs::write(path.join(GAME_DLL), b"")?;
        assert_eq!(load()?.state, State::UnknownVersion);

        fs::write(path.join(ASSETS).join("version-1.21.5.txt"), b"")?;
        let game_version = "1.21.5".to_string();
        assert_eq!(load()?.state, State::Valid { game_version });
        Ok(())
    }
}
