use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// game argument with the instance folder, also set by the launcher
const DATA_PATH_ARG: &str = "--dataPath";

/// Finds running games by their `--dataPath` argument.
/// Works for detached games and games started outside the app, on every platform:
/// on Linux the game may run as `dotnet Vintagestory.dll`, so the process name is not used.
pub struct GameMonitor {
    system: System,
}

impl GameMonitor {
    pub fn new() -> Result<Self, sysinfo::Error> {
        Ok(Self {
            system: System::new()?,
        })
    }

    /// Data paths of all running games, canonicalized.
    pub fn running_data_paths(&mut self) -> Vec<PathBuf> {
        // command lines do not change, read them once per process
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cmd(UpdateKind::OnlyIfNotSet)
                .without_tasks(),
        );
        self.system
            .processes()
            .values()
            .filter_map(|process| data_path_arg(process.cmd()))
            .filter_map(|path| fs::canonicalize(path).ok())
            .collect()
    }
}

/// Value of `--dataPath <path>` or `--dataPath=<path>`.
fn data_path_arg(cmd: &[OsString]) -> Option<&Path> {
    cmd.iter().enumerate().find_map(|(i, arg)| {
        let arg = arg.to_str()?;
        if arg == DATA_PATH_ARG {
            cmd.get(i + 1).map(Path::new)
        } else {
            arg.strip_prefix(DATA_PATH_ARG)?
                .strip_prefix('=')
                .map(Path::new)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn data_path_separate_value() {
        let cmd = args(&["Vintagestory.exe", "--dataPath", "C:/vs/instances/a"]);
        assert_eq!(data_path_arg(&cmd), Some(Path::new("C:/vs/instances/a")));
    }

    #[test]
    fn data_path_with_equals_under_dotnet() {
        let cmd = args(&[
            "dotnet",
            "Vintagestory.dll",
            "--dataPath=/home/u/vs/instances/a",
        ]);
        assert_eq!(
            data_path_arg(&cmd),
            Some(Path::new("/home/u/vs/instances/a"))
        );
    }

    #[test]
    fn no_data_path() {
        assert_eq!(data_path_arg(&args(&["Vintagestory.exe"])), None);
        assert_eq!(data_path_arg(&args(&["x", "--dataPath"])), None);
        assert_eq!(data_path_arg(&args(&["x", "--dataPathX"])), None);
    }
}
