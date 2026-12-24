use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

static FOLDER: OnceLock<Option<PathBuf>> = OnceLock::new();
static PARTIAL_FILES: AtomicU64 = AtomicU64::new(0);
static DOWNLOADED: AtomicU64 = AtomicU64::new(0);
static REUSED: AtomicU64 = AtomicU64::new(0);

pub fn open(enabled: bool) -> Option<&'static Path> {
    FOLDER
        .get_or_init(|| enabled.then(default_folder).flatten())
        .as_deref()
}

pub fn remembered(
    key: &str,
    download: impl FnOnce() -> crate::Result<Vec<u8>>,
) -> crate::Result<Vec<u8>> {
    match FOLDER.get().and_then(Option::as_deref) {
        Some(folder) => remembered_in(folder, key, download),
        None => {
            let bytes = download()?;
            DOWNLOADED.fetch_add(bytes.len() as u64, Ordering::Relaxed);
            Ok(bytes)
        }
    }
}

pub fn traffic() -> (u64, u64) {
    (
        DOWNLOADED.load(Ordering::Relaxed),
        REUSED.load(Ordering::Relaxed),
    )
}

fn remembered_in(
    folder: &Path,
    key: &str,
    download: impl FnOnce() -> crate::Result<Vec<u8>>,
) -> crate::Result<Vec<u8>> {
    let file = folder.join(file_name(key));
    if let Ok(bytes) = fs::read(&file) {
        REUSED.fetch_add(bytes.len() as u64, Ordering::Relaxed);
        return Ok(bytes);
    }
    let bytes = download()?;
    DOWNLOADED.fetch_add(bytes.len() as u64, Ordering::Relaxed);
    let partial = file.with_extension(format!(
        "part{}-{}",
        std::process::id(),
        PARTIAL_FILES.fetch_add(1, Ordering::Relaxed)
    ));
    let kept = fs::create_dir_all(folder).is_ok()
        && fs::write(&partial, &bytes).is_ok()
        && fs::rename(&partial, &file).is_ok();
    if !kept {
        let _ = fs::remove_file(&partial);
    }
    Ok(bytes)
}

fn default_folder() -> Option<PathBuf> {
    let under = |variable: &str, path: &[&str]| {
        env::var_os(variable).map(|folder| path.iter().fold(PathBuf::from(folder), |folder, part| folder.join(part)))
    };
    under("OPENSCAPE_CACHE", &[])
        .or_else(|| under("XDG_CACHE_HOME", &["openscape"]))
        .or_else(|| under("LOCALAPPDATA", &["openscape"]))
        .or_else(|| under("HOME", &[".cache", "openscape"]))
}

fn file_name(key: &str) -> String {
    let hash = |seed: u64| {
        key.bytes().fold(seed, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
    };
    format!(
        "{:016x}{:016x}.bin",
        hash(0xcbf2_9ce4_8422_2325),
        hash(0x6c62_272e_07bb_0142)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn empty_folder(name: &str) -> PathBuf {
        let folder = env::temp_dir().join(format!("openscape-cache-test-{name}"));
        let _ = fs::remove_dir_all(&folder);
        folder
    }

    #[test]
    fn a_download_is_kept_and_served_again_without_asking_the_network() {
        let folder = empty_folder("kept");
        let downloads = Cell::new(0);
        let download = || {
            downloads.set(downloads.get() + 1);
            Ok(vec![1, 2, 3])
        };

        let first = remembered_in(&folder, "https://example.org/map?bbox=1,2,3,4", download).unwrap();
        let second = remembered_in(&folder, "https://example.org/map?bbox=1,2,3,4", download).unwrap();

        assert_eq!(first, [1, 2, 3]);
        assert_eq!(second, first);
        assert_eq!(downloads.get(), 1);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn another_request_and_a_failed_download_are_not_served_from_what_is_kept() {
        let folder = empty_folder("apart");
        remembered_in(&folder, "https://example.org/map?bbox=1,2,3,4", || Ok(vec![1])).unwrap();

        let other = remembered_in(&folder, "https://example.org/map?bbox=5,6,7,8", || Ok(vec![2]));
        let failed = remembered_in(&folder, "https://example.org/busy", || Err("busy".into()));
        let retried = remembered_in(&folder, "https://example.org/busy", || Ok(vec![3]));

        assert_eq!(other.unwrap(), [2]);
        assert!(failed.is_err());
        assert_eq!(retried.unwrap(), [3]);
        fs::remove_dir_all(&folder).unwrap();
    }
}
