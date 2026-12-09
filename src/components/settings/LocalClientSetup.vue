<script setup lang="ts">
import { ref } from "vue";
import { configureLocalHarness, detectLocalHarnesses, type LocalHarnessPlan } from "$lib/api/upstream-mcp";
import { prepareGeminiLocalBridge } from "$lib/api/global-gateway";
import BaseButton from "$src/components/ui/BaseButton.vue";
import GlassCard from "$src/components/ui/GlassCard.vue";
import SelectField from "$src/components/ui/SelectField.vue";
import { showToast } from "$lib/stores/toast";

const props = defineProps<{ running: boolean; endpoint: string }>();
const emit = defineEmits<{ "open-backups": [] }>();
const plans = ref<LocalHarnessPlan[]>([]);
const scanned = ref(false);
const scanning = ref(false);
const applying = ref(false);
const selected = ref<LocalHarnessPlan | null>(null);
const error = ref("");
const manualOpen = ref(false);
const preparing = ref(false);
const client = ref("codex");
const manualConfig = ref("");
const clients = [
  { value: "codex", label: "Codex" },
  { value: "claude_code", label: "Claude Code" },
  { value: "cursor", label: "Cursor" },
  { value: "claude_desktop", label: "Claude Desktop" },
  { value: "gemini_cli", label: "Gemini CLI" },
  { value: "antigravity", label: "Antigravity" },
  { value: "opencode", label: "OpenCode" },
];
const configPaths: Record<string, string> = {
  codex: "~/.codex/config.toml",
  claude_code: "~/.claude.json",
  cursor: "~/.cursor/mcp.json",
  claude_desktop: "Claude Desktop 的本地 MCP 配置文件",
  gemini_cli: "~/.gemini/settings.json",
  antigravity: "~/.gemini/antigravity/mcp_config.json",
  opencode: "~/.config/opencode/opencode.json",
};
function changeClient(value: string) {
  client.value = value;
  manualConfig.value = "";
}
async function generateManualConfig() {
  if (!props.running || preparing.value) return;
  preparing.value = true;
  error.value = "";
  manualConfig.value = "";
  const target = client.value;
  const endpoint = props.endpoint;
  try {
    const bridge = await prepareGeminiLocalBridge();
    if (target !== client.value || endpoint !== props.endpoint) return;
    const command = bridge.binaryPath;
    const args = ["mcp-stdio", endpoint];
    if (target === "codex") {
      manualConfig.value = `[mcp_servers.coding-tools]\ncommand = ${JSON.stringify(command)}\nargs = ${JSON.stringify(args)}`;
    } else if (target === "opencode") {
      manualConfig.value = JSON.stringify({ mcp: { "coding-tools": { type: "local", command: [command, ...args], enabled: true } } }, null, 2);
    } else {
      manualConfig.value = JSON.stringify({ mcpServers: { "coding-tools": { ...(target === "claude_code" ? { type: "stdio" } : {}), command, args } } }, null, 2);
    }
  } catch (e) { error.value = String(e); } finally { preparing.value = false; }
}
async function copyManualConfig() {
  try {
    await navigator.clipboard.writeText(manualConfig.value);
    showToast("接入配置已复制", { kind: "success" });
  } catch (e) { error.value = String(e); }
}

async function scan() {
  if (scanning.value || applying.value) return;
  scanning.value = true;
  selected.value = null;
  error.value = "";
  try {
    plans.value = await detectLocalHarnesses();
    scanned.value = true;
  } catch (e) {
    error.value = String(e);
  } finally { scanning.value = false; }
}

async function apply() {
  const plan = selected.value;
  if (!plan || applying.value || plan.warning || plan.alreadyConfigured) return;
  applying.value = true;
  error.value = "";
  try {
    await configureLocalHarness(plan.sourceClient, plan.revision);
    selected.value = null;
    showToast("已添加 MCP 配置，请重启 AI 客户端并验证连接。", { kind: "success" });
  } catch (e) {
    error.value = String(e);
    return;
  } finally { applying.value = false; }
  await scan();
}
</script>

<template>
  <GlassCard>
    <div class="ui-section-heading">
      <div>
        <h2>自动配置本机 AI 客户端</h2>
        <p>检测已有的客户端配置文件，预览后只添加 Coding Tools MCP，不移除其他服务。</p>
      </div>
      <BaseButton size="sm" :busy="scanning" :disabled="applying" @click="scan">{{ scanned ? "重新检测" : "检测本机客户端" }}</BaseButton>
    </div>
    <p v-if="error" role="alert" class="ui-banner ui-banner--warning mt-3">{{ error }}</p>
    <p v-if="scanned && !plans.length" class="mt-3 text-xs text-[var(--ui-text-muted)]">没有找到支持的客户端配置文件。请先打开对应客户端，或使用手动接入。</p>
    <div v-for="plan in plans" :key="plan.sourceClient" class="ui-inset mt-2 p-3">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="min-w-0">
          <strong class="text-sm">{{ plan.sourceLabel }}</strong>
          <p class="break-all text-xs text-[var(--ui-text-muted)]">{{ plan.displayPath }}</p>
          <p v-if="plan.warning" class="mt-1 text-xs text-[var(--ui-warning)]">{{ plan.warning }}</p>
        </div>
        <span v-if="plan.alreadyConfigured" class="text-xs text-[var(--ui-success)]">已存在配置（未验证连接）</span>
        <BaseButton v-else size="sm" variant="secondary" :disabled="!!plan.warning || applying || !running" @click="selected = plan">预览并配置</BaseButton>
      </div>
      <div v-if="selected?.sourceClient === plan.sourceClient" class="mt-3 space-y-2 border-t border-[var(--ui-line)] pt-3">
        <p class="text-xs text-[var(--ui-text-secondary)]">仅新增下方配置，自动备份原文件。不会移除已有 MCP，也不会关闭认证。</p>
        <pre class="overflow-auto whitespace-pre-wrap break-all text-xs">{{ plan.entryPreview }}</pre>
        <div class="flex flex-wrap gap-2">
          <BaseButton size="sm" :busy="applying" :disabled="!running" @click="apply">确认添加并备份</BaseButton>
          <BaseButton size="sm" variant="ghost" :disabled="applying" @click="selected = null">取消</BaseButton>
        </div>
      </div>
    </div>
    <p v-if="!running" class="mt-2 text-xs text-[var(--ui-text-muted)]">可以先检测客户端；启动 MCP 服务后才能写入配置。</p>
    <BaseButton class="mt-3" size="sm" variant="secondary" :aria-expanded="manualOpen" @click="manualOpen = !manualOpen">{{ manualOpen ? "收起手动接入" : "手动接入其他客户端" }}</BaseButton>
    <div v-if="manualOpen" class="ui-inset mt-3 space-y-3 p-3">
      <SelectField :model-value="client" :options="clients" label="选择客户端" :disabled="preparing" @update:model-value="changeClient" />
      <p class="text-xs text-[var(--ui-text-secondary)]">生成本机原生桥接配置，无需公网或额外复制 Token。将配置合并到 {{ configPaths[client] }}，不要覆盖已有设置；保存后重启客户端。</p>
      <BaseButton size="sm" :busy="preparing" :disabled="!running" @click="generateManualConfig">生成接入配置</BaseButton>
      <template v-if="manualConfig">
        <pre class="overflow-auto whitespace-pre-wrap break-all text-xs">{{ manualConfig }}</pre>
        <BaseButton size="sm" variant="secondary" @click="copyManualConfig">复制配置片段</BaseButton>
      </template>
    </div>
    <BaseButton class="mt-3" size="sm" variant="ghost" @click="emit('open-backups')">管理配置备份与还原</BaseButton>
  </GlassCard>
</template>
