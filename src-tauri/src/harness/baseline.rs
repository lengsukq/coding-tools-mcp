use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

use crate::tools::git::run_git_bytes;
use crate::util::fs::{build_workspace_walker, is_default_excluded_os, WorkspaceWalkOptions};

use super::model::{BaselineEntry, ProjectBaseline};

const MAX_BASELINE_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_BASELINE_VISITED_ENTRIES: usize = 30_000;
const MAX_BASELINE_FILES: usize = 10_000;
const MAX_BASELINE_TOTAL_BYTES: u64 = 128 * 1024 * 1024;
const MAX_HASH_CACHE_ENTRIES: usize = 16_384;
const BINARY_SNIFF_BYTES: usize = 8 * 1024;
const STREAM_READ_BUFFER_BYTES: usize = 64 * 1024;
const BASELINE_GIT_TIMEOUT: Duration = Duration::from_secs(5);
const BASELINE_GIT_MAX_STDOUT_BYTES: usize = 64 * 1024;
/// Guard window against coarse filesystem mtime granularity (racy-git equivalent).
const RACY_MTIME_WINDOW: Duration = Duration::from_secs(2);

#[derive(Debug, Clone)]
struct CachedFileHash {
    len: u64,
    mtime: SystemTime,
    #[cfg(unix)]
    ino: u64,
    sha256: String,
    is_binary: bool,
}

fn hash_cache() -> &'static Mutex<HashMap<PathBuf, CachedFileHash>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedFileHash>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

#[cfg(test)]
thread_local! {
    static BASELINE_CAPTURE_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static BASELINE_DISK_HASHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static BASELINE_CACHE_HITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn baseline_capture_calls() -> usize {
    BASELINE_CAPTURE_CALLS.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(super) fn reset_baseline_capture_calls() {
    BASELINE_CAPTURE_CALLS.with(|calls| calls.set(0));
    BASELINE_DISK_HASHES.with(|calls| calls.set(0));
    BASELINE_CACHE_HITS.with(|calls| calls.set(0));
}

#[cfg(test)]
pub(super) fn baseline_disk_hashes() -> usize {
    BASELINE_DISK_HASHES.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(super) fn baseline_cache_hits() -> usize {
    BASELINE_CACHE_HITS.with(std::cell::Cell::get)
}

pub(super) fn capture_baseline(root: &Path) -> ProjectBaseline {
    #[cfg(test)]
    BASELINE_CAPTURE_CALLS.with(|calls| calls.set(calls.get() + 1));

    let scan_started_at = SystemTime::now();
    let mut entries = Vec::new();
    let mut read_buf = vec![0u8; STREAM_READ_BUFFER_BYTES];
    let mut visited_entries = 0usize;
    let mut accounted_bytes = 0u64;

    let root_for_filter = root.to_path_buf();
    let mut builder = build_workspace_walker(
        root,
        root,
        WorkspaceWalkOptions {
            include_hidden: true,
            include_ignored: false,
            max_depth: None,
        },
    );
    builder
        .sort_by_file_name(|left, right| left.cmp(right))
        .filter_entry(move |entry| should_visit_entry(entry, &root_for_filter));

    for item in builder.build().filter_map(Result::ok) {
        if item.depth() == 0 {
            continue;
        }
        visited_entries += 1;
        if visited_entries > MAX_BASELINE_VISITED_ENTRIES || entries.len() >= MAX_BASELINE_FILES {
            break;
        }
        if !item.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        let path = item.path();
        let Ok(meta) = item.metadata() else {
            continue;
        };
        let file_len = meta.len();
        if file_len > MAX_BASELINE_FILE_BYTES {
            continue;
        }
        // Account bytes deterministically across cache hits and misses so cold and warm
        // scans always produce the exact same file set and worktree fingerprint.
        if accounted_bytes.saturating_add(file_len) > MAX_BASELINE_TOTAL_BYTES {
            continue;
        }
        let Some((sha256, bytes, is_binary)) =
            resolve_baseline_file_hash(path, &meta, scan_started_at, &mut read_buf)
        else {
            continue;
        };
        accounted_bytes = accounted_bytes.saturating_add(bytes);
        let relative = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        entries.push(BaselineEntry {
            path: relative,
            exists: true,
            is_binary,
            sha256,
            bytes,
        });
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));

    let mut fingerprint = Sha256::new();
    for entry in &entries {
        fingerprint.update(entry.path.as_bytes());
        fingerprint.update(entry.sha256.as_bytes());
        fingerprint.update(entry.bytes.to_le_bytes());
    }
    let (branch, head) = git_branch_and_head(root);
    ProjectBaseline {
        branch,
        head,
        worktree_fingerprint: format!("{:x}", fingerprint.finalize()),
        entries,
        captured_at: timestamp(),
    }
}

fn is_mtime_outside_racy_window(mtime: SystemTime, scan_started_at: SystemTime) -> bool {
    mtime
        .checked_add(RACY_MTIME_WINDOW)
        .is_some_and(|safe_until| safe_until < scan_started_at)
}

#[cfg(unix)]
fn metadata_ino(meta: &fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    meta.ino()
}

fn lookup_cached_hash(
    path: &Path,
    meta: &fs::Metadata,
    scan_started_at: SystemTime,
) -> Option<(String, u64, bool)> {
    let mtime = meta.modified().ok()?;
    if !is_mtime_outside_racy_window(mtime, scan_started_at) {
        return None;
    }
    let len = meta.len();
    #[cfg(unix)]
    let ino = metadata_ino(meta);

    let guard = hash_cache().lock().ok()?;
    let cached = guard.get(path)?;
    #[cfg(unix)]
    let inode_matches = cached.ino == ino;
    #[cfg(not(unix))]
    let inode_matches = true;

    if cached.len == len && cached.mtime == mtime && inode_matches {
        #[cfg(test)]
        BASELINE_CACHE_HITS.with(|hits| hits.set(hits.get() + 1));
        Some((cached.sha256.clone(), cached.len, cached.is_binary))
    } else {
        None
    }
}

fn store_cached_hash(path: &Path, meta: &fs::Metadata, sha256: &str, bytes: u64, is_binary: bool) {
    let Ok(mtime) = meta.modified() else {
        return;
    };
    let entry = CachedFileHash {
        len: bytes,
        mtime,
        #[cfg(unix)]
        ino: metadata_ino(meta),
        sha256: sha256.to_string(),
        is_binary,
    };
    if let Ok(mut guard) = hash_cache().lock() {
        if guard.len() >= MAX_HASH_CACHE_ENTRIES && !guard.contains_key(path) {
            guard.clear();
        }
        guard.insert(path.to_path_buf(), entry);
    }
}

fn resolve_baseline_file_hash(
    path: &Path,
    meta: &fs::Metadata,
    scan_started_at: SystemTime,
    buf: &mut [u8],
) -> Option<(String, u64, bool)> {
    if let Some(hit) = lookup_cached_hash(path, meta, scan_started_at) {
        return Some(hit);
    }
    let (sha256, bytes, is_binary) = hash_baseline_file(path, buf)?;
    #[cfg(test)]
    BASELINE_DISK_HASHES.with(|count| count.set(count.get() + 1));
    store_cached_hash(path, meta, &sha256, bytes, is_binary);
    Some((sha256, bytes, is_binary))
}

pub(super) fn git_branch_and_head(root: &Path) -> (Option<String>, Option<String>) {
    let branch = git_value(root, &["rev-parse", "--abbrev-ref", "HEAD"]);
    if branch.is_none() {
        return (None, None);
    }
    let head = git_value(root, &["rev-parse", "HEAD"]);
    (branch, head)
}

fn should_visit_entry(entry: &ignore::DirEntry, root: &Path) -> bool {
    if entry.depth() == 0 {
        return true;
    }
    let name = entry.file_name();
    if is_default_excluded_os(name) || is_harness_excluded_os(name) {
        return false;
    }
    if let Ok(relative) = entry.path().strip_prefix(root) {
        if is_managed_history_path(relative) {
            return false;
        }
    }
    true
}

fn is_harness_excluded_os(name: &OsStr) -> bool {
    matches!(
        name.to_str(),
        Some(
            ".coding-tools"
                | "Library"
                | "OneDrive"
                | "OneDriveTemp"
                | "AppData"
                | "Windows"
                | "Program Files"
                | "Program Files (x86)"
                | "ProgramData"
                | "$Recycle.Bin"
                | "System Volume Information"
        )
    )
}

fn is_managed_history_path(relative: &Path) -> bool {
    let mut components = relative.components();
    matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(first)), Some(Component::Normal(second)))
            if first == OsStr::new("docs") && second == OsStr::new("history-session")
    )
}

fn hash_baseline_file(path: &Path, buf: &mut [u8]) -> Option<(String, u64, bool)> {
    let file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if metadata.len() > MAX_BASELINE_FILE_BYTES {
        return None;
    }

    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut total_bytes: u64 = 0;
    let mut is_binary = false;
    let mut sniffed: usize = 0;

    loop {
        let read = reader.read(buf).ok()?;
        if read == 0 {
            break;
        }
        total_bytes = total_bytes.saturating_add(read as u64);
        if total_bytes > MAX_BASELINE_FILE_BYTES {
            return None;
        }
        if !is_binary && sniffed < BINARY_SNIFF_BYTES {
            let sniff_len = read.min(BINARY_SNIFF_BYTES - sniffed);
            if buf[..sniff_len].contains(&0) {
                is_binary = true;
            }
            sniffed += sniff_len;
        }
        hasher.update(&buf[..read]);
    }

    Some((format!("{:x}", hasher.finalize()), total_bytes, is_binary))
}

fn git_value(root: &Path, args: &[&str]) -> Option<String> {
    let output = run_git_bytes(
        root,
        args,
        BASELINE_GIT_TIMEOUT,
        BASELINE_GIT_MAX_STDOUT_BYTES,
    )
    .ok()?;
    if !output.success {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!value.is_empty()).then_some(value)
}

pub(super) fn workspace_id(root: &Path) -> String {
    let mut hasher = Sha256::new();
    hasher.update(root.to_string_lossy().as_bytes());
    format!("{:x}", hasher.finalize())[..32].to_string()
}

pub(super) fn timestamp() -> String {
    crate::util::time::unix_now_ms().to_string()
}
