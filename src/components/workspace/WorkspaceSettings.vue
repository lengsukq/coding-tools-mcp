<script setup lang="ts">
import { FolderInput, ShieldAlert, Trash2 } from "@lucide/vue";
import { open } from "@tauri-apps/plugin-dialog";
import { computed, reactive, ref, watch } from "vue";
import { showToast } from "$lib/stores/toast";
import type { WorkspaceProfile } from "$lib/types";
import { useUnsavedChanges } from "$lib/unsaved-changes";
import BaseButton from "../ui/BaseButton.vue";
import ConfirmDialog from "../ui/ConfirmDialog.vue";
import GlassCard from "../ui/GlassCard.vue";
import SaveBar from "../ui/SaveBar.vue";
import TextField from "../ui/TextField.vue";
import ToggleSwitch from "../ui/ToggleSwitch.vue";
import ChatGptSessionPrompt from "./ChatGptSessionPrompt.vue";

const props = defineProps<{
  profile: WorkspaceProfile;
  onSave: (draft: { name: string; path: string; enabled: boolean; allowHighRiskWrites: boolean; allowGlobalEdit: boolean }) => Promise<void>;
}>();
defineEmits<{ delete: [] }>();

const draft = reactive({
  name: props.profile.name,
  path: props.profile.path,
  enabled: props.profile.enabled !== false,
  allowHighRiskWrites: props.profile.runtime.allow_high_risk_writes ?? false,
  allowGlobalEdit: props.profile.runtime.allow_global_edit ?? false,
});
const saving = ref(false);
const highRiskConfirmOpen = ref(false);
const enableConfirmOpen = ref(false);
const globalEditConfirmOpen = ref(false);
const confirmedWorkspaceEnable = ref(false);
const confirmedGlobalEdit = ref(false);
const confirmedHighRiskWrites = ref(false);
const saveError = ref("");

watch(
  () => [props.profile.name, props.profile.path, props.profile.enabled, props.profile.runtime.allow_high_risk_writes, props.profile.runtime.allow_global_edit] as const,
  ([name, path, enabled, allowHighRiskWrites, allowGlobalEdit]) => {
    if (dirty.value && !saving.value) return;
    draft.name = name;
    draft.path = path;
    draft.enabled = enabled !== false;
    draft.allowHighRiskWrites = allowHighRiskWrites ?? false;
    draft.allowGlobalEdit = allowGlobalEdit ?? false;
  },
);

const infoDirty = computed(() => draft.name.trim() !== props.profile.name || draft.path !== props.profile.path || draft.enabled !== (props.profile.enabled !== false));
const securityDirty = computed(() => draft.allowHighRiskWrites !== (props.profile.runtime.allow_high_risk_writes ?? false) || draft.allowGlobalEdit !== (props.profile.runtime.allow_global_edit ?? false));
const dirty = computed(() => infoDirty.value || securityDirty.value);
const enablingHighRiskWrites = computed(() => draft.allowHighRiskWrites && !(props.profile.runtime.allow_high_risk_writes ?? false));
const enablingWorkspace = computed(() => draft.enabled && props.profile.enabled === false);
const enablingGlobalEdit = computed(() => draft.allowGlobalEdit && !(props.profile.runtime.allow_global_edit ?? false));

async function choosePath() {
  try {
    const result = await open({ directory: true, multiple: false, defaultPath: draft.path });
    if (result && !Array.isArray(result)) draft.path = result;
  } catch (error) {
    showToast(String(error), { title: "选择目录失败", kind: "error" });
  }
}

function confirmSave(kind: "workspace" | "global-edit" | "high-risk") {
  if (kind === "workspace") enableConfirmOpen.value = false;
  if (kind === "global-edit") globalEditConfirmOpen.value = false;
  if (kind === "high-risk") highRiskConfirmOpen.value = false;
  if (kind === "workspace") confirmedWorkspaceEnable.value = true;
  if (kind === "global-edit") confirmedGlobalEdit.value = true;
  if (kind === "high-risk") confirmedHighRiskWrites.value = true;
  advanceConfirmations();
}

function advanceConfirmations() {
  if (enablingWorkspace.value && !confirmedWorkspaceEnable.value) {
    enableConfirmOpen.value = true;
    return;
  }
  if (enablingGlobalEdit.value && !confirmedGlobalEdit.value) {
    globalEditConfirmOpen.value = true;
    return;
  }
  if (enablingHighRiskWrites.value && !confirmedHighRiskWrites.value) {
    highRiskConfirmOpen.value = true;
    return;
  }
  void save();
}

async function save() {
  if (saving.value || !dirty.value) return false;
  const name = draft.name.trim();
  if (!name) {
    saveError.value = "工作区名称不能为空";
    return false;
  }
  if (!draft.path.trim()) {
    saveError.value = "请选择项目目录";
    return false;
  }
  saveError.value = "";
  saving.value = true;
  try {
    await props.onSave({ name, path: draft.path, enabled: draft.enabled, allowHighRiskWrites: draft.allowHighRiskWrites, allowGlobalEdit: draft.allowGlobalEdit });
    draft.name = name;
    highRiskConfirmOpen.value = false;
    enableConfirmOpen.value = false;
    globalEditConfirmOpen.value = false;
    confirmedWorkspaceEnable.value = false;
    confirmedGlobalEdit.value = false;
    confirmedHighRiskWrites.value = false;
    showToast("工作区设置已保存", { kind: "success" });
    return true;
  } catch (error) {
    saveError.value = String(error);
    highRiskConfirmOpen.value = false;
    enableConfirmOpen.value = false;
    globalEditConfirmOpen.value = false;
    return false;
  } finally {
    saving.value = false;
  }
}

function requestSave() {
  if (saving.value || !dirty.value) return;
  confirmedWorkspaceEnable.value = false;
  confirmedGlobalEdit.value = false;
  confirmedHighRiskWrites.value = false;
  advanceConfirmations();
}

useUnsavedChanges("工作区信息与仓库保护", dirty, async () => {
  if (enablingWorkspace.value) {
    throw new Error("请取消离开，并在工作区设置中确认启用后再保存。");
  }
  if (enablingHighRiskWrites.value) {
    throw new Error("请取消离开，在工作区设置中确认开启高风险文件写入后再保存。");
  }
  if (enablingGlobalEdit.value) {
    throw new Error("请取消离开，在工作区设置中确认开启默认工作区全局编辑后再保存。");
  }
  return save();
});
</script>

<template>
  <div class="ui-stack animate-fade-in-up">
    <GlassCard>
      <ChatGptSessionPrompt />
    </GlassCard>

    <GlassCard>
      <div class="ui-section-heading">
        <div>
          <h2>基本信息与仓库保护</h2>
          <p>工作区显示名称、本地路径及受保护配置文件的写入门禁。</p>
        </div>
      </div>

      <div class="space-y-4">
        <div class="ui-two-col items-end">
          <TextField
            v-model="draft.name"
            label="工作区显示名称"
            :disabled="saving"
            :error="saveError && !draft.name.trim() ? saveError : undefined"
          />
          <div class="flex items-end gap-2">
            <div class="min-w-0 flex-1">
              <TextField v-model="draft.path" label="本地项目根目录" :disabled="saving" />
            </div>
            <BaseButton class="mb-0.5" :disabled="saving" variant="secondary" @click="choosePath">
              <FolderInput :size="14" /> 选择目录
            </BaseButton>
          </div>
        </div>

        <div class="ui-inset p-4">
          <ToggleSwitch
            v-if="profile.id === 'default'"
            v-model="draft.allowGlobalEdit"
            :disabled="saving || !draft.enabled"
            label="允许默认工作区全局编辑"
            description="开启后允许 MCP 修改当前系统用户有权限写入的任意目录；关闭时默认工作区保持全局只读。此权限独立于高风险仓库文件保护。"
          />
        </div>

        <div class="ui-inset p-4">
          <ToggleSwitch
            v-model="draft.enabled"
            :disabled="saving"
            label="启用此工作区"
            description="关闭后仍保留在设备管理列表中，但不会暴露给 MCP 客户端，也不能被 workspace_select 选中。"
          />
        </div>

        <div class="ui-inset p-4">
          <div class="mb-2 flex items-center gap-1.5 text-xs font-semibold text-[var(--ui-warning)]">
            <ShieldAlert :size="14" /> 关键配置文件保护策略
          </div>
          <ToggleSwitch
            v-model="draft.allowHighRiskWrites"
            :disabled="saving"
            label="允许 AI 修改高风险仓库文件"
            description="开启后允许 Patch 修改 .github/**、依赖清单/锁文件、构建配置、README/LICENSE 等受保护文件；删除高风险文件仍需确认，.git/** 永远不可写。"
          />
        </div>

        <SaveBar :dirty="dirty" :busy="saving" :error="saveError" @save="requestSave" />
      </div>
    </GlassCard>

    <GlassCard v-if="profile.id !== 'default'" class="border-[color-mix(in_srgb,var(--ui-danger)_24%,var(--ui-line))]">
      <div class="flex flex-wrap items-center justify-between gap-4">
        <div class="flex min-w-0 items-center gap-3.5">
          <div class="grid h-10 w-10 shrink-0 place-items-center rounded-full bg-[var(--ui-danger-soft)] text-[var(--ui-danger)]">
            <Trash2 :size="17" />
          </div>
          <div class="min-w-0">
            <h2 class="text-base font-semibold">移除工作区</h2>
            <p class="mt-0.5 text-xs leading-5 text-[var(--ui-text-secondary)]">仅从 Coding Tools MCP 注册表中移除此工作区，磁盘上的源代码与 Git 仓库完好保留。</p>
          </div>
        </div>
        <BaseButton variant="danger" size="sm" @click="$emit('delete')">
          <Trash2 :size="14" /> 移除工作区
        </BaseButton>
      </div>
    </GlassCard>

    <ConfirmDialog
      :open="highRiskConfirmOpen"
      title="开启高风险文件写入"
      message="确定允许 AI 修改当前工作区的高风险仓库文件？"
      detail="开启后可修改 .github/**、依赖清单/锁文件、构建配置、README/LICENSE 等受保护文件；删除高风险文件仍需显式确认，.git/** 仍保持不可写。"
      confirm-text="确认开启"
      severity="danger"
      :busy="saving"
      @confirm="confirmSave('high-risk')"
      @cancel="highRiskConfirmOpen = false"
    />
    <ConfirmDialog
      :open="enableConfirmOpen"
      :title="profile.id === 'default' ? '启用全权限默认工作区' : '启用工作区'"
      :message="profile.id === 'default' ? '启用后，MCP 客户端可以读取当前用户有权限访问的所有目录。默认仍为只读；全局编辑和原生终端需要分别开启。' : '启用后，MCP 客户端即可选择并访问此工作区。'"
      :detail="profile.id === 'default' ? '起始目录：' + draft.path + '。文件访问仍受当前 macOS 用户自身的系统权限限制。' : draft.path"
      confirm-text="确认启用"
      severity="danger"
      :busy="saving"
      @confirm="confirmSave('workspace')"
      @cancel="enableConfirmOpen = false"
    />
    <ConfirmDialog
      :open="globalEditConfirmOpen"
      title="开启默认工作区全局编辑"
      message="AI 将可以修改当前 macOS 用户有权限写入的任意目录，包括其他项目、配置目录及外置磁盘。"
      detail="这不是沙箱，也不会绕过 macOS 文件权限。建议默认保持关闭；高风险命令仍需本机临时授权。"
      confirm-text="确认开启全局编辑"
      severity="danger"
      :busy="saving"
      @confirm="confirmSave('global-edit')"
      @cancel="globalEditConfirmOpen = false"
    />
  </div>
</template>
