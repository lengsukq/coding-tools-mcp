use std::hash::{Hash, Hasher};
use std::sync::Arc;

use serde::Serialize;

use crate::data::DataStore;
use crate::lan_peer::PeerDeviceMetaDto;
use crate::workspace::WorkspaceProfile;

use super::GatewayError;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceDescriptor {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qualified_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<PeerDeviceMetaDto>,
}

fn canonical_workspace_path(raw: &str) -> Result<std::path::PathBuf, String> {
    let path = crate::util::fs::expand_home(raw.trim());
    if !path.is_absolute() {
        return Err("工作区目录必须是绝对路径。".into());
    }
    let canonical = path
        .canonicalize()
        .map_err(|_| format!("工作区目录不存在: {}", path.display()))?;
    if !canonical.is_dir() {
        return Err(format!("工作区路径不是目录: {}", canonical.display()));
    }
    Ok(canonical)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_workspaces_are_not_exposed_or_resolvable() {
        let enabled = WorkspaceProfile::new("/tmp/enabled".into(), Some("enabled".into()));
        let mut disabled = WorkspaceProfile::new("/tmp/disabled".into(), Some("disabled".into()));
        disabled.enabled = false;
        let registry = WorkspaceRegistry::from_profiles(vec![enabled.clone(), disabled.clone()]);

        let listed = registry.list().expect("list workspaces");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, enabled.id);
        assert!(registry.resolve(&enabled.id).is_ok());
        assert_eq!(
            registry.resolve(&disabled.id).unwrap_err().code,
            "WORKSPACE_NOT_FOUND"
        );
    }
}

impl From<&WorkspaceProfile> for WorkspaceDescriptor {
    fn from(profile: &WorkspaceProfile) -> Self {
        Self {
            id: profile.id.clone(),
            name: profile.name.clone(),
            path: profile.path.clone(),
            qualified_name: None,
            device: None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct WorkspaceRegistry {
    profiles_override: Option<Arc<Vec<WorkspaceProfile>>>,
}

impl WorkspaceRegistry {
    /// Return every persisted and auto-discovered workspace, including disabled
    /// entries. This is used only by the authenticated device-management RPC.
    pub fn list_all(&self) -> Result<Vec<WorkspaceProfile>, String> {
        let (profiles, auto_roots) = DataStore::read_file(|data| {
            Ok((data.profiles.clone(), data.workspace_auto_roots.clone()))
        })
        .map_err(|error| error.to_string())?;
        Ok(crate::workspace::auto_discover::merge_with_cached_auto_roots(profiles, &auto_roots))
    }

    pub fn create_profile(
        &self,
        path: &str,
        name: Option<String>,
    ) -> Result<WorkspaceProfile, String> {
        let canonical = canonical_workspace_path(path)?;
        let profiles = self.list_all()?;
        if profiles.iter().any(|profile| {
            std::path::Path::new(&profile.path)
                .canonicalize()
                .is_ok_and(|existing| existing == canonical)
        }) {
            return Err("该目录已经注册为工作区，请编辑现有项目配置。".into());
        }
        let profile = WorkspaceProfile::new(canonical.to_string_lossy().into_owned(), name);
        DataStore::update_file(|data| {
            if data.profiles.iter().any(|existing| {
                std::path::Path::new(&existing.path)
                    .canonicalize()
                    .is_ok_and(|existing_path| existing_path == canonical)
            }) {
                return Err(crate::error::AppError::Message(
                    "该目录已经注册为工作区，请编辑现有项目配置。".into(),
                ));
            }
            data.profiles.push(profile.clone());
            Ok(())
        })
        .map_err(|error| error.to_string())?;
        Ok(profile)
    }

    /// Update a profile without accepting legacy credentials from the remote
    /// peer. Existing local auth/tunnel state is retained on the target device.
    pub fn update_profile(
        &self,
        mut profile: WorkspaceProfile,
    ) -> Result<WorkspaceProfile, String> {
        if !self
            .list_all()?
            .iter()
            .any(|existing| existing.id == profile.id)
        {
            return Err("找不到要更新的工作区，请先刷新设备项目列表。".into());
        }
        profile.name = profile.name.trim().to_string();
        if profile.name.is_empty() {
            return Err("工作区名称不能为空。".into());
        }
        profile.path = canonical_workspace_path(&profile.path)?
            .to_string_lossy()
            .into_owned();
        if self.list_all()?.iter().any(|existing| {
            existing.id != profile.id
                && std::path::Path::new(&existing.path)
                    .canonicalize()
                    .is_ok_and(|existing_path| existing_path == std::path::Path::new(&profile.path))
        }) {
            return Err("目标目录已经属于另一个工作区，不能重复注册。".into());
        }
        profile.runtime.additional_read_directories =
            crate::tools::workspace::Workspace::normalize_read_directories(
                &profile.runtime.additional_read_directories,
            )
            .map_err(|error| error.message().to_string())?;

        DataStore::update_file(|data| {
            if let Some(existing) = data.profiles.iter().find(|item| item.id == profile.id) {
                profile.auth = existing.auth.clone();
                profile.tunnel = existing.tunnel.clone();
                let index = data
                    .profiles
                    .iter()
                    .position(|item| item.id == profile.id)
                    .expect("profile existence checked above");
                data.profiles[index] = profile.clone();
            } else {
                // Auto-discovered repositories become explicitly registered
                // when edited, preserving their deterministic ID.
                data.profiles.push(profile.clone());
            }
            Ok(())
        })
        .map_err(|error| error.to_string())?;
        Ok(profile)
    }

    pub fn list(&self) -> Result<Vec<WorkspaceProfile>, String> {
        if let Some(profiles) = &self.profiles_override {
            return Ok(profiles
                .iter()
                .filter(|profile| profile.enabled)
                .cloned()
                .collect());
        }
        let (profiles, auto_roots) = DataStore::read_file(|data| {
            Ok((data.profiles.clone(), data.workspace_auto_roots.clone()))
        })
        .map_err(|error| error.to_string())?;
        Ok(
            crate::workspace::auto_discover::merge_with_cached_auto_roots(profiles, &auto_roots)
                .into_iter()
                .filter(|profile| profile.enabled)
                .collect(),
        )
    }

    pub fn descriptors(&self) -> Result<Vec<WorkspaceDescriptor>, String> {
        let mut items = self
            .list()?
            .iter()
            .map(WorkspaceDescriptor::from)
            .collect::<Vec<_>>();
        items.sort_by(|left, right| left.name.cmp(&right.name).then(left.id.cmp(&right.id)));
        Ok(items)
    }

    pub fn resolve(&self, workspace_id: &str) -> Result<WorkspaceProfile, GatewayError> {
        if let Some(profiles) = &self.profiles_override {
            return profiles
                .iter()
                .find(|profile| profile.id == workspace_id && profile.enabled)
                .cloned()
                .ok_or_else(|| {
                    GatewayError::not_found(
                        "WORKSPACE_NOT_FOUND",
                        format!("Workspace 不存在或已被删除: {workspace_id}"),
                    )
                });
        }
        // Fast path: match persisted profiles directly without cloning every profile
        // or merging auto-discovered roots on every single tool call.
        let found = DataStore::read_file(|data| {
            Ok(data
                .profiles
                .iter()
                .find(|profile| profile.id == workspace_id)
                .cloned())
        })
        .map_err(|error| {
            GatewayError::internal("WORKSPACE_REGISTRY_UNAVAILABLE", error.to_string())
        })?;
        if let Some(profile) = found {
            return if profile.enabled {
                Ok(profile)
            } else {
                Err(GatewayError::not_found(
                    "WORKSPACE_DISABLED",
                    format!("Workspace 已停用，无法被 MCP 选择: {workspace_id}"),
                ))
            };
        }
        self.list()
            .map_err(|message| GatewayError::internal("WORKSPACE_REGISTRY_UNAVAILABLE", message))?
            .into_iter()
            .find(|profile| profile.id == workspace_id)
            .ok_or_else(|| {
                GatewayError::not_found(
                    "WORKSPACE_NOT_FOUND",
                    format!("Workspace 不存在或已被删除: {workspace_id}"),
                )
            })
    }

    /// Compute a deterministic revision hash directly from an already-fetched
    /// descriptor slice without triggering an extra `DataStore::read_file`.
    pub fn revision_for(descriptors: &[WorkspaceDescriptor]) -> u64 {
        let mut ordered: Vec<&WorkspaceDescriptor> = descriptors.iter().collect();
        ordered.sort_by(|left, right| left.id.cmp(&right.id));
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for item in ordered {
            item.id.hash(&mut hasher);
            item.name.hash(&mut hasher);
            item.path.hash(&mut hasher);
        }
        hasher.finish()
    }

    pub fn revision(&self) -> Result<u64, String> {
        let items = self.descriptors()?;
        Ok(Self::revision_for(&items))
    }

    #[cfg(test)]
    pub(crate) fn from_profiles(profiles: Vec<WorkspaceProfile>) -> Self {
        Self {
            profiles_override: Some(Arc::new(profiles)),
        }
    }
}
