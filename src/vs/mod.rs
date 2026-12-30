use crate::vs::api::DownloadInfo;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};
use std::{env, fs, io};
use thiserror::Error;

pub mod api;
pub mod html;
pub mod moddb;

pub mod inno;
pub mod tar;

#[derive(Error, Debug)]
pub enum UnpackError {
    #[error("file operation failed: {0}")]
    Io(#[from] io::Error),

    #[error("inno unpack failed: {0}")]
    Inno(#[from] ::inno::error::InnoError),

    #[error("cannot handle {0}")]
    UnsupportedFile(String),

    #[error("unexpected installer: {0}")]
    UnexpectedInstaller(String),

    #[error("cancelled")]
    Cancelled,
}

#[derive(Error, Debug)]
pub enum DownloadError {
    #[error("file operation failed: {0}")]
    Io(#[from] io::Error),

    #[error("request failed: {0}")]
    Request(#[from] reqwest::Error),

    #[error("cancelled")]
    Cancelled,
}

/// Suffix of an unfinished download, renamed to the archive name once complete.
pub const PARTIAL_SUFFIX: &str = ".part";
/// chunk size for downloading and hashing
const BUFFER_SIZE: usize = 128 * 1024;
/// Windows installer, an Inno Setup exe
const INNO_EXTENSION: &str = ".exe";
/// Linux and macOS game archive
const TAR_GZ_EXTENSION: &str = ".tar.gz";
/// the version is the last part of names like `vs_client_linux-x64_1.21.5.tar.gz`
const VERSION_SEPARATOR: char = '_';

/// File name without its extension, `None` unless it is an installer or game archive.
fn archive_stem(path: &Path) -> Option<&str> {
    let file_name = path.file_name()?.to_str()?;
    [INNO_EXTENSION, TAR_GZ_EXTENSION]
        .into_iter()
        .find_map(|extension| file_name.strip_suffix(extension))
}

/// The file is an installer or game archive [`unpack_vs`] handles.
pub fn is_archive(path: &Path) -> bool {
    archive_stem(path).is_some()
}

/// Game version in the name of an installer or game archive.
pub fn archive_version(path: &Path) -> Option<&str> {
    archive_stem(path)?
        .rsplit(VERSION_SEPARATOR)
        .next()
        .filter(|version| version.starts_with(|c: char| c.is_ascii_digit()))
}

/// Folder of downloaded archives, stable per user as long as the temp env vars are.
pub fn cache_dir() -> PathBuf {
    env::temp_dir().join(crate::NAME)
}

/// Deletes cached archives last modified before `max_age`, or all with `None`.
/// Returns the number of deleted files.
pub fn clear_cache(max_age: Option<Duration>) -> io::Result<usize> {
    let dir = cache_dir();
    if !dir.exists() {
        return Ok(0);
    }
    let cutoff = max_age.and_then(|age| SystemTime::now().checked_sub(age));
    let deleted = fs::read_dir(&dir)?
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|ft| ft.is_file()))
        .filter(|entry| {
            cutoff.is_none_or(|cutoff| {
                entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .is_ok_and(|modified| modified < cutoff)
            })
        })
        .filter(|entry| {
            fs::remove_file(entry.path())
                .inspect_err(|e| log::warn!("deleting {} failed: {e}", entry.path().display()))
                .is_ok()
        })
        .count();
    log::info!("deleted {deleted} cached files from {}", dir.display());
    Ok(deleted)
}

pub(crate) fn is_cancelled(cancel: &AtomicBool) -> bool {
    cancel.load(Ordering::Relaxed)
}

/// Step of `download_vs` a progress update belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadStage {
    /// hashing a cached archive
    Verifying,
    Downloading,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Progress {
    pub current_file: String,
    pub files_total: u64,
    pub files_written: u64,
    pub bytes_total: u64,
    pub bytes_written: u64,
    pub elapsed_secs: u64,
    pub speed_bps: u64,
}

pub fn unpack_vs<F>(
    archive_path: &Path,
    out_path: &Path,
    cancel: &AtomicBool,
    on_progress: F,
) -> Result<(), UnpackError>
where
    F: FnMut(Progress),
{
    let Some(file_name) = archive_path.file_name().and_then(|s| s.to_str()) else {
        return Err(UnpackError::UnsupportedFile(format!(
            "filename {:?}",
            archive_path.file_name()
        )));
    };

    if file_name.ends_with(INNO_EXTENSION) {
        inno::unpack_inno(archive_path, out_path, cancel, on_progress)
    } else if file_name.ends_with(TAR_GZ_EXTENSION) {
        tar::unpack_tar(archive_path, out_path, cancel, on_progress)
    } else {
        Err(UnpackError::UnsupportedFile(format!(
            "extension {:?}",
            file_name
        )))
    }
}

pub fn download_vs<F>(
    download_info: &DownloadInfo,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<PathBuf, DownloadError>
where
    F: FnMut(DownloadStage, Progress),
{
    let start_time = Instant::now();
    let temp_dir = cache_dir();
    fs::create_dir_all(&temp_dir)?;

    // a cached archive is only used if its hash matches
    let temp_file = temp_dir.join(&download_info.filename);
    if temp_file.exists() {
        let md5sum = hash_file(&temp_file, cancel, |progress| {
            on_progress(DownloadStage::Verifying, progress)
        })?;
        if md5sum == download_info.md5 {
            log::info!("using cache for {}", download_info.filename);
            return Ok(temp_file);
        }
        log::info!("cached {} has a wrong hash", download_info.filename);
    }

    log::info!(
        "downloading {} to {}",
        download_info.filename,
        temp_dir.display()
    );

    let client = reqwest::blocking::Client::builder()
        .user_agent(crate::USER_AGENT)
        .build()?;

    let mut resp = client
        .get(&download_info.urls.cdn)
        .send()?
        .error_for_status()?;
    let bytes_total = resp.content_length().unwrap_or_default();

    on_progress(
        DownloadStage::Downloading,
        Progress {
            current_file: download_info.filename.clone(),
            files_total: 1,
            files_written: 0,
            bytes_total,
            bytes_written: 0,
            ..Default::default()
        },
    );

    // write to a partial file, so an aborted download is never taken as cached
    let partial_file = temp_dir.join(format!("{}{PARTIAL_SUFFIX}", download_info.filename));
    let streamed = (|| -> Result<u64, DownloadError> {
        let mut writer = BufWriter::new(File::create(&partial_file)?);
        let mut buf = vec![0u8; BUFFER_SIZE];
        let mut bytes_written = 0u64;
        loop {
            if is_cancelled(cancel) {
                return Err(DownloadError::Cancelled);
            }
            let n = resp.read(&mut buf)?;
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n])?;

            bytes_written += n as u64;
            on_progress(
                DownloadStage::Downloading,
                Progress {
                    current_file: download_info.filename.clone(),
                    files_total: 1,
                    files_written: 0,
                    bytes_total,
                    bytes_written,
                    ..Default::default()
                },
            );
        }
        writer.flush()?;
        Ok(bytes_written)
    })();
    let bytes_written = streamed
        .and_then(|bytes_written| {
            fs::rename(&partial_file, &temp_file)?;
            Ok(bytes_written)
        })
        .inspect_err(|_| {
            if let Err(e) = fs::remove_file(&partial_file) {
                log::warn!("removing {} failed: {e}", partial_file.display());
            }
        })?;

    on_progress(
        DownloadStage::Downloading,
        Progress {
            current_file: format!("DONE {}", download_info.filename),
            files_total: 1,
            files_written: 1,
            bytes_total,
            bytes_written,
            ..Default::default()
        },
    );

    let elapsed_secs = start_time.elapsed().as_secs();
    log::info!("downloaded {} bytes, {} sec", bytes_written, elapsed_secs);
    Ok(temp_file)
}

/// MD5 of the file as lowercase hex, read in chunks with progress.
fn hash_file<F>(
    path: &Path,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<String, DownloadError>
where
    F: FnMut(Progress),
{
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let current_file = file_name;
    let mut file = File::open(path)?;
    let bytes_total = file.metadata()?.len();
    let mut context = md5::Context::new();
    let mut buf = vec![0u8; BUFFER_SIZE];
    let mut bytes_read = 0u64;
    loop {
        if is_cancelled(cancel) {
            return Err(DownloadError::Cancelled);
        }
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        context.consume(&buf[..n]);
        bytes_read += n as u64;
        on_progress(Progress {
            current_file: current_file.clone(),
            files_total: 1,
            files_written: 0,
            bytes_total,
            bytes_written: bytes_read,
            ..Default::default()
        });
    }
    Ok(format!("{:x}", context.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// game archive as the Linux downloads have it, all files in one top folder
    fn write_tar_gz(path: &Path, files: &[(&str, &[u8])]) -> io::Result<()> {
        let mut tar = ::tar::Builder::new(GzEncoder::new(File::create(path)?, Compression::fast()));
        files.iter().try_for_each(|(name, data)| {
            let mut header = ::tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, format!("vintagestory/{name}"), *data)
        })?;
        tar.into_inner()?.finish()?;
        Ok(())
    }

    #[test]
    fn tar_unpacks_without_top_folder() -> TestResult {
        let dir = tempfile::tempdir()?;
        let archive = dir.path().join("vs_client.tar.gz");
        write_tar_gz(
            &archive,
            &[("Vintagestory", b"bin"), ("assets/version-1.0.0.txt", b"")],
        )?;
        let out = dir.path().join("out");
        let mut last = Progress::default();
        unpack_vs(&archive, &out, &AtomicBool::new(false), |progress| {
            last = progress
        })?;
        assert_eq!(fs::read(out.join("Vintagestory"))?, b"bin");
        assert!(out.join("assets").join("version-1.0.0.txt").is_file());
        assert_eq!((last.files_written, last.files_total), (2, 2));
        Ok(())
    }

    #[test]
    fn cancelled_unpack_stops() -> TestResult {
        let dir = tempfile::tempdir()?;
        let archive = dir.path().join("vs_client.tar.gz");
        write_tar_gz(&archive, &[("Vintagestory", b"bin")])?;
        let result = unpack_vs(
            &archive,
            &dir.path().join("out"),
            &AtomicBool::new(true),
            |_| {},
        );
        assert!(matches!(result, Err(UnpackError::Cancelled)));
        Ok(())
    }

    #[test]
    fn unknown_archive_is_unsupported() {
        let result = unpack_vs(
            Path::new("vs.zip"),
            Path::new("out"),
            &AtomicBool::new(false),
            |_| {},
        );
        assert!(matches!(result, Err(UnpackError::UnsupportedFile(_))));
    }

    #[test]
    fn version_from_archive_name() {
        let version = |name: &'static str| archive_version(Path::new(name));
        assert_eq!(version("vs_install_win-x64_1.21.5.exe"), Some("1.21.5"));
        assert_eq!(
            version("vs_client_linux-x64_1.22.0-rc.1.tar.gz"),
            Some("1.22.0-rc.1")
        );
        assert_eq!(version("vintagestory.tar.gz"), None);
        assert_eq!(version("vs_install_1.21.5.zip"), None);
        assert!(is_archive(Path::new("setup.exe")));
        assert!(!is_archive(Path::new("vs_1.21.5.tar")));
    }

    #[test]
    fn hash_matches_md5sum() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("archive");
        // larger than one buffer, hashed in several chunks
        fs::write(&path, vec![b'a'; BUFFER_SIZE + 1])?;
        let expected = format!("{:x}", md5::compute(vec![b'a'; BUFFER_SIZE + 1]));
        assert_eq!(hash_file(&path, &AtomicBool::new(false), |_| {})?, expected);
        Ok(())
    }
}
