import { listWorkspaces } from "$lib/api/workspaces";
import type { WorkspaceProfile } from "$lib/types";
import { WORKSPACE_NAV } from "$lib/ui-model";

export interface RuntimePolicyDraft {
  toolProfile: string;
  permissionMode: string;
  inheritGlobalExecutionPolicy: boolean;
  allowedCommands: string;
  executablePaths: string;
  additionalReadDirectories: string;
  aiInstructions: string;
  instructionSources: string[];
  skillSources: string[];
  customInstructionPaths: string;
  customSkillPaths: string;
  disabledInstructionIds: string[];
  disabledSkillIds: string[];
  workspaceLocalEntries: boolean;
  workspaceScriptExtensions: string;
  nativeTerminal: boolean;
  allowGlobalEdit: boolean;
}

export type WorkspaceTab = (typeof WORKSPACE_NAV)[number]["value"];

export const WORKSPACE_TABS: ReadonlyArray<{ value: WorkspaceTab; label: string }> = WORKSPACE_NAV;

export interface WorkspaceSnapshot {
  items: WorkspaceProfile[];
  profile: WorkspaceProfile | null;
}

export function normalizeWorkspaceProfile(profile: WorkspaceProfile): WorkspaceProfile {
  const runtime = profile.runtime ?? ({} as WorkspaceProfile["runtime"]);

  return {
    ...profile,
    runtime: {
      ...runtime,
      tool_profile: runtime.tool_profile ?? "core",
      permission_mode: runtime.permission_mode ?? "safe",
      inherit_global_execution_policy: runtime.inherit_global_execution_policy ?? false,
      allow_high_risk_writes: runtime.allow_high_risk_writes ?? false,
      allow_global_edit: runtime.allow_global_edit ?? false,
      native_terminal: runtime.native_terminal ?? false,
    },
  };
}
export async function loadWorkspaceSnapshot(id: string): Promise<WorkspaceSnapshot> {
  const items = (await listWorkspaces()).map(normalizeWorkspaceProfile);
  const profile = items.find((item) => item.id === id) ?? null;
  return { items, profile };
}

export function withRuntimePolicy(
  profile: WorkspaceProfile,
  draft: RuntimePolicyDraft,
): WorkspaceProfile {
  return {
    ...profile,
    runtime: {
      ...profile.runtime,
      tool_profile: draft.toolProfile,
      permission_mode: draft.permissionMode,
      inherit_global_execution_policy: draft.inheritGlobalExecutionPolicy,
      allowed_commands: draft.allowedCommands,
      executable_paths: draft.executablePaths,
      additional_read_directories: draft.additionalReadDirectories,
      ai_instructions: draft.aiInstructions,
      instruction_sources: draft.instructionSources,
      skill_sources: draft.skillSources,
      custom_instruction_paths: draft.customInstructionPaths,
      custom_skill_paths: draft.customSkillPaths,
      disabled_instruction_ids: draft.disabledInstructionIds,
      disabled_skill_ids: draft.disabledSkillIds,
      workspace_local_entries: draft.workspaceLocalEntries,
      workspace_script_extensions: draft.workspaceScriptExtensions,
      native_terminal: draft.nativeTerminal,
    },
  };
}

export function withHistoryContext(
  profile: WorkspaceProfile,
  recording: boolean,
  selectedSessions: number[],
): WorkspaceProfile {
  return {
    ...profile,
    runtime: {
      ...profile.runtime,
      history_recording: recording,
      history_context_sessions: selectedSessions,
    },
  };
}
