//! Low-overhead `exec_command` change capture.
//!
//! Uses a Git worktree fast path (`git status --porcelain=v2 -z --untracked-files=normal`)
//! whenever the workspace root is a Git repository with a valid `HEAD`, so read-only commands
//! perform zero file-content reads and build directories such as `.build/` are never traversed.
//! Non-Git workspaces fall back to a `.gitignore`-aware, binary-sniffed, budget-bounded scan
//! with racy-mtime protection so unchanged files are not re-read after the command completes.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::SystemTime;

use crate::util::fs::{build_workspace_walker, WorkspaceWalkOptions};

use super::create_patch_review_with_metadata;
use super::diff::{
    file_stat_signature, is_stat_safely_unchanged, read_review_text_file, review_bytes_to_text,
    review_snapshot_entry_allowed, FileStatSignature, ReviewTextRead, MAX_FILE_BYTES,
    MAX_SNAPSHOT_FILES, MAX_SNAPSHOT_TOTAL_BYTES, MAX_SNAPSHOT_VISITED_ENTRIES,
};
use super::git_scan::{
    git_blobs_at_rev, git_diff_names_between_revs, git_porcelain_v2_worktree,
    is_git_repository_root,
};
use super::ReviewLink;

type AffectedFileDiff = (String, String, String, String);

pub enum ExecBeforeSnapshot {
    Git(GitBeforeSnapshot),
    Filesystem(FilesystemBeforeSnapshot),
}

pub struct GitBeforeSnapshot {
    head: String,
    captured_at: SystemTime,
    dirty_files: BTreeMap<String, DirtyBeforeEntry>,
}

struct DirtyBeforeEntry {
    content: ReviewTextRead,
    stat: Option<FileStatSignature>,
}

pub struct FilesystemBeforeSnapshot {
    captured_at: SystemTime,
    files: BTreeMap<String, FilesystemBeforeEntry>,
    non_text_stats: HashMap<String, FileStatSignature>,
}

struct FilesystemBeforeEntry {
    text: String,
    stat: FileStatSignature,
}

enum GitCaptureOutcome {
    Captured(GitBeforeSnapshot),
    Unavailable,
    BudgetExceeded,
}

impl ExecBeforeSnapshot {
    #[cfg(test)]
    pub(super) fn is_git_fast_path(&self) -> bool {
        matches!(self, Self::Git(_))
    }
}

/// Capture the minimal pre-execution state required to diff workspace file mutations caused by
/// `exec_command`. Returns `None` if capture exceeds safety budgets so large unignored trees
/// never stall or thrash disk I/O.
pub fn capture_exec_before_snapshot(root: &Path) -> Option<ExecBeforeSnapshot> {
    match capture_git_before_snapshot(root) {
        GitCaptureOutcome::Captured(snapshot) => return Some(ExecBeforeSnapshot::Git(snapshot)),
        GitCaptureOutcome::BudgetExceeded => return None,
        GitCaptureOutcome::Unavailable => {}
    }
    capture_filesystem_before_snapshot(root).map(ExecBeforeSnapshot::Filesystem)
}

/// Compare the post-execution workspace against `before` and persist a change review only when
/// at least one reviewable text file changed.
pub fn finalize_exec_snapshot_review(
    root: &Path,
    before: ExecBeforeSnapshot,
    change_id: &str,
    operation_id: Option<&str>,
    session_id: Option<&str>,
    summary: &str,
) -> Result<Option<ReviewLink>, String> {
    let affected = match before {
        ExecBeforeSnapshot::Git(git_before) => diff_git_after_exec(root, git_before),
        ExecBeforeSnapshot::Filesystem(fs_before) => diff_filesystem_after_exec(root, fs_before),
    };
    if affected.is_empty() {
        return Ok(None);
    }
    create_patch_review_with_metadata(
        root,
        change_id,
        operation_id,
        session_id,
        summary,
        &affected,
    )
    .map(Some)
}

fn capture_git_before_snapshot(root: &Path) -> GitCaptureOutcome {
    if !is_git_repository_root(root) {
        return GitCaptureOutcome::Unavailable;
    }
    let captured_at = SystemTime::now();
    let Some(mut worktree) = git_porcelain_v2_worktree(root) else {
        return GitCaptureOutcome::Unavailable;
    };
    let Some(head) = worktree.head.take() else {
        return GitCaptureOutcome::Unavailable;
    };
    if !expand_untracked_dirs(root, &worktree.untracked_dirs, &mut worktree.dirty_files) {
        return GitCaptureOutcome::BudgetExceeded;
    }
    if worktree.dirty_files.len() > MAX_SNAPSHOT_FILES {
        return GitCaptureOutcome::BudgetExceeded;
    }

    let mut dirty_files = BTreeMap::new();
    let mut total_bytes = 0usize;
    for path in worktree.dirty_files {
        let full_path = root.join(&path);
        let (stat, content) = match fs::metadata(&full_path) {
            Ok(meta) if meta.is_file() => {
                let sig = file_stat_signature(&meta);
                let file_len = meta.len() as usize;
                if file_len > MAX_FILE_BYTES {
                    (Some(sig), ReviewTextRead::NonTextOrTooLarge)
                } else if total_bytes.saturating_add(file_len) > MAX_SNAPSHOT_TOTAL_BYTES {
                    return GitCaptureOutcome::BudgetExceeded;
                } else {
                    let read = read_review_text_file(&full_path);
                    if let ReviewTextRead::Text(ref text) = read {
                        total_bytes = total_bytes.saturating_add(text.len());
                    }
                    (Some(sig), read)
                }
            }
            Ok(_) => (None, ReviewTextRead::NonTextOrTooLarge),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                (None, ReviewTextRead::Missing)
            }
            Err(_) => (None, ReviewTextRead::NonTextOrTooLarge),
        };
        dirty_files.insert(path, DirtyBeforeEntry { content, stat });
    }

    GitCaptureOutcome::Captured(GitBeforeSnapshot {
        head,
        captured_at,
        dirty_files,
    })
}

fn diff_git_after_exec(root: &Path, before: GitBeforeSnapshot) -> Vec<AffectedFileDiff> {
    let Some(mut after_worktree) = git_porcelain_v2_worktree(root) else {
        return Vec::new();
    };
    let after_head = after_worktree.head.take();
    if !expand_untracked_dirs(
        root,
        &after_worktree.untracked_dirs,
        &mut after_worktree.dirty_files,
    ) {
        return Vec::new();
    }

    let head_unchanged = after_head.as_deref() == Some(before.head.as_str());
    if head_unchanged && before.dirty_files.is_empty() && after_worktree.dirty_files.is_empty() {
        return Vec::new();
    }

    let mut candidate_paths: BTreeSet<String> = before
        .dirty_files
        .keys()
        .cloned()
        .chain(after_worktree.dirty_files)
        .collect();
    if !head_unchanged {
        if let Some(ref current_head) = after_head {
            candidate_paths.extend(git_diff_names_between_revs(
                root,
                &before.head,
                current_head,
            ));
        }
    }

    let clean_before_paths: Vec<String> = candidate_paths
        .iter()
        .filter(|path| !before.dirty_files.contains_key(*path))
        .take(MAX_SNAPSHOT_FILES)
        .cloned()
        .collect();
    let clean_before_refs: Vec<&str> = clean_before_paths.iter().map(String::as_str).collect();
    let before_head_blobs = if clean_before_refs.is_empty() {
        HashMap::new()
    } else {
        git_blobs_at_rev(root, &before.head, &clean_before_refs)
    };

    let mut affected = Vec::new();
    let mut total_bytes = 0usize;
    for path in candidate_paths.into_iter().take(MAX_SNAPSHOT_FILES) {
        let full_path = root.join(&path);
        if let Some(before_entry) = before.dirty_files.get(&path) {
            if let (Some(before_stat), Ok(after_meta)) =
                (before_entry.stat, fs::metadata(&full_path))
            {
                if after_meta.is_file()
                    && is_stat_safely_unchanged(
                        before_stat,
                        file_stat_signature(&after_meta),
                        before.captured_at,
                    )
                {
                    continue;
                }
            }
        }

        let before_content = match before.dirty_files.get(&path) {
            Some(entry) => entry.content.clone(),
            None => match before_head_blobs.get(&path) {
                Some(bytes) => review_bytes_to_text(bytes),
                None => ReviewTextRead::Missing,
            },
        };

        let after_content = read_review_text_file(&full_path);
        if let ReviewTextRead::Text(ref text) = after_content {
            total_bytes = total_bytes.saturating_add(text.len());
            if total_bytes > MAX_SNAPSHOT_TOTAL_BYTES {
                break;
            }
        }

        if let Some(diff) = diff_review_contents(&path, before_content, after_content) {
            affected.push(diff);
        }
    }
    affected
}

fn expand_untracked_dirs(
    root: &Path,
    untracked_dirs: &[String],
    out_paths: &mut BTreeSet<String>,
) -> bool {
    let mut visited_entries = 0usize;
    for dir in untracked_dirs {
        let dir_path = root.join(dir);
        if !dir_path.is_dir() {
            continue;
        }
        let mut builder = build_workspace_walker(
            root,
            &dir_path,
            WorkspaceWalkOptions {
                include_hidden: true,
                include_ignored: false,
                max_depth: None,
            },
        );
        builder.filter_entry(review_snapshot_entry_allowed);

        for entry in builder.build().filter_map(Result::ok) {
            if entry.depth() == 0 {
                continue;
            }
            visited_entries += 1;
            if visited_entries > MAX_SNAPSHOT_VISITED_ENTRIES {
                return false;
            }
            if !entry.file_type().is_some_and(|ft| ft.is_file()) {
                continue;
            }
            let Ok(rel) = entry.path().strip_prefix(root) else {
                continue;
            };
            out_paths.insert(rel.to_string_lossy().replace('\\', "/"));
            if out_paths.len() > MAX_SNAPSHOT_FILES {
                return false;
            }
        }
    }
    true
}

fn capture_filesystem_before_snapshot(root: &Path) -> Option<FilesystemBeforeSnapshot> {
    let captured_at = SystemTime::now();
    let mut files = BTreeMap::new();
    let mut non_text_stats = HashMap::new();
    let mut visited_entries = 0usize;
    let mut total_bytes = 0usize;

    let mut builder = build_workspace_walker(
        root,
        root,
        WorkspaceWalkOptions {
            include_hidden: true,
            include_ignored: false,
            max_depth: None,
        },
    );
    builder.filter_entry(review_snapshot_entry_allowed);

    for entry in builder.build().filter_map(Result::ok) {
        if entry.depth() == 0 {
            continue;
        }
        visited_entries += 1;
        if visited_entries > MAX_SNAPSHOT_VISITED_ENTRIES {
            return None;
        }
        if !entry.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(root) else {
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let stat = file_stat_signature(&meta);
        let path = rel.to_string_lossy().replace('\\', "/");
        if meta.len() as usize > MAX_FILE_BYTES {
            non_text_stats.insert(path, stat);
            continue;
        }
        if total_bytes.saturating_add(meta.len() as usize) > MAX_SNAPSHOT_TOTAL_BYTES {
            return None;
        }
        match read_review_text_file(entry.path()) {
            ReviewTextRead::Text(text) => {
                total_bytes = total_bytes.saturating_add(text.len());
                files.insert(path, FilesystemBeforeEntry { text, stat });
                if files.len() > MAX_SNAPSHOT_FILES {
                    return None;
                }
            }
            ReviewTextRead::NonTextOrTooLarge => {
                non_text_stats.insert(path, stat);
            }
            ReviewTextRead::Missing => {}
        }
    }

    Some(FilesystemBeforeSnapshot {
        captured_at,
        files,
        non_text_stats,
    })
}

fn diff_filesystem_after_exec(
    root: &Path,
    before: FilesystemBeforeSnapshot,
) -> Vec<AffectedFileDiff> {
    let mut affected = Vec::new();
    let mut seen_before = HashSet::with_capacity(before.files.len());
    let mut visited_entries = 0usize;
    let mut read_bytes = 0usize;

    let mut builder = build_workspace_walker(
        root,
        root,
        WorkspaceWalkOptions {
            include_hidden: true,
            include_ignored: false,
            max_depth: None,
        },
    );
    builder.filter_entry(review_snapshot_entry_allowed);

    for entry in builder.build().filter_map(Result::ok) {
        if entry.depth() == 0 {
            continue;
        }
        visited_entries += 1;
        if visited_entries > MAX_SNAPSHOT_VISITED_ENTRIES {
            break;
        }
        if !entry.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(root) else {
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let after_stat = file_stat_signature(&meta);
        let path = rel.to_string_lossy().replace('\\', "/");

        if let Some(before_entry) = before.files.get(&path) {
            seen_before.insert(path.clone());
            if is_stat_safely_unchanged(before_entry.stat, after_stat, before.captured_at) {
                continue;
            }
            let after_content = read_review_text_file(entry.path());
            if let ReviewTextRead::Text(ref text) = after_content {
                read_bytes = read_bytes.saturating_add(text.len());
                if read_bytes > MAX_SNAPSHOT_TOTAL_BYTES {
                    break;
                }
            }
            if let Some(diff) = diff_review_contents(
                &path,
                ReviewTextRead::Text(before_entry.text.clone()),
                after_content,
            ) {
                affected.push(diff);
            }
            continue;
        }

        if let Some(prev_non_text) = before.non_text_stats.get(&path) {
            if is_stat_safely_unchanged(*prev_non_text, after_stat, before.captured_at) {
                continue;
            }
        }

        if meta.len() as usize > MAX_FILE_BYTES {
            continue;
        }
        let after_content = read_review_text_file(entry.path());
        if let ReviewTextRead::Text(ref text) = after_content {
            read_bytes = read_bytes.saturating_add(text.len());
            if read_bytes > MAX_SNAPSHOT_TOTAL_BYTES {
                break;
            }
        }
        if let Some(diff) = diff_review_contents(&path, ReviewTextRead::Missing, after_content) {
            affected.push(diff);
        }
    }

    for (path, before_entry) in before.files {
        if !seen_before.contains(&path) {
            affected.push((path, "delete".into(), before_entry.text, String::new()));
        }
    }
    affected.sort_by(|left, right| left.0.cmp(&right.0));
    affected
}

fn diff_review_contents(
    path: &str,
    before: ReviewTextRead,
    after: ReviewTextRead,
) -> Option<AffectedFileDiff> {
    match (before, after) {
        (ReviewTextRead::Text(old), ReviewTextRead::Text(new)) if old != new => {
            Some((path.to_string(), "update".into(), old, new))
        }
        (ReviewTextRead::Missing, ReviewTextRead::Text(new)) => {
            Some((path.to_string(), "add".into(), String::new(), new))
        }
        (ReviewTextRead::Text(old), ReviewTextRead::Missing) => {
            Some((path.to_string(), "delete".into(), old, String::new()))
        }
        _ => None,
    }
}
