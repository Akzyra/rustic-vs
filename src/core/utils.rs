use crate::core::{install, instance};
use std::{fs, io, path::Path, process::Stdio};

/// keeps the game out of the console group of this app, so Ctrl+C here does not stop it
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
/// own process group with the child's pid as id
#[cfg(unix)]
const NEW_PROCESS_GROUP: i32 = 0;

/// Creates the folders the app stores its data in.
pub fn ensure_data_dirs(cwd: &Path) -> io::Result<()> {
    [install::DIR_NAME, instance::DIR_NAME]
        .iter()
        .try_for_each(|dir| fs::create_dir_all(cwd.join(dir)))
}

/// only the rough size of game data matters
const SIZE_DECIMALS: usize = 0;

/// Size in binary units without decimals, like "571 MiB".
pub fn format_size(bytes: u64) -> String {
    humansize::format_size(bytes, humansize::BINARY.decimal_places(SIZE_DECIMALS))
}

pub fn get_folder_size(path: &Path) -> Option<String> {
    fs_extra::dir::get_size(path).map(format_size).ok()
}

/// Starts the game detached, it keeps running when this app exits. Returns its pid.
pub fn launch_game(game_path: &Path, data_path: &Path) -> io::Result<u32> {
    let mut cmd = install::game_command(game_path)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no game executable found"))?;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .current_dir(game_path)
        .arg("--dataPath")
        .arg(data_path);

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(NEW_PROCESS_GROUP);
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP);
    }

    let child = cmd.spawn().map_err(|e| {
        // a missing runtime only shows as "file not found" otherwise
        let program = cmd.get_program().to_string_lossy();
        if e.kind() == io::ErrorKind::NotFound && install::RUNTIMES.contains(&&*program) {
            io::Error::new(
                e.kind(),
                format!("`{program}` not found, install it to run this game version: {e}"),
            )
        } else {
            e
        }
    })?;
    Ok(child.id())
}
