#[cfg(test)]
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::time::{Duration, SystemTime};

use similar::{ChangeTag, TextDiff};

use crate::util::fs::is_default_excluded_os;
#[cfg(test)]
use crate::util::fs::{build_workspace_walker, WorkspaceWalkOptions};
use crate::util::text::contains_ascii_ignore_case;

use super::store::ChangeFile;

pub(super) const MAX_FILE_BYTES: usize = 512 * 1024;
pub(super) const BINARY_SNIFF_BYTES: usize = 8 * 1024;
pub(super) const MAX_SNAPSHOT_VISITED_ENTRIES: usize = 20_000;
pub(super) const MAX_SNAPSHOT_FILES: usize = 4_000;
pub(super) const MAX_SNAPSHOT_TOTAL_BYTES: usize = 32 * 1024 * 1024;
/// Guard window against coarse filesystem mtime granularity (racy-git equivalent).
pub(super) const RACY_MTIME_WINDOW: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ReviewTextRead {
    Text(String),
    Missing,
    NonTextOrTooLarge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FileStatSignature {
    pub(super) len: u64,
    pub(super) mtime: Option<SystemTime>,
}

pub(super) fn file_stat_signature(meta: &fs::Metadata) -> FileStatSignature {
    FileStatSignature {
        len: meta.len(),
        mtime: meta.modified().ok(),
    }
}

pub(super) fn is_stat_safely_unchanged(
    before: FileStatSignature,
    after: FileStatSignature,
    captured_at: SystemTime,
) -> bool {
    if before.len != after.len {
        return false;
    }
    let (Some(before_mtime), Some(after_mtime)) = (before.mtime, after.mtime) else {
        return false;
    };
    if before_mtime != after_mtime {
        return false;
    }
    // Only trust identical (len, mtime) when mtime is strictly older than the capture
    // timestamp minus the racy window, preventing missed same-second edits.
    before_mtime
        .checked_add(RACY_MTIME_WINDOW)
        .is_some_and(|safe_until| safe_until < captured_at)
}

/// Read a reviewable UTF-8 text file up to `MAX_FILE_BYTES`, sniffing the first
/// `BINARY_SNIFF_BYTES` to reject binary artifacts before reading the remainder.
pub(super) fn read_review_text_file(path: &Path) -> ReviewTextRead {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return ReviewTextRead::Missing,
        Err(_) => return ReviewTextRead::NonTextOrTooLarge,
    };
    let Ok(meta) = file.metadata() else {
        return ReviewTextRead::NonTextOrTooLarge;
    };
    if !meta.is_file() || meta.len() as usize > MAX_FILE_BYTES {
        return ReviewTextRead::NonTextOrTooLarge;
    }

    let expected_len = meta.len() as usize;
    let first_chunk_cap = expected_len.min(BINARY_SNIFF_BYTES);
    let mut buf = Vec::with_capacity(first_chunk_cap);
    if file
        .by_ref()
        .take(BINARY_SNIFF_BYTES as u64)
        .read_to_end(&mut buf)
        .is_err()
    {
        return ReviewTextRead::NonTextOrTooLarge;
    }
    if buf.contains(&0) {
        return ReviewTextRead::NonTextOrTooLarge;
    }

    if buf.len() == BINARY_SNIFF_BYTES {
        let remaining_limit = (MAX_FILE_BYTES - buf.len() + 1) as u64;
        if file.take(remaining_limit).read_to_end(&mut buf).is_err() {
            return ReviewTextRead::NonTextOrTooLarge;
        }
        if buf.len() > MAX_FILE_BYTES || buf[BINARY_SNIFF_BYTES..].contains(&0) {
            return ReviewTextRead::NonTextOrTooLarge;
        }
    }

    match String::from_utf8(buf) {
        Ok(text) => ReviewTextRead::Text(text),
        Err(_) => ReviewTextRead::NonTextOrTooLarge,
    }
}

pub(super) fn review_bytes_to_text(bytes: &[u8]) -> ReviewTextRead {
    if bytes.len() > MAX_FILE_BYTES || bytes.contains(&0) {
        return ReviewTextRead::NonTextOrTooLarge;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => ReviewTextRead::Text(text.to_string()),
        Err(_) => ReviewTextRead::NonTextOrTooLarge,
    }
}

fn is_review_extra_excluded_os(name: &OsStr) -> bool {
    matches!(
        name.to_str(),
        Some(".coding-tools" | ".local-build" | ".scratch")
    )
}

fn is_review_excluded_os(name: &OsStr) -> bool {
    is_default_excluded_os(name) || is_review_extra_excluded_os(name)
}

fn starts_with_ascii_ignore_case(value: &str, prefix: &str) -> bool {
    value.len() >= prefix.len()
        && value.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

fn ends_with_ascii_ignore_case(value: &str, suffix: &str) -> bool {
    value.len() >= suffix.len()
        && value.as_bytes()[value.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
}

fn is_sensitive_component(part: &str) -> bool {
    part.eq_ignore_ascii_case(".env")
        || starts_with_ascii_ignore_case(part, ".env.")
        || contains_ascii_ignore_case(part, "credential")
        || contains_ascii_ignore_case(part, "secret")
        || ends_with_ascii_ignore_case(part, ".pem")
        || ends_with_ascii_ignore_case(part, ".key")
        || ends_with_ascii_ignore_case(part, "id_rsa")
        || ends_with_ascii_ignore_case(part, "id_ed25519")
}

fn is_sensitive_os_component(name: &OsStr) -> bool {
    match name.to_str() {
        Some(text) => is_sensitive_component(text),
        None => is_sensitive_component(&name.to_string_lossy()),
    }
}

pub(super) fn review_snapshot_entry_allowed(entry: &ignore::DirEntry) -> bool {
    if entry.depth() == 0 {
        return true;
    }
    let name = entry.file_name();
    !is_review_excluded_os(name) && !is_sensitive_os_component(name)
}

#[cfg(test)]
pub fn snapshot_text_files(root: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut visited_entries = 0usize;
    let mut total_bytes = 0usize;
    // Honor in-workspace `.gitignore` and prune excluded/sensitive subtrees before descending.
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
        if visited_entries > MAX_SNAPSHOT_VISITED_ENTRIES || out.len() >= MAX_SNAPSHOT_FILES {
            break;
        }
        if !entry.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(root) else {
            continue;
        };
        let Ok(meta) = entry.metadata() else { continue };
        let file_len = meta.len() as usize;
        if file_len > MAX_FILE_BYTES
            || total_bytes.saturating_add(file_len) > MAX_SNAPSHOT_TOTAL_BYTES
        {
            continue;
        }
        if let ReviewTextRead::Text(text) = read_review_text_file(entry.path()) {
            total_bytes = total_bytes.saturating_add(text.len());
            let path = rel.to_string_lossy().replace('\\', "/");
            out.insert(path, text);
            if total_bytes >= MAX_SNAPSHOT_TOTAL_BYTES {
                break;
            }
        }
    }
    out
}

#[cfg(test)]
pub(super) fn snapshot_walk_count(root: &Path, prune_excluded: bool) -> usize {
    if prune_excluded {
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
        builder.build().filter_map(Result::ok).count()
    } else {
        walkdir::WalkDir::new(root)
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok)
            .count()
    }
}

pub(super) fn change_file_from_bytes(
    path: &str,
    status: &str,
    before: &[u8],
    after: &[u8],
) -> ChangeFile {
    if sensitive_path(path) {
        return ChangeFile::redacted(path, status, "Sensitive file content hidden");
    }
    if before.len() > MAX_FILE_BYTES || after.len() > MAX_FILE_BYTES {
        return ChangeFile::redacted(path, status, "File too large to render");
    }
    if before.contains(&0) || after.contains(&0) {
        return ChangeFile::redacted(path, status, "Binary file — content not rendered");
    }
    let (Ok(before), Ok(after)) = (std::str::from_utf8(before), std::str::from_utf8(after)) else {
        return ChangeFile::redacted(path, status, "Binary file — content not rendered");
    };
    let patch = unified_patch(path, before, after);
    let additions = patch
        .lines()
        .filter(|line| line.starts_with('+') && !line.starts_with("+++"))
        .count();
    let deletions = patch
        .lines()
        .filter(|line| line.starts_with('-') && !line.starts_with("---"))
        .count();
    ChangeFile {
        path: path.into(),
        status: status.into(),
        additions,
        deletions,
        patch,
        redacted: false,
    }
}

pub(super) fn review_path_excluded(path: &str) -> bool {
    path.split(['/', '\\'])
        .any(|part| is_review_excluded_os(OsStr::new(part)))
}

pub(super) fn sensitive_path(path: &str) -> bool {
    path.split(['/', '\\']).any(is_sensitive_component)
}

pub(super) fn unified_patch(path: &str, before: &str, after: &str) -> String {
    if before == after {
        return String::new();
    }
    let diff = TextDiff::from_lines(before, after);
    let mut out = format!("--- a/{path}\n+++ b/{path}\n");
    for group in diff.grouped_ops(3) {
        let (Some(first), Some(last)) = (group.first(), group.last()) else {
            continue;
        };
        out.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            first.old_range().start + 1,
            last.old_range().end - first.old_range().start,
            first.new_range().start + 1,
            last.new_range().end - first.new_range().start
        ));
        for op in group {
            for change in diff.iter_changes(&op) {
                out.push(match change.tag() {
                    ChangeTag::Delete => '-',
                    ChangeTag::Insert => '+',
                    ChangeTag::Equal => ' ',
                });
                out.push_str(change.value());
                if !change.value().ends_with('\n') {
                    out.push('\n');
                }
            }
        }
    }
    out
}
