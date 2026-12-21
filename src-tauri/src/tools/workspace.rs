use std::path::{Component, Path, PathBuf};

pub use crate::tools::error::{WorkspaceError, WorkspaceResult};
pub use crate::util::fs::DEFAULT_EXCLUDED_NAMES;

#[derive(Debug, Clone)]
pub struct ResolvedPath {
    pub display: String,
    pub path: PathBuf,
    pub existed: bool,
}

#[derive(Debug, Clone)]
pub struct Workspace {
    root: PathBuf,
    additional_read_roots: Vec<PathBuf>,
    global_access: bool,
    global_edit: bool,
}

impl Workspace {
    pub fn new(root: PathBuf) -> WorkspaceResult<Self> {
        let root = root
            .canonicalize()
            .map_err(|_| WorkspaceError::invalid_argument("Workspace root must exist"))?;
        if !root.is_dir() {
            return Err(WorkspaceError::invalid_argument(
                "Workspace root must be a directory",
            ));
        }
        Ok(Self {
            root,
            additional_read_roots: Vec::new(),
            global_access: false,
            global_edit: false,
        })
    }

    fn reject_global_protected_path(&self, path: &Path) -> WorkspaceResult<()> {
        if path.components().any(|component| matches!(component, Component::Normal(part) if part.eq_ignore_ascii_case(".git"))) {
            return Err(WorkspaceError::Tool {
                code: "PROTECTED_REPOSITORY_ASSET",
                message: ".git metadata is permanently protected".into(),
                category: "security",
                retryable: false,
            });
        }
        Ok(())
    }

    pub fn with_global_access(mut self, edit: bool) -> Self {
        self.global_access = true;
        self.global_edit = edit;
        self
    }

    pub fn global_read_only(&self) -> bool {
        self.global_access && !self.global_edit
    }

    pub fn global_edit_enabled(&self) -> bool {
        self.global_access && self.global_edit
    }

    /// Normalize owner-selected grants at save time. Reject relative paths,
    /// traversal, missing directories, and whole-filesystem grants.
    pub fn normalize_read_directories(raw: &str) -> WorkspaceResult<String> {
        let mut roots = Vec::new();
        for line in raw.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let path = crate::util::fs::expand_home(line);
            if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
                return Err(WorkspaceError::invalid_argument(format!(
                    "额外目录必须是绝对路径: {line}"
                )));
            }
            let path = path
                .canonicalize()
                .map_err(|_| WorkspaceError::not_found(format!("额外目录不存在: {line}")))?;
            if !path.is_dir() || path.parent().is_none() {
                return Err(WorkspaceError::invalid_argument(format!(
                    "请选择具体目录，不能授权整个磁盘: {line}"
                )));
            }
            if !roots.contains(&path) {
                roots.push(path);
            }
        }
        Ok(roots
            .iter()
            .map(|p| p.to_string_lossy())
            .collect::<Vec<_>>()
            .join("\n"))
    }

    /// Saved roots are canonical absolute paths. A removed or retargeted
    /// directory fails closed without disabling the primary workspace.
    pub fn with_additional_read_directories(mut self, raw: &str) -> Self {
        self.additional_read_roots = raw
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(PathBuf::from)
            .filter(|path| {
                path.is_absolute()
                    && path.parent().is_some()
                    && path.is_dir()
                    && path.canonicalize().is_ok_and(|resolved| resolved == *path)
            })
            .collect();
        self
    }

    pub fn additional_read_roots(&self) -> &[PathBuf] {
        &self.additional_read_roots
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn root_display(&self) -> String {
        self.root.to_string_lossy().into_owned()
    }

    pub fn reject_unsafe_text(&self, raw_path: &str) -> WorkspaceResult<()> {
        if raw_path.is_empty() {
            return Err(WorkspaceError::invalid_argument(
                "Path must be a non-empty string",
            ));
        }
        if raw_path.contains('\0') {
            return Err(WorkspaceError::invalid_argument("Path contains a NUL byte"));
        }
        if raw_path.starts_with('/') || raw_path.starts_with('\\') {
            return Err(WorkspaceError::absolute_path_denied());
        }
        if raw_path.len() >= 2 {
            let bytes = raw_path.as_bytes();
            if bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
                return Err(WorkspaceError::absolute_path_denied());
            }
        }
        for part in Path::new(raw_path).components() {
            if matches!(part, Component::ParentDir) {
                return Err(WorkspaceError::path_outside_workspace());
            }
        }
        Ok(())
    }

    pub fn resolve_existing(&self, raw_path: &str) -> WorkspaceResult<ResolvedPath> {
        self.resolve_existing_at(&self.root, raw_path)
    }

    /// Read-only tools may use explicit absolute paths under owner-granted roots.
    /// Relative paths and all mutation paths retain the primary workspace boundary.
    pub fn resolve_read_path(&self, raw_path: &str) -> WorkspaceResult<ResolvedPath> {
        let raw = if raw_path.is_empty() { "." } else { raw_path };
        let requested = Path::new(raw);
        if self.global_access {
            let candidate = if requested.is_absolute() {
                requested.to_path_buf()
            } else {
                self.root.join(requested)
            };
            let resolved = candidate
                .canonicalize()
                .map_err(|_| WorkspaceError::not_found(format!("Path not found: {raw}")))?;
            return Ok(ResolvedPath {
                display: relative_display(&self.root, &resolved),
                path: resolved,
                existed: true,
            });
        }
        if requested.is_absolute() {
            if raw.contains('\0') || requested.components().any(|c| c == Component::ParentDir) {
                return Err(WorkspaceError::path_outside_workspace());
            }
            let root = self
                .additional_read_roots
                .iter()
                .find(|root| {
                    requested.starts_with(root)
                        || requested.starts_with(Path::new(&relative_display(Path::new(""), root)))
                })
                .ok_or_else(WorkspaceError::absolute_path_denied)?;
            let resolved = requested
                .canonicalize()
                .map_err(|_| WorkspaceError::not_found(format!("Path not found: {raw}")))?;
            if !resolved.starts_with(root) {
                return Err(WorkspaceError::symlink_escape());
            }
            return Ok(ResolvedPath {
                display: relative_display(&self.root, &resolved),
                path: resolved,
                existed: true,
            });
        }
        self.reject_unsafe_text(raw)?;
        let candidate = self
            .root
            .join(raw.replace('/', std::path::MAIN_SEPARATOR_STR));
        let resolved = candidate
            .canonicalize()
            .map_err(|_| WorkspaceError::not_found(format!("Path not found: {raw}")))?;
        self.ensure_inside_workspace(&candidate, &resolved)?;
        Ok(ResolvedPath {
            display: relative_display(&self.root, &resolved),
            path: resolved,
            existed: true,
        })
    }

    pub fn resolve_existing_at(
        &self,
        base: &Path,
        raw_path: &str,
    ) -> WorkspaceResult<ResolvedPath> {
        let raw = if raw_path.is_empty() { "." } else { raw_path };
        if self.global_edit_enabled() {
            let requested = Path::new(raw);
            if raw.contains('\0') {
                return Err(WorkspaceError::invalid_argument("Path contains a NUL byte"));
            }
            let candidate = if requested.is_absolute() {
                requested.to_path_buf()
            } else {
                base.join(requested)
            };
            let resolved = candidate
                .canonicalize()
                .map_err(|_| WorkspaceError::not_found(format!("Path not found: {raw}")))?;
            self.reject_global_protected_path(&resolved)?;
            return Ok(ResolvedPath {
                display: relative_display(&self.root, &resolved),
                path: resolved,
                existed: true,
            });
        }
        self.reject_unsafe_text(raw)?;
        let base = self.validate_base(base)?;
        let candidate = base.join(raw.replace('/', std::path::MAIN_SEPARATOR_STR));
        let resolved = candidate
            .canonicalize()
            .map_err(|_| WorkspaceError::not_found(format!("Path not found: {raw}")))?;
        self.ensure_inside_workspace(&candidate, &resolved)?;
        Ok(ResolvedPath {
            display: relative_display(&self.root, &resolved),
            path: resolved,
            existed: true,
        })
    }

    pub fn resolve_for_write(&self, raw_path: &str) -> WorkspaceResult<ResolvedPath> {
        if self.global_edit_enabled() {
            if raw_path.is_empty() || raw_path.contains('\0') {
                return Err(WorkspaceError::invalid_argument("Invalid write target"));
            }
            let requested = Path::new(raw_path);
            if requested
                .components()
                .any(|part| part == Component::ParentDir)
            {
                return Err(WorkspaceError::path_outside_workspace());
            }
            if requested.file_name().is_none() {
                return Err(WorkspaceError::invalid_argument("Invalid write target"));
            }
            let candidate = if requested.is_absolute() {
                requested.to_path_buf()
            } else {
                self.root.join(requested)
            };
            let resolved = if candidate.exists() || candidate.is_symlink() {
                candidate
                    .canonicalize()
                    .map_err(|_| WorkspaceError::not_found(format!("Path not found: {raw_path}")))?
            } else {
                let parent = candidate
                    .parent()
                    .ok_or_else(|| WorkspaceError::invalid_argument("Invalid write target"))?;
                let canonical_parent = parent
                    .canonicalize()
                    .map_err(|_| WorkspaceError::not_found("Parent directory not found"))?;
                if !canonical_parent.is_dir() {
                    return Err(WorkspaceError::not_a_directory(
                        "Parent path is not a directory",
                    ));
                }
                canonical_parent.join(candidate.file_name().expect("validated file name"))
            };
            self.reject_global_protected_path(&resolved)?;
            return Ok(ResolvedPath {
                display: relative_display(&self.root, &resolved),
                path: resolved.clone(),
                existed: resolved.exists(),
            });
        }
        self.reject_unsafe_text(raw_path)?;
        self.reject_protected_write_path(raw_path)?;
        let pure = Path::new(raw_path);
        if pure.file_name().is_none() || raw_path == "." || raw_path == ".." {
            return Err(WorkspaceError::invalid_argument("Invalid write target"));
        }
        let candidate = self
            .root
            .join(raw_path.replace('/', std::path::MAIN_SEPARATOR_STR));
        if candidate.exists() || candidate.is_symlink() {
            let resolved = candidate
                .canonicalize()
                .map_err(|_| WorkspaceError::not_found(format!("Path not found: {raw_path}")))?;
            self.ensure_inside_workspace(&candidate, &resolved)?;
            return Ok(ResolvedPath {
                display: relative_display(&self.root, &resolved),
                path: resolved,
                existed: true,
            });
        }
        let parent = candidate.parent().unwrap_or(&self.root);
        let resolved_parent = if parent.exists() {
            parent
                .canonicalize()
                .map_err(|_| WorkspaceError::not_found("Parent directory not found"))?
        } else {
            self.ensure_parent_chain(parent)?;
            parent.to_path_buf()
        };
        if !resolved_parent.starts_with(&self.root) {
            return Err(WorkspaceError::path_outside_workspace());
        }
        Ok(ResolvedPath {
            display: raw_path.replace('\\', "/"),
            path: candidate,
            existed: false,
        })
    }

    fn ensure_parent_chain(&self, parent: &Path) -> WorkspaceResult<()> {
        let mut cursor = parent;
        while !cursor.exists() {
            if cursor == self.root || cursor.parent() == Some(cursor) {
                break;
            }
            cursor = cursor.parent().unwrap_or(cursor);
        }
        if cursor.exists() {
            let resolved = cursor
                .canonicalize()
                .map_err(|_| WorkspaceError::not_found("Parent directory not found"))?;
            if !resolved.starts_with(&self.root) {
                return Err(WorkspaceError::path_outside_workspace());
            }
        }
        Ok(())
    }

    fn validate_base(&self, base: &Path) -> WorkspaceResult<PathBuf> {
        let resolved = base
            .canonicalize()
            .map_err(|_| WorkspaceError::not_found("Base path not found"))?;
        if !resolved.is_dir() {
            return Err(WorkspaceError::not_a_directory("Base is not a directory"));
        }
        if !resolved.starts_with(&self.root) {
            return Err(WorkspaceError::path_outside_workspace());
        }
        Ok(resolved)
    }

    fn ensure_inside_workspace(&self, candidate: &Path, resolved: &Path) -> WorkspaceResult<()> {
        if !resolved.starts_with(&self.root) {
            if candidate.is_symlink() {
                return Err(WorkspaceError::symlink_escape());
            }
            return Err(WorkspaceError::path_outside_workspace());
        }
        Ok(())
    }

    pub fn reject_write_symlink(&self, raw_path: &str) -> WorkspaceResult<()> {
        self.reject_unsafe_text(raw_path)?;
        let candidate = self
            .root
            .join(raw_path.replace('/', std::path::MAIN_SEPARATOR_STR));
        if candidate.is_symlink() {
            return Err(WorkspaceError::symlink_escape());
        }
        Ok(())
    }

    /// Return the first normal path segment after normalizing separators and skipping `.` components.
    pub fn first_normal_component(raw_path: &str) -> Option<String> {
        let normalized = raw_path.replace('\\', "/");
        Path::new(&normalized).components().find_map(|component| {
            if let Component::Normal(segment) = component {
                Some(segment.to_string_lossy().into_owned())
            } else {
                None
            }
        })
    }

    pub fn reject_protected_write_path(&self, raw_path: &str) -> WorkspaceResult<()> {
        if Self::first_normal_component(raw_path).as_deref() == Some(".git") {
            return Err(WorkspaceError::Tool {
                code: "PROTECTED_PATH",
                message: format!("禁止普通文件操作写入 .git: {raw_path}"),
                category: "security",
                retryable: false,
            });
        }
        Ok(())
    }

    pub fn is_ignored_path(
        &self,
        path: &Path,
        include_hidden: bool,
        include_ignored: bool,
    ) -> bool {
        let Ok(scan_path) = path.strip_prefix(&self.root) else {
            // Workspace 外的读取路径不套用 Workspace 内部的隐藏/构建目录过滤，
            // 否则 Windows 临时目录等路径会被误判为隐藏目录而无法读取。
            return false;
        };
        scan_path.components().any(|part| match part {
            Component::Normal(name) => {
                crate::util::fs::is_ignored_os_component(name, include_hidden, include_ignored)
            }
            _ => false,
        })
    }
}

pub fn relative_display(root: &Path, path: &Path) -> String {
    let display = path
        .strip_prefix(root)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| path.to_string_lossy().replace('\\', "/"));
    #[cfg(windows)]
    {
        if let Some(unc) = display.strip_prefix("//?/UNC/") {
            return format!("//{unc}");
        }
        if let Some(normal) = display.strip_prefix("//?/") {
            return normal.to_string();
        }
    }
    display
}

pub use crate::tools::tool_output::{tool_err, tool_ok, wrap_mcp_tool_result};

#[cfg(test)]
mod additional_read_directory_tests {
    use super::*;

    #[test]
    fn additional_directory_grants_are_explicit_and_read_only() {
        let temp = tempfile::tempdir().unwrap();
        let primary = temp.path().join("repo");
        let extra = temp.path().join("Application Support");
        let neighbor = temp.path().join("Application Support-other");
        for path in [&primary, &extra, &neighbor] {
            std::fs::create_dir(path).unwrap();
            std::fs::write(path.join("log.txt"), "sample").unwrap();
        }
        let grants = Workspace::normalize_read_directories(extra.to_str().unwrap()).unwrap();
        let extra = extra.canonicalize().unwrap();
        let path = extra.join("log.txt");
        let plain = Workspace::new(primary.clone()).unwrap();
        assert!(plain.resolve_read_path(path.to_str().unwrap()).is_err());
        let workspace = Workspace::new(primary)
            .unwrap()
            .with_additional_read_directories(&grants);
        assert_eq!(
            workspace
                .resolve_read_path(path.to_str().unwrap())
                .unwrap()
                .path,
            path
        );
        assert!(workspace
            .resolve_read_path(neighbor.join("log.txt").to_str().unwrap())
            .is_err());
        assert!(workspace
            .resolve_read_path(extra.join("../repo/log.txt").to_str().unwrap())
            .is_err());
        assert!(workspace.resolve_for_write(path.to_str().unwrap()).is_err());
        assert!(workspace.resolve_existing(path.to_str().unwrap()).is_err());
        assert!(Workspace::normalize_read_directories("relative/path").is_err());
        assert!(
            Workspace::normalize_read_directories(extra.join("log.txt").to_str().unwrap()).is_err()
        );
        assert!(plain.resolve_read_path(path.to_str().unwrap()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_cannot_escape_extra_roots_or_retarget_saved_grants() {
        let temp = tempfile::tempdir().unwrap();
        let primary = temp.path().join("repo");
        let extra = temp.path().join("extra");
        let outside = temp.path().join("private");
        for dir in [&primary, &extra, &outside] {
            std::fs::create_dir(dir).unwrap();
        }
        std::fs::write(outside.join("secret"), "private").unwrap();
        std::os::unix::fs::symlink(&outside, extra.join("escape")).unwrap();
        let grants = Workspace::normalize_read_directories(extra.to_str().unwrap()).unwrap();
        let workspace = Workspace::new(primary.clone())
            .unwrap()
            .with_additional_read_directories(&grants);
        assert!(workspace
            .resolve_read_path(Path::new(&grants).join("escape/secret").to_str().unwrap())
            .is_err());
        std::fs::remove_file(extra.join("escape")).unwrap();
        std::fs::remove_dir(&extra).unwrap();
        std::os::unix::fs::symlink(&outside, &extra).unwrap();
        let workspace = Workspace::new(primary)
            .unwrap()
            .with_additional_read_directories(&grants);
        assert!(workspace.additional_read_roots().is_empty());
    }

    #[test]
    fn global_edit_allows_external_files_but_keeps_git_metadata_protected() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let external = temp.path().join("external-drive");
        std::fs::create_dir(&home).unwrap();
        std::fs::create_dir(&external).unwrap();
        std::fs::create_dir(external.join(".git")).unwrap();
        std::fs::write(external.join("notes.txt"), "before").unwrap();
        let readonly = Workspace::new(home.clone())
            .unwrap()
            .with_global_access(false);
        assert_eq!(
            readonly
                .resolve_read_path(external.join("notes.txt").to_str().unwrap())
                .unwrap()
                .path,
            external.join("notes.txt").canonicalize().unwrap()
        );
        assert!(readonly
            .resolve_for_write(external.join("notes.txt").to_str().unwrap())
            .is_err());
        let editable = Workspace::new(home).unwrap().with_global_access(true);
        let target = editable
            .resolve_for_write(external.join("notes.txt").to_str().unwrap())
            .unwrap();
        assert_eq!(std::fs::read_to_string(target.path).unwrap(), "before");
        assert!(editable
            .resolve_for_write(external.join(".git/config").to_str().unwrap())
            .is_err());
        assert!(editable
            .resolve_for_write(external.join("../escape.txt").to_str().unwrap())
            .is_err());
    }
}
