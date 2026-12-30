use crate::vs::{Progress, UnpackError, is_cancelled};
use inno::Inno;
use log;
use std::fs;
use std::fs::File;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

const APP_NAME: &str = "Vintage Story";
const APP_PUBLISHER: &str = "Anego Systems";
/// destination prefix of files that belong to the game folder
const APP_DIR_PREFIX: &str = "{app}";

pub fn unpack_inno<F>(
    inno_path: &Path,
    out_path: &Path,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<(), UnpackError>
where
    F: FnMut(Progress),
{
    let start_time = Instant::now();
    let inno_file = File::open(inno_path)?;
    let mut inno = Inno::new(inno_file)?;
    let header = inno.header();
    log::info!("unpacking file {}", inno_path.display());
    if header.app_name() != Some(APP_NAME) || header.app_publisher() != Some(APP_PUBLISHER) {
        return Err(UnpackError::UnexpectedInstaller(format!(
            "{:?} by {:?}",
            header.app_name(),
            header.app_publisher()
        )));
    }

    on_progress(Progress {
        current_file: "parsing archive...".to_string(),
        ..Default::default()
    });

    let files_total = inno.file_locations().len() as u64;
    let bytes_total = inno
        .file_locations()
        .iter()
        .map(|e| e.uncompressed_size())
        .sum();

    let mut files_written: u64 = 0;
    let mut bytes_written: u64 = 0;

    let files = inno.filtered_files(|ee| {
        ee.file()
            .destination()
            .is_some_and(|dest| dest.starts_with(APP_DIR_PREFIX))
    });
    for file in files {
        if is_cancelled(cancel) {
            return Err(UnpackError::Cancelled);
        }
        let (ee, bytes) = file?;
        let rel_path_str = ee.file().normalized_destination().ok_or_else(|| {
            UnpackError::UnsupportedFile(format!("destination {:?}", ee.file().destination()))
        })?;

        let path = out_path.join(&rel_path_str);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, &bytes)?;

        let elapsed_secs = start_time.elapsed().as_secs();
        let speed_bps = bytes_written.checked_div(elapsed_secs).unwrap_or(0);

        on_progress(Progress {
            current_file: rel_path_str,
            files_total,
            files_written,
            bytes_total,
            bytes_written,
            elapsed_secs,
            speed_bps,
        });

        bytes_written += ee.file_location().file().size();
        files_written += 1;
    }

    let elapsed_secs = start_time.elapsed().as_secs();
    let speed_bps = bytes_written.checked_div(elapsed_secs).unwrap_or(0);

    // we only unpack {app} files, but we do not know how many are skipped
    // to get 100% when done we "fix" it with "files_total: files_written"
    on_progress(Progress {
        current_file: "DONE".to_string(),
        files_total: files_written,
        files_written,
        bytes_total,
        bytes_written,
        elapsed_secs,
        speed_bps,
    });
    log::info!(
        "unpacked {} files, {} bytes, {} sec",
        files_written,
        bytes_written,
        elapsed_secs
    );
    Ok(())
}
