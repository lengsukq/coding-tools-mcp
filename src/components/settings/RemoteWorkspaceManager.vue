<script setup lang="ts">
import { computed, ref } from "vue";
import { ask } from "@tauri-apps/plugin-dialog";
import { Plus, RefreshCw, Save, SlidersHorizontal } from "@lucide/vue";
import BaseButton from "$src/components/ui/BaseButton.vue";
import ModalDialog from "$src/components/ui/ModalDialog.vue";
import TextField from "$src/components/ui/TextField.vue";
import ToggleSwitch from "$src/components/ui/ToggleSwitch.vue";
import type { PairedPeerStatusDto } from "$lib/api/lan-peers";
import { managePairedPeerWorkspaces } from "$lib/api/lan-peers";
import type { WorkspaceProfile } from "$lib/types";
import { showToast } from "$lib/stores/toast";

const props = defineProps<{ peer: PairedPeerStatusDto }>();
const open = ref(false);
const loading = ref(false);
const saving = ref(false);
const error = ref("");
const workspaces = ref<WorkspaceProfile[]>([]);
const draft = ref<WorkspaceProfile | null>(null);
const draftWasEnabled = ref(true);
const draftOriginallyAllowedGlobalEdit = ref(false);
const creating = ref(false);
const newName = ref("");
const newPath = ref("");
const showAdvanced = ref(false);
const canManage = computed(() => props.peer.enabled && props.peer.online && props.peer.trustLevel === "full");

async function refresh() {
  if (loading.value) return;
  loading.value = true;
  error.value = "";
  try {
    const result = await managePairedPeerWorkspaces({ deviceId: props.peer.deviceId, action: "list" });
    workspaces.value = result.workspaces ?? [];
  } catch (cause) {
    error.value = String(cause);
  } finally {
    loading.value = false;
  }
}

async function openManager() {
  open.value = true;
  draft.value = null;
  creating.value = false;
  await refresh();
}

function editWorkspace(profile: WorkspaceProfile) {
  draft.value = JSON.parse(JSON.stringify(profile)) as WorkspaceProfile;
  draftWasEnabled.value = profile.enabled !== false;
  draftOriginallyAllowedGlobalEdit.value = profile.runtime.allow_global_edit === true;
  creating.value = false;
  showAdvanced.value = false;
}

function beginCreate() {
  draft.value = null;
  creating.value = true;
  newName.value = "";
  newPath.value = "";
  error.value = "";
}

function cancelEditor() {
  draft.value = null;
  creating.value = false;
  error.value = "";
}

async function createWorkspace() {
  if (saving.value) return;
  if (!newName.value.trim() || !newPath.value.trim()) {
    error.value = "请填写项目名称和目标设备上的绝对目录路径。";
    return;
  }
  saving.value = true;
  error.value = "";
  try {
    const result = await managePairedPeerWorkspaces({
      deviceId: props.peer.deviceId,
      action: "create",
      name: newName.value.trim(),
      path: newPath.value.trim(),
    });
    await refresh();
    if (result.workspace) editWorkspace(result.workspace);
    else cancelEditor();
    showToast("已在目标设备新增工作区", { kind: "success" });
  } catch (cause) {
    error.value = String(cause);
  } finally {
    saving.value = false;
  }
}

async function saveWorkspace() {
  const current = draft.value;
  if (!current || saving.value) return;
  if (!current.name.trim() || !current.path.trim()) {
    error.value = "工作区名称和目录路径不能为空。";
    return;
  }
  const enablingGlobalEdit = current.id === "default" && current.runtime.allow_global_edit === true && !draftOriginallyAllowedGlobalEdit.value;
  const enablingDangerousWorkspace = !draftWasEnabled.value && current.enabled && current.runtime.permission_mode === "dangerous";
  if (enablingGlobalEdit || enablingDangerousWorkspace) {
    const confirmed = await ask(
      enablingGlobalEdit
        ? `即将在「${props.peer.deviceName}」开启默认工作区全局编辑。MCP 客户端将可以修改目标设备当前用户有权限写入的任意目录，包括外置磁盘。确定继续吗？`
        : `即将在「${props.peer.deviceName}」启用 ${current.name} 并使用 Dangerous 执行策略。命令以目标设备当前用户权限运行。确定继续吗？`,
      { title: enablingGlobalEdit ? "启用远端全局编辑" : "启用远端高权限工作区", kind: "warning", okLabel: "确认启用", cancelLabel: "取消" },
    );
    if (!confirmed) return;
  }
  saving.value = true;
  error.value = "";
  try {
    await managePairedPeerWorkspaces({
      deviceId: props.peer.deviceId,
      action: "update",
      workspaceId: current.id,
      profile: current,
    });
    await refresh();
    draft.value = null;
    showToast("目标设备工作区配置已保存", { kind: "success" });
  } catch (cause) {
    error.value = String(cause);
  } finally {
    saving.value = false;
  }
}

function updateRuntime(key: string, value: unknown) {
  if (!draft.value) return;
  draft.value.runtime = { ...draft.value.runtime, [key]: value };
}
</script>

<template>
  <div>
    <BaseButton variant="secondary" size="sm" :disabled="!canManage" title="查看和修改目标设备上的工作区" @click="openManager">
      <SlidersHorizontal :size="13" />管理项目
    </BaseButton>
    <ModalDialog
      :open="open"
      :title="draft ? '编辑远端工作区' : creating ? '新增远端工作区' : `管理「${peer.deviceName}」的项目`"
      :description="draft ? '修改内容会保存到目标设备本机，不会删除项目目录或源代码。' : '新增项目只注册目标设备上已存在的目录，不会创建或移动目录。'"
      :dismissible="!saving"
      @close="open = false"
    >
      <div class="ui-stack">
        <div v-if="error" class="ui-banner ui-banner--warning" role="alert">{{ error }}</div>

        <template v-if="!draft && !creating">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <p class="text-xs text-[var(--ui-text-muted)]">{{ workspaces.length }} 个项目 · {{ workspaces.filter((item) => item.enabled !== false).length }} 个已启用</p>
            <div class="flex gap-2">
              <BaseButton variant="ghost" size="sm" :busy="loading" @click="refresh"><RefreshCw :size="13" />刷新</BaseButton>
              <BaseButton size="sm" :disabled="!canManage" @click="beginCreate"><Plus :size="13" />新增项目</BaseButton>
            </div>
          </div>
          <div v-if="loading && !workspaces.length" class="py-6 text-center text-xs text-[var(--ui-text-muted)]">正在读取远端项目…</div>
          <div v-else-if="!workspaces.length" class="rounded-xl border border-dashed border-[var(--ui-line)] p-5 text-center text-xs text-[var(--ui-text-muted)]">目标设备尚未注册工作区。</div>
          <div v-else class="grid gap-2">
            <div v-for="item in workspaces" :key="item.id" class="ui-inset flex flex-wrap items-center justify-between gap-3 p-3">
              <div class="min-w-0 flex-1">
                <div class="flex flex-wrap items-center gap-2">
                  <strong class="text-sm">{{ item.name }}</strong>
                  <span class="rounded-full border border-[var(--ui-line)] px-2 py-0.5 text-[10px]" :class="item.enabled === false ? 'text-[var(--ui-text-muted)]' : 'text-[var(--ui-success)]'">{{ item.enabled === false ? "已停用" : "已启用" }}</span>
                </div>
                <p class="mt-1 break-all font-mono text-[11px] text-[var(--ui-text-muted)]">{{ item.path }}</p>
              </div>
              <BaseButton variant="secondary" size="sm" :disabled="!canManage" @click="editWorkspace(item)">编辑配置</BaseButton>
            </div>
          </div>
        </template>

        <template v-else-if="creating">
          <TextField v-model="newName" label="项目名称" placeholder="例如：OpalDesk" :disabled="saving" />
          <TextField v-model="newPath" label="目标设备上的绝对目录路径" placeholder="/Users/username/code/project" :disabled="saving" />
          <p class="text-xs leading-5 text-[var(--ui-text-muted)]">路径必须是目标设备上已经存在的目录。新增只登记项目，不会自动创建目录。</p>
          <div class="flex justify-end gap-2">
            <BaseButton variant="ghost" :disabled="saving" @click="cancelEditor">取消</BaseButton>
            <BaseButton :busy="saving" @click="createWorkspace"><Plus :size="13" />创建项目配置</BaseButton>
          </div>
        </template>

        <template v-else-if="draft">
          <TextField v-model="draft.name" label="项目名称" :disabled="saving" />
          <TextField v-model="draft.path" label="目标设备上的绝对目录路径" :disabled="saving" />
          <ToggleSwitch :model-value="draft.enabled !== false" label="启用工作区" description="停用后不会出现在 MCP 工作区列表中，也无法被选择。" :disabled="saving" @update:model-value="draft.enabled = $event" />
          <div class="ui-inset p-4">
            <div class="mb-3 text-xs font-semibold">执行权限</div>
            <ToggleSwitch
              v-if="draft.id === 'default'"
              :model-value="draft.runtime.allow_global_edit === true"
              label="允许默认工作区全局编辑"
              description="允许修改目标设备上当前用户有权限写入的所有目录。"
              :disabled="saving"
              @update:model-value="draft.runtime.allow_global_edit = $event"
            />
            <label class="block text-xs text-[var(--ui-text-secondary)]">权限模式
              <select class="ui-input mt-1 w-full" :value="draft.runtime.permission_mode" :disabled="saving" @change="updateRuntime('permission_mode', ($event.target as HTMLSelectElement).value)">
                <option value="safe">Safe · 严格限制</option>
                <option value="trusted">Trusted · 常规开发</option>
                <option value="dangerous">Dangerous · 跳过权限门禁</option>
              </select>
            </label>
            <ToggleSwitch :model-value="draft.runtime.inherit_global_execution_policy === true" label="继承全局执行策略" description="命令白名单与权限模式由目标设备的全局设置统一控制。" :disabled="saving" @update:model-value="updateRuntime('inherit_global_execution_policy', $event)" />
            <ToggleSwitch :model-value="draft.runtime.allow_high_risk_writes === true" label="允许修改高风险仓库文件" description="允许 Patch 修改依赖、构建配置、README 等受保护文件；.git 仍受保护。" :disabled="saving" @update:model-value="updateRuntime('allow_high_risk_writes', $event)" />
            <ToggleSwitch :model-value="draft.runtime.native_terminal === true" label="原生登录终端环境" description="全命令模式下加载目标设备用户的 Login + Interactive Shell 配置。" :disabled="saving || draft.runtime.permission_mode !== 'dangerous' || draft.runtime.inherit_global_execution_policy === true || draft.id === 'default' && draft.runtime.allow_global_edit !== true" @update:model-value="updateRuntime('native_terminal', $event)" />
            <ToggleSwitch :model-value="draft.runtime.workspace_local_entries !== false" label="允许工作区本地可执行文件" :disabled="saving" @update:model-value="updateRuntime('workspace_local_entries', $event)" />
          </div>
          <label class="block text-xs text-[var(--ui-text-secondary)]">命令白名单
            <textarea class="ui-input mt-1 min-h-20 w-full font-mono text-xs" :value="draft.runtime.allowed_commands ?? ''" :disabled="saving" @input="updateRuntime('allowed_commands', ($event.target as HTMLTextAreaElement).value)" />
          </label>
          <label class="block text-xs text-[var(--ui-text-secondary)]">额外可执行文件目录
            <textarea class="ui-input mt-1 min-h-16 w-full font-mono text-xs" :value="draft.runtime.executable_paths ?? ''" :disabled="saving" @input="updateRuntime('executable_paths', ($event.target as HTMLTextAreaElement).value)" />
          </label>
          <label class="block text-xs text-[var(--ui-text-secondary)]">额外只读文件目录
            <textarea class="ui-input mt-1 min-h-16 w-full font-mono text-xs" :value="draft.runtime.additional_read_directories ?? ''" :disabled="saving" @input="updateRuntime('additional_read_directories', ($event.target as HTMLTextAreaElement).value)" />
          </label>
          <label class="block text-xs text-[var(--ui-text-secondary)]">AI 项目指令
            <textarea class="ui-input mt-1 min-h-24 w-full text-xs" :value="draft.runtime.ai_instructions ?? ''" :disabled="saving" @input="updateRuntime('ai_instructions', ($event.target as HTMLTextAreaElement).value)" />
          </label>
          <details class="ui-disclosure" :open="showAdvanced">
            <summary @click="showAdvanced = !showAdvanced">高级配置</summary>
            <div class="ui-disclosure-body">
              <label class="block text-xs text-[var(--ui-text-secondary)]">MCP 工具档位
                <select class="ui-input mt-1 w-full" :value="draft.runtime.tool_profile" :disabled="saving" @change="updateRuntime('tool_profile', ($event.target as HTMLSelectElement).value)">
                  <option value="compact">Compact · 精简</option>
                  <option value="core">Core · 标准</option>
                  <option value="advanced">Advanced · 完整工具集</option>
                  <option value="read-only">Read-only · 只读</option>
                  <option value="compat-readonly-all">Compat Read-only · 兼容只读</option>
                </select>
              </label>
              <ToggleSwitch :model-value="draft.runtime.history_recording !== false" label="记录开发历史" :disabled="saving" @update:model-value="updateRuntime('history_recording', $event)" />
              <label class="block text-xs text-[var(--ui-text-secondary)]">脚本扩展名
                <input class="ui-input mt-1 w-full" :value="draft.runtime.workspace_script_extensions ?? ''" :disabled="saving" @input="updateRuntime('workspace_script_extensions', ($event.target as HTMLInputElement).value)" />
              </label>
            </div>
          </details>
          <div class="flex flex-wrap justify-between gap-2">
            <BaseButton variant="ghost" :disabled="saving" @click="cancelEditor">返回列表</BaseButton>
            <BaseButton :busy="saving" @click="saveWorkspace"><Save :size="13" />保存远端配置</BaseButton>
          </div>
        </template>
      </div>
    </ModalDialog>
  </div>
</template>
