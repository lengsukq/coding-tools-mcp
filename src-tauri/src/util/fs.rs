use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::AppResult;

pub const DEFAULT_EXCLUDED_NAMES: &[&str] = &[
    ".git",
    ".reference",
    "node_modules",
    "target",
    "dist",
    "build",
    ".build",
    ".swiftpm",
    "DerivedData",
    "Pods",
    "Carthage",
    ".gradle",
    ".dart_tool",
    ".venv",
    "venv",
    ".tox",
    ".mypy_cache",
    ".pytest_cache",
    ".ruff_cache",
    "__pycache__",
    ".cache",
    ".next",
    ".nuxt",
    ".output",
    ".svelte-kit",
    ".turbo",
    ".parcel-cache",
    ".angular",
    ".expo",
    ".vite",
    "zig-out",
    ".zig-cache",
    "vendor",
    "out",
    "coverage",
    "xcuserdata",
    ".gitnexus",
    ".mcp-probe-kit",
];

#[derive(Debug, Clone, Copy)]
pub struct WorkspaceWalkOptions {
    pub include_hidden: bool,
    pub include_ignored: bool,
    pub max_depth: Option<usize>,
}

/// Zero-allocation check against `DEFAULT_EXCLUDED_NAMES` and common generated directory
/// patterns (e.g. `cmake-build-*`, `*.xcarchive`) for directory pruning.
pub fn is_default_excluded_os(name: &OsStr) -> bool {
    let Some(text) = name.to_str() else {
        return false;
    };
    DEFAULT_EXCLUDED_NAMES.contains(&text)
        || text.starts_with("cmake-build-")
        || text.ends_with(".xcarchive")
}

/// Build a workspace-scoped `ignore::WalkBuilder` that respects in-workspace `.gitignore`
/// and `.git/info/exclude` rules without leaking parent rules outside `workspace_root`.
///
/// Note: `ignore::WalkBuilder::filter_entry` accepts a single predicate, so callers should
/// attach their pruning callback (combining `is_default_excluded_os` with any module-specific
/// exclusions) on the returned builder.
pub fn build_workspace_walker(
    workspace_root: &Path,
    scan_root: &Path,
    options: WorkspaceWalkOptions,
) -> ignore::WalkBuilder {
    let mut builder = ignore::WalkBuilder::new(scan_root);
    builder
        .standard_filters(false)
        .follow_links(false)
        .hidden(!options.include_hidden)
        .max_depth(options.max_depth);

    if !options.include_ignored {
        builder
            .git_ignore(true)
            .git_exclude(true)
            .require_git(false)
            .parents(false);

        if let Ok(rel) = scan_root.strip_prefix(workspace_root) {
            if !rel.as_os_str().is_empty() {
                let exclude_file = workspace_root.join(".git").join("info").join("exclude");
                if exclude_file.is_file() {
                    builder.add_ignore(exclude_file);
                }
                let mut cursor = workspace_root.to_path_buf();
                let root_gitignore = cursor.join(".gitignore");
                if root_gitignore.is_file() {
                    builder.add_ignore(root_gitignore);
                }
                if let Some(parent_rel) = rel.parent() {
                    for component in parent_rel.components() {
                        cursor.push(component);
                        let gitignore = cursor.join(".gitignore");
                        if gitignore.is_file() {
                            builder.add_ignore(gitignore);
                        }
                    }
                }
            }
        }
    }

    builder
}

/// Zero-allocation check for a single path component during `WalkDir::filter_entry`.
pub fn is_ignored_os_component(name: &OsStr, include_hidden: bool, include_ignored: bool) -> bool {
    if !include_hidden && is_hidden_os_component(name) {
        return true;
    }
    if !include_ignored && is_default_excluded_os(name) {
        return true;
    }
    false
}

fn is_hidden_os_component(name: &OsStr) -> bool {
    if let Some(text) = name.to_str() {
        return text.starts_with('.') && text != ".";
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let bytes = name.as_bytes();
        bytes.starts_with(b".") && bytes != b"."
    }
    #[cfg(not(unix))]
    {
        let text = name.to_string_lossy();
        text.starts_with('.') && text != "."
    }
}

/// Expand leading `~`, `~/`, or `~\` to the current user's home directory.
pub fn expand_home(value: &str) -> PathBuf {
    if value == "~" {
        return dirs::home_dir().unwrap_or_else(|| PathBuf::from(value));
    }
    if let Some(rest) = value
        .strip_prefix("~/")
        .or_else(|| value.strip_prefix("~\\"))
    {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    Path::new(value).to_path_buf()
}

/// Exclusive advisory file lock released automatically on drop.
pub struct FileLock {
    file: File,
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

/// Acquire an exclusive lock on `lock_path`, creating parent directories as needed.
pub fn lock_file(lock_path: &Path) -> io::Result<FileLock> {
    if let Some(parent) = lock_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(lock_path)?;
    file.lock()?;
    Ok(FileLock { file })
}

/// Atomically replace `target` using a UUID sibling temp file, fsync, and OS replace.
pub fn atomic_write_bytes(target: &Path, content: &[u8]) -> io::Result<()> {
    atomic_write_bytes_inner(target, content, true)
}

/// Atomically replace `target` via sibling temp file + OS rename without blocking on `fsync`.
/// Suitable for high-frequency, best-effort runtime telemetry such as execution ledgers where
/// atomic file replacement (no torn JSON) matters more than power-loss durability.
pub fn atomic_write_bytes_relaxed(target: &Path, content: &[u8]) -> io::Result<()> {
    atomic_write_bytes_inner(target, content, false)
}

fn atomic_write_bytes_inner(target: &Path, content: &[u8], sync: bool) -> io::Result<()> {
    let parent = target.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "atomic write target has no parent directory",
        )
    })?;
    fs::create_dir_all(parent)?;

    let stem = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let temp_path = parent.join(format!(".{stem}.tmp-{}", uuid::Uuid::new_v4()));

    let write_result = (|| -> io::Result<()> {
        {
            let mut file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&temp_path)?;
            file.write_all(content)?;
            if sync {
                file.sync_all()?;
            }
        }
        // Close the temp handle before replacing so Windows MoveFileExW never
        // encounters a sharing violation on the source path.
        atomic_replace(&temp_path, target)?;
        #[cfg(unix)]
        if sync {
            if let Ok(dir) = File::open(parent) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    })();

    if write_result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    write_result
}

/// Atomically write pretty-printed JSON with a trailing newline.
pub fn atomic_write_json<T: Serialize>(target: &Path, value: &T) -> AppResult<()> {
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    atomic_write_bytes(target, text.as_bytes())?;
    Ok(())
}

#[cfg(not(windows))]
pub fn atomic_replace(source: &Path, target: &Path) -> io::Result<()> {
    fs::rename(source, target)
}

#[cfg(windows)]
pub fn atomic_replace(source: &Path, target: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;

    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };

    let source_wide: Vec<u16> = source
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let target_wide: Vec<u16> = target
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        MoveFileExW(
            PCWSTR(source_wide.as_ptr()),
            PCWSTR(target_wide.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
        .map_err(|error| io::Error::other(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_json_replaces_existing_file_without_temp_leftovers() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("state.json");
        fs::write(&path, "corrupt").expect("seed file");

        atomic_write_json(&path, &serde_json::json!({ "ok": true })).expect("atomic write");
        let content = fs::read_to_string(&path).expect("read written json");
        let parsed: serde_json::Value = serde_json::from_str(&content).expect("valid json");
        assert_eq!(parsed["ok"], serde_json::json!(true));
        assert!(content.ends_with('\n'));
        assert_eq!(fs::read_dir(dir.path()).expect("list dir").count(), 1);
    }

    #[test]
    fn lock_file_creates_lock_and_releases_on_drop() {
        let dir = tempfile::tempdir().expect("temp dir");
        let lock_path = dir.path().join("nested").join(".state.lock");
        {
            let _guard = lock_file(&lock_path).expect("acquire first lock");
            assert!(lock_path.exists());
        }
        let _reacquired = lock_file(&lock_path).expect("reacquire released lock");
    }

    #[test]
    fn is_ignored_os_component_matches_hidden_and_excluded() {
        assert!(is_ignored_os_component(
            OsStr::new("node_modules"),
            false,
            false
        ));
        assert!(!is_ignored_os_component(
            OsStr::new("node_modules"),
            false,
            true
        ));
        assert!(is_ignored_os_component(OsStr::new(".git"), false, true));
        assert!(is_ignored_os_component(OsStr::new(".git"), true, false));
        assert!(!is_ignored_os_component(OsStr::new(".git"), true, true));
        assert!(!is_ignored_os_component(OsStr::new("src"), false, false));
    }

    #[test]
    fn default_exclusions_cover_swift_mobile_and_pattern_build_dirs() {
        for excluded in [
            ".build",
            ".swiftpm",
            "DerivedData",
            "Pods",
            "Carthage",
            ".gradle",
            ".dart_tool",
            ".nuxt",
            ".output",
            ".svelte-kit",
            ".gitnexus",
            ".mcp-probe-kit",
            "xcuserdata",
            "cmake-build-release",
            "Lucent.xcarchive",
        ] {
            assert!(
                is_default_excluded_os(OsStr::new(excluded)),
                "{excluded} should be excluded by default"
            );
        }
        assert!(!is_default_excluded_os(OsStr::new("Sources")));
        assert!(!is_default_excluded_os(OsStr::new("build.rs")));
    }

    #[test]
    fn workspace_walker_honors_in_workspace_gitignore_without_leaking_parent_rules() {
        let outer = tempfile::tempdir().expect("outer");
        // Outer .gitignore must NOT leak into the workspace.
        fs::write(outer.path().join(".gitignore"), "kept.rs\n").expect("outer gitignore");

        let ws = outer.path().join("repo");
        fs::create_dir_all(ws.join("src")).expect("src");
        fs::create_dir_all(ws.join("custom_artifacts/deep")).expect("custom artifacts");
        fs::write(
            ws.join(".gitignore"),
            "custom_artifacts/\n*.generated.swift\n",
        )
        .expect("ws gitignore");
        fs::write(ws.join("src/kept.rs"), "fn main() {}\n").expect("kept");
        fs::write(ws.join("src/foo.generated.swift"), "// gen\n").expect("gen");
        fs::write(ws.join("custom_artifacts/deep/huge.txt"), "ignored\n").expect("artifact");

        let collect = |scan_root: &Path| -> Vec<String> {
            let mut paths: Vec<String> = build_workspace_walker(
                &ws,
                scan_root,
                WorkspaceWalkOptions {
                    include_hidden: true,
                    include_ignored: false,
                    max_depth: None,
                },
            )
            .build()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_some_and(|ft| ft.is_file()))
            .filter_map(|e| {
                e.path()
                    .strip_prefix(&ws)
                    .ok()
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
            })
            .collect();
            paths.sort();
            paths
        };

        let root_files = collect(&ws);
        assert!(root_files.contains(&"src/kept.rs".to_string()));
        assert!(!root_files.iter().any(|p| p.contains("custom_artifacts")));
        assert!(!root_files.iter().any(|p| p.ends_with(".generated.swift")));

        // Subdirectory scan must still honor workspace root `.gitignore`.
        let sub_files = collect(&ws.join("src"));
        assert_eq!(sub_files, vec!["src/kept.rs".to_string()]);
    }
}
