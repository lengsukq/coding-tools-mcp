use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use crate::platform::{background_command, platform};
use crate::tools::git::{run_git_bytes, terminate_child};

use super::diff::{review_path_excluded, sensitive_path, MAX_FILE_BYTES};

const REVIEW_GIT_TIMEOUT: Duration = Duration::from_secs(10);
const REVIEW_GIT_PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const REVIEW_GIT_BATCH_TIMEOUT: Duration = Duration::from_secs(20);
const REVIEW_GIT_MAX_STDOUT_BYTES: usize = 8 * 1024 * 1024;
const REVIEW_GIT_POLL_INTERVAL: Duration = Duration::from_millis(50);
const GIT_ROOT_CACHE_TTL: Duration = Duration::from_secs(60);
const GIT_ROOT_CACHE_MAX_ENTRIES: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DotGitStamp {
    is_dir: bool,
    len: u64,
    modified: Option<SystemTime>,
}

struct CachedGitRootEntry {
    checked_at: Instant,
    stamp: Option<DotGitStamp>,
    is_root: bool,
}

fn dot_git_stamp(path: &Path) -> Option<Option<DotGitStamp>> {
    if let Ok(meta) = fs::metadata(path.join(".git")) {
        return Some(Some(DotGitStamp {
            is_dir: meta.is_dir(),
            len: meta.len(),
            modified: meta.modified().ok(),
        }));
    }
    if path.join("HEAD").is_file() && path.join("objects").is_dir() {
        return Some(None);
    }
    None
}

pub fn direct_git_repositories(workspace_root: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(workspace_root) else {
        return Vec::new();
    };
    let mut repositories = entries
        .flatten()
        .filter_map(|entry| {
            let file_type = entry.file_type().ok()?;
            if !file_type.is_dir() {
                return None;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if review_path_excluded(&name) {
                return None;
            }
            let path = entry.path();
            is_git_repository_root(&path).then_some((name, path))
        })
        .collect::<Vec<_>>();
    repositories.sort_by(|left, right| left.0.cmp(&right.0));
    repositories
}

pub(super) fn git_repo_changes(
    repo_root: &Path,
    ignored_prefixes: &[String],
) -> Result<Vec<(String, String, String)>, String> {
    let output = run_git_bytes(
        repo_root,
        &["diff", "--name-status", "-z", "-M", "HEAD", "--", "."],
        REVIEW_GIT_TIMEOUT,
        REVIEW_GIT_MAX_STDOUT_BYTES,
    )?;
    if !output.success {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let fields = output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    let mut changes = Vec::<(String, String, String)>::new();
    let mut i = 0;
    while i < fields.len() {
        let status = String::from_utf8_lossy(fields[i]).to_string();
        i += 1;
        if status.starts_with('R') || status.starts_with('C') {
            if i + 1 >= fields.len() {
                break;
            }
            let old = String::from_utf8_lossy(fields[i]).to_string();
            let new = String::from_utf8_lossy(fields[i + 1]).to_string();
            i += 2;
            changes.push((status, old, new));
        } else {
            if i >= fields.len() {
                break;
            }
            let path = String::from_utf8_lossy(fields[i]).to_string();
            i += 1;
            changes.push((status, path.clone(), path));
        }
    }
    let untracked = run_git_bytes(
        repo_root,
        &["ls-files", "--others", "--exclude-standard", "-z"],
        REVIEW_GIT_TIMEOUT,
        REVIEW_GIT_MAX_STDOUT_BYTES,
    )?;
    if untracked.success {
        for raw in untracked
            .stdout
            .split(|byte| *byte == 0)
            .filter(|part| !part.is_empty())
        {
            let path = String::from_utf8_lossy(raw).to_string();
            changes.push(("A".into(), path.clone(), path));
        }
    }
    Ok(changes
        .into_iter()
        .filter(|(_, old_path, new_path)| {
            !review_path_excluded(old_path)
                && !review_path_excluded(new_path)
                && !ignored_prefixes.iter().any(|prefix| {
                    old_path == prefix
                        || old_path.starts_with(&format!("{prefix}/"))
                        || new_path == prefix
                        || new_path.starts_with(&format!("{prefix}/"))
                })
        })
        .collect())
}

pub(super) fn prefixed_review_path(prefix: &str, path: &str) -> String {
    if prefix.is_empty() {
        path.to_string()
    } else {
        format!("{prefix}/{path}")
    }
}

pub fn is_git_repository_root(path: &Path) -> bool {
    // Most first-level directories are NOT Git repositories. Avoid spawning a
    // Git process for each of them on every workspace status refresh.
    // Linked worktrees use a .git file, and bare repositories have HEAD and
    // objects directly at the root. Both should remain discoverable.
    let Some(stamp) = dot_git_stamp(path) else {
        return false;
    };
    let Ok(actual) = path.canonicalize() else {
        return false;
    };

    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedGitRootEntry>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let now = Instant::now();
    if let Ok(guard) = cache.lock() {
        if let Some(entry) = guard.get(&actual) {
            if entry.stamp == stamp
                && now.saturating_duration_since(entry.checked_at) <= GIT_ROOT_CACHE_TTL
            {
                return entry.is_root;
            }
        }
    }

    let is_root = run_git_bytes(
        &actual,
        &["rev-parse", "--show-toplevel"],
        REVIEW_GIT_PROBE_TIMEOUT,
        64 * 1024,
    )
    .ok()
    .filter(|output| output.success)
    .and_then(|output| {
        let reported = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim().to_string());
        reported.canonicalize().ok()
    })
    .is_some_and(|reported| reported == actual);

    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= GIT_ROOT_CACHE_MAX_ENTRIES && !guard.contains_key(&actual) {
            guard.retain(|_, entry| {
                now.saturating_duration_since(entry.checked_at) <= GIT_ROOT_CACHE_TTL
            });
            if guard.len() >= GIT_ROOT_CACHE_MAX_ENTRIES {
                guard.clear();
            }
        }
        guard.insert(
            actual,
            CachedGitRootEntry {
                checked_at: now,
                stamp,
                is_root,
            },
        );
    }

    is_root
}

/// Read multiple blob contents at `HEAD` in a single `git cat-file --batch`
/// invocation to avoid spawning one `git show` subprocess per changed file.
pub(super) fn git_blobs_at_head(root: &Path, paths: &[&str]) -> HashMap<String, Vec<u8>> {
    git_blobs_at_rev(root, "HEAD", paths)
}

/// Read multiple blob contents at an arbitrary Git revision (`HEAD` or commit OID)
/// in a single `git cat-file --batch` invocation.
pub(super) fn git_blobs_at_rev(root: &Path, rev: &str, paths: &[&str]) -> HashMap<String, Vec<u8>> {
    let mut blobs = HashMap::new();
    let mut seen = HashSet::new();
    let mut batch_paths = Vec::with_capacity(paths.len());

    for &path in paths {
        if !seen.insert(path) {
            continue;
        }
        // Paths containing raw line breaks cannot use the line-delimited batch protocol.
        if path.contains('\n') || path.contains('\r') {
            blobs.insert(path.to_string(), git_blob_at_rev(root, rev, path));
        } else {
            batch_paths.push(path);
        }
    }

    if batch_paths.is_empty() {
        return blobs;
    }

    let Ok(mut child) = background_command("git")
        .args(["cat-file", "--batch"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return blobs;
    };

    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.wait();
        return blobs;
    };
    let Some(stdout) = child.stdout.take() else {
        drop(stdin);
        let _ = child.wait();
        return blobs;
    };

    // Feed stdin concurrently while draining stdout to avoid OS pipe buffer deadlocks.
    // A bounded watchdog terminates stalled `git cat-file` processes so review generation never hangs.
    let child_pid = child.id();
    let batch_done = Arc::new(AtomicBool::new(false));
    let watchdog_done = Arc::clone(&batch_done);
    let watchdog = thread::spawn(move || {
        let deadline = Instant::now() + REVIEW_GIT_BATCH_TIMEOUT;
        while !watchdog_done.load(Ordering::Acquire) {
            if Instant::now() >= deadline {
                let _ = platform().terminate_process_tree(child_pid);
                break;
            }
            thread::sleep(
                REVIEW_GIT_POLL_INTERVAL.min(deadline.saturating_duration_since(Instant::now())),
            );
        }
    });

    let batch_paths_ref = batch_paths.as_slice();
    thread::scope(|scope| {
        let writer = scope.spawn(move || {
            for path in batch_paths_ref {
                if writeln!(stdin, "{rev}:{path}").is_err() {
                    break;
                }
            }
            let _ = stdin.flush();
        });

        let mut reader = BufReader::new(stdout);
        let mut header_buf = Vec::new();
        for &path in batch_paths_ref {
            header_buf.clear();
            let Ok(read) = reader.read_until(b'\n', &mut header_buf) else {
                break;
            };
            if read == 0 {
                break;
            }
            let header = String::from_utf8_lossy(&header_buf);
            let Some((obj_type, size)) =
                parse_cat_file_header(header.trim_end_matches(['\r', '\n']))
            else {
                continue;
            };
            let Ok(content) = read_cat_file_body(&mut reader, size) else {
                break;
            };
            if obj_type == "blob" {
                blobs.insert(path.to_string(), content);
            }
        }

        drop(reader);
        let _ = writer.join();
    });

    batch_done.store(true, Ordering::Release);
    let _ = watchdog.join();
    if child.try_wait().ok().flatten().is_none() {
        terminate_child(&mut child);
    }
    blobs
}

fn parse_cat_file_header(header: &str) -> Option<(&str, u64)> {
    let mut parts = header.split(' ');
    let oid = parts.next()?;
    let obj_type = parts.next()?;
    let size = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if oid.len() < 40 || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    if !matches!(obj_type, "blob" | "tree" | "commit" | "tag") {
        return None;
    }
    let size = size.parse::<u64>().ok()?;
    Some((obj_type, size))
}

fn read_cat_file_body<R: Read>(reader: &mut R, size: u64) -> io::Result<Vec<u8>> {
    // Retain at most MAX_FILE_BYTES + 1 bytes so oversized blobs still trigger
    // "File too large to render" redaction without allocating unbounded memory.
    let capture_limit = (MAX_FILE_BYTES + 1) as u64;
    let capture_len = size.min(capture_limit) as usize;
    let mut content = vec![0u8; capture_len];
    reader.read_exact(&mut content)?;

    let remaining = size.saturating_sub(capture_len as u64);
    if remaining > 0 {
        io::copy(&mut reader.by_ref().take(remaining), &mut io::sink())?;
    }

    // Consume the single LF separator emitted by `git cat-file --batch` after each object.
    let mut separator = [0u8; 1];
    reader.read_exact(&mut separator)?;
    Ok(content)
}

fn git_blob_at_rev(root: &Path, rev: &str, path: &str) -> Vec<u8> {
    let spec = format!("{rev}:{path}");
    run_git_bytes(
        root,
        &["show", spec.as_str()],
        REVIEW_GIT_TIMEOUT,
        MAX_FILE_BYTES + 1,
    )
    .ok()
    .filter(|output| output.success)
    .map(|output| output.stdout)
    .unwrap_or_default()
}

pub(super) struct GitWorktreePaths {
    pub(super) head: Option<String>,
    pub(super) dirty_files: BTreeSet<String>,
    pub(super) untracked_dirs: Vec<String>,
}

/// Inspect `HEAD` OID, dirty tracked paths, and top-level untracked entries in a single
/// `git status --porcelain=v2 --branch -z --untracked-files=normal` invocation so
/// un-gitignored build directories (e.g. `.build/`) collapse to a single directory token
/// and `git rev-parse HEAD` does not need a separate subprocess.
pub(super) fn git_porcelain_v2_worktree(root: &Path) -> Option<GitWorktreePaths> {
    let output = run_git_bytes(
        root,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=normal",
        ],
        REVIEW_GIT_TIMEOUT,
        REVIEW_GIT_MAX_STDOUT_BYTES,
    )
    .ok()?;
    if !output.success {
        return None;
    }

    let mut head = None;
    let mut dirty_files = BTreeSet::new();
    let mut untracked_dirs = Vec::new();
    let tokens: Vec<&[u8]> = output
        .stdout
        .split(|&byte| byte == 0)
        .filter(|token| !token.is_empty())
        .collect();

    let mut i = 0;
    while i < tokens.len() {
        let entry = String::from_utf8_lossy(tokens[i]);
        i += 1;

        if let Some(oid) = entry.strip_prefix("# branch.oid ") {
            let trimmed = oid.trim();
            if !trimmed.is_empty() && trimmed != "(initial)" {
                head = Some(trimmed.to_string());
            }
            continue;
        }
        if entry.starts_with("# ") {
            continue;
        }

        if let Some(raw_path) = entry.strip_prefix("? ") {
            let normalized = raw_path.replace('\\', "/");
            if let Some(dir) = normalized.strip_suffix('/') {
                if !dir.is_empty() && !review_path_excluded(dir) && !sensitive_path(dir) {
                    untracked_dirs.push(dir.to_string());
                }
            } else if !review_path_excluded(&normalized) && !sensitive_path(&normalized) {
                dirty_files.insert(normalized);
            }
        } else if entry.starts_with("1 ") {
            if let Some(path) = entry.splitn(9, ' ').nth(8) {
                let normalized = path.replace('\\', "/");
                if !review_path_excluded(&normalized) && !sensitive_path(&normalized) {
                    dirty_files.insert(normalized);
                }
            }
        } else if entry.starts_with("2 ") {
            let new_path = entry.splitn(10, ' ').nth(9).map(|p| p.replace('\\', "/"));
            let orig_path = tokens
                .get(i)
                .map(|raw| String::from_utf8_lossy(raw).replace('\\', "/"));
            if i < tokens.len() {
                i += 1;
            }
            for path in [new_path, orig_path].into_iter().flatten() {
                if !review_path_excluded(&path) && !sensitive_path(&path) {
                    dirty_files.insert(path);
                }
            }
        } else if entry.starts_with("u ") {
            if let Some(path) = entry.splitn(11, ' ').nth(10) {
                let normalized = path.replace('\\', "/");
                if !review_path_excluded(&normalized) && !sensitive_path(&normalized) {
                    dirty_files.insert(normalized);
                }
            }
        }
    }

    Some(GitWorktreePaths {
        head,
        dirty_files,
        untracked_dirs,
    })
}

pub(super) fn git_diff_names_between_revs(
    root: &Path,
    before_rev: &str,
    after_rev: &str,
) -> Vec<String> {
    let Ok(output) = run_git_bytes(
        root,
        &["diff", "--name-only", "-z", before_rev, after_rev],
        REVIEW_GIT_TIMEOUT,
        REVIEW_GIT_MAX_STDOUT_BYTES,
    ) else {
        return Vec::new();
    };
    if !output.success {
        return Vec::new();
    }
    output
        .stdout
        .split(|&byte| byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).replace('\\', "/"))
        .filter(|path| !review_path_excluded(path) && !sensitive_path(path))
        .collect()
}

pub(super) fn git_head(root: &Path) -> Option<String> {
    run_git_bytes(
        root,
        &["rev-parse", "HEAD"],
        REVIEW_GIT_PROBE_TIMEOUT,
        64 * 1024,
    )
    .ok()
    .filter(|out| out.success)
    .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
}
