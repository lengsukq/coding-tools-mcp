use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::platform::platform;

/// Maximum size of a single runtime/MCP/tunnel log file before rotating to `.old`.
pub(crate) const MAX_LOG_FILE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_CACHED_LOG_HANDLES: usize = 16;
const LOG_STAT_CHECK_INTERVAL: u32 = 64;

struct CachedLogHandle {
    file: File,
    approx_bytes: u64,
    writes_since_check: u32,
    #[cfg(unix)]
    ino: u64,
}

static LOG_HANDLES: OnceLock<Mutex<HashMap<PathBuf, CachedLogHandle>>> = OnceLock::new();

fn log_handles() -> &'static Mutex<HashMap<PathBuf, CachedLogHandle>> {
    LOG_HANDLES.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn log_dir_for_profile(profile_id: &str) -> PathBuf {
    platform()
        .app_config_dir()
        .map(|home| home.join("logs").join(profile_id))
        .unwrap_or_else(|_| PathBuf::from("logs").join(profile_id))
}

/// Rotate `path` to `<path>.old` once it reaches `MAX_LOG_FILE_BYTES`, keeping
/// at most one archived generation so long-running sessions never fill disk.
pub(crate) fn rotate_log_if_needed(path: &Path) {
    rotate_log_if_exceeds(path, MAX_LOG_FILE_BYTES);
}

fn rotate_log_if_exceeds(path: &Path, max_bytes: u64) {
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    if meta.len() < max_bytes {
        return;
    }
    let backup = PathBuf::from(format!("{}.old", path.display()));
    let _ = std::fs::remove_file(&backup);
    let _ = std::fs::rename(path, &backup);
}

fn open_log_handle(log_dir: &Path, path: &Path) -> Option<CachedLogHandle> {
    if std::fs::create_dir_all(log_dir).is_err() {
        return None;
    }
    rotate_log_if_needed(path);
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok();
    let approx_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    #[cfg(unix)]
    let ino = {
        use std::os::unix::fs::MetadataExt;
        meta.as_ref().map(|m| m.ino()).unwrap_or(0)
    };
    Some(CachedLogHandle {
        file,
        approx_bytes,
        writes_since_check: 0,
        #[cfg(unix)]
        ino,
    })
}

fn handle_still_valid(path: &Path, handle: &mut CachedLogHandle, incoming_len: u64) -> bool {
    if handle.approx_bytes.saturating_add(incoming_len) >= MAX_LOG_FILE_BYTES {
        return false;
    }
    if handle.writes_since_check < LOG_STAT_CHECK_INTERVAL {
        return true;
    }
    handle.writes_since_check = 0;
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if handle.ino != 0 && meta.ino() != handle.ino {
            return false;
        }
    }
    handle.approx_bytes = meta.len();
    handle.approx_bytes.saturating_add(incoming_len) < MAX_LOG_FILE_BYTES
}

/// Append one or more pre-formatted lines (each terminated with `\n`) to a profile log,
/// reusing an open file descriptor and sampling rotation metadata to avoid per-RPC
/// `create_dir_all` + `stat` + `open` + `close` overhead.
pub fn append_profile_log_block(profile_id: &str, file_name: &str, block: &str) {
    if block.is_empty() {
        return;
    }
    let log_dir = log_dir_for_profile(profile_id);
    let path = log_dir.join(file_name);
    let bytes = block.as_bytes();
    let incoming_len = bytes.len() as u64;

    let mut handles = log_handles()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    let needs_reopen = match handles.get_mut(&path) {
        Some(handle) => !handle_still_valid(&path, handle, incoming_len),
        None => true,
    };
    if needs_reopen {
        handles.remove(&path);
        if handles.len() >= MAX_CACHED_LOG_HANDLES {
            handles.clear();
        }
        if let Some(fresh) = open_log_handle(&log_dir, &path) {
            handles.insert(path.clone(), fresh);
        } else {
            return;
        }
    }

    if let Some(handle) = handles.get_mut(&path) {
        if handle.file.write_all(bytes).is_ok() {
            handle.approx_bytes = handle.approx_bytes.saturating_add(incoming_len);
            handle.writes_since_check = handle.writes_since_check.saturating_add(1);
            return;
        }
    }

    // Write failed on cached descriptor (e.g. invalidated fd): reopen once and retry.
    handles.remove(&path);
    if let Some(mut fresh) = open_log_handle(&log_dir, &path) {
        if fresh.file.write_all(bytes).is_ok() {
            fresh.approx_bytes = fresh.approx_bytes.saturating_add(incoming_len);
            fresh.writes_since_check = 1;
            handles.insert(path, fresh);
        }
    }
}

pub fn append_profile_log(profile_id: &str, file_name: &str, line: &str) {
    let mut block = String::with_capacity(line.len() + 1);
    block.push_str(line);
    block.push('\n');
    append_profile_log_block(profile_id, file_name, &block);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_log_file_when_exceeding_size_limit() {
        let dir = tempfile::tempdir().expect("tempdir");
        let log_path = dir.path().join("mcp-requests.log");
        std::fs::write(&log_path, "0123456789").expect("write");

        rotate_log_if_exceeds(&log_path, 8);

        assert!(!log_path.exists());
        let backup = PathBuf::from(format!("{}.old", log_path.display()));
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), "0123456789");
    }
}
