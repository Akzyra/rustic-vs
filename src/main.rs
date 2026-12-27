#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use crate::core::settings::DEFAULT_LOG_LEVEL;
use crate::vs::api::DownloadPlatform;
use std::fs;
use tokio::runtime::Builder;

mod core;
mod ui;
mod vs;

static NAME: &str = env!("CARGO_PKG_NAME");
static NAME_VERSION: &str = concat!(env!("CARGO_PKG_NAME"), "/", env!("CARGO_PKG_VERSION"),);
static USER_AGENT: &str = concat!(
    env!("CARGO_PKG_NAME"),
    "/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/Akzyra/rustic-vs)",
);

pub const LOG_FILE: &str = "rustic.log";
/// log of the previous run, replaced on each start so logs do not grow forever
const OLD_LOG_FILE: &str = "rustic.old.log";

#[rustfmt::skip] 
const PLATFORM: DownloadPlatform = {
    #[cfg(target_os = "windows")]
    { DownloadPlatform::Windows }
    #[cfg(target_os = "linux")]
    { DownloadPlatform::Linux }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    { DownloadPlatform::MacArm64 }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    { DownloadPlatform::MacX64 }
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // a failed rotation (file open in another instance) keeps appending to the current log
    let rotate_error = fs::exists(LOG_FILE)
        .and_then(|exists| {
            if exists {
                fs::rename(LOG_FILE, OLD_LOG_FILE)
            } else {
                Ok(())
            }
        })
        .err();
    // without a log file the app still starts, the UI reports a read-only folder
    let log_file = fern::log_file(LOG_FILE);
    let dispatch = fern::Dispatch::new()
        .format(|out, message, record| {
            out.finish(format_args!(
                "[{} {} {}] {}",
                humantime::format_rfc3339_seconds(std::time::SystemTime::now()),
                record.level(),
                record.target(),
                message
            ))
        })
        .level(log::LevelFilter::Error)
        // the settings lower this at runtime with `log::set_max_level`
        .level_for(env!("CARGO_CRATE_NAME"), log::LevelFilter::Trace)
        .chain(std::io::stdout());
    match log_file {
        Ok(file) => dispatch.chain(file).apply()?,
        Err(e) => {
            dispatch.apply()?;
            log::error!("cannot open {LOG_FILE}: {e}");
        }
    }
    if let Some(e) = rotate_error {
        log::warn!("cannot rename {LOG_FILE} to {OLD_LOG_FILE}: {e}");
    }
    log::set_max_level(DEFAULT_LOG_LEVEL);

    let rt = Builder::new_multi_thread().enable_all().build()?;
    let _rt = rt.enter();

    let cwd = std::env::current_dir()?;
    ui::run(&cwd)?;

    Ok(())
}
