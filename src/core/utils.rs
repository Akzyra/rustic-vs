use crate::core::{install, instance};
use std::{
    fs, io,
    path::Path,
    process::{Command, Stdio},
};

/// Creates the folders the app stores its data in.
pub fn ensure_data_dirs(cwd: &Path) -> io::Result<()> {
    [install::DIR_NAME, instance::DIR_NAME]
        .iter()
        .try_for_each(|dir| fs::create_dir_all(cwd.join(dir)))
}

pub fn get_folder_size(path: &Path) -> Option<String> {
    fs_extra::dir::get_size(path)
        .map(|size| humansize::format_size(size, humansize::BINARY))
        .ok()
}

pub fn launch_game(game_path: &Path, data_path: &Path) -> std::io::Result<u32> {
    // TODO: exe detection, linux
    let exe_path = game_path.join(crate::core::install::GAME_EXE);
    let mut cmd = Command::new(exe_path);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // setup
        .current_dir(game_path)
        .arg("--dataPath")
        .arg(data_path);

    #[cfg(unix)]
    {
        todo!("add linux dotnet launch"); // see https://wiki.vintagestory.at/Installing_the_game_on_Linux

        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0000_0200); // CREATE_NEW_PROCESS_GROUP
    }

    let child = cmd.spawn()?;
    Ok(child.id())
}
