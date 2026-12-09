<script setup lang="ts">
import { computed, ref } from "vue";
import { CheckCircle2, ChevronDown, ChevronRight, FolderPlus, PlugZap } from "@lucide/vue";
import BaseButton from "$src/components/ui/BaseButton.vue";
import GlassCard from "$src/components/ui/GlassCard.vue";
import { globalMcpRuntimeState, workspaces } from "$lib/stores/app";
import { useClipboard } from "$lib/composables/use-clipboard";
import { persistOnboardingState, readOnboardingState } from "$lib/onboarding";

const emit = defineEmits<{ "add-workspace": []; "open-connection": [] }>();
const { copyText } = useClipboard(1600);
const hasWorkspace = computed(() => workspaces.value.length > 0);
const running = computed(() => globalMcpRuntimeState.value === "running");
const STORAGE_KEY = "coding-tools.quick-start-dismissed";
function readDismissed() {
  try { return localStorage.getItem(STORAGE_KEY) === "1"; } catch { return false; }
}
const verified = ref(readOnboardingState() === "completed");
const showSteps = ref(!verified.value && !readDismissed());
const prompt = "请调用 Coding Tools MCP 的 workspace_list，列出可访问的项目；然后让我选择一个工作区。";
const stepCount = computed(() => Number(hasWorkspace.value) + Number(running.value) + Number(verified.value));

function confirmVerified() {
  if (!running.value || !hasWorkspace.value) return;
  verified.value = true;
  showSteps.value = false;
  persistOnboardingState("completed");
}

function toggleGuide() {
  showSteps.value = !showSteps.value;
  try { localStorage.setItem(STORAGE_KEY, showSteps.value ? "0" : "1"); } catch { /* storage unavailable */ }
}
</script>

<template>
  <GlassCard>
    <div class="ui-section-heading">
      <div>
        <h2>开始使用 Coding Tools MCP</h2>
        <p>让 AI 客户端连接到你的代码项目 · {{ stepCount }}/3 步</p>
      </div>
      <BaseButton variant="ghost" size="sm" :aria-expanded="showSteps" @click="toggleGuide">
        <ChevronDown v-if="showSteps" :size="15" /><ChevronRight v-else :size="15" />
        {{ showSteps ? "收起引导" : "连接引导" }}
      </BaseButton>
    </div>
    <div v-if="showSteps" class="mt-3 grid gap-2">
      <div class="ui-inset flex flex-wrap items-center gap-3 p-3">
        <CheckCircle2 v-if="hasWorkspace" :size="20" class="text-[var(--ui-success)]" />
        <FolderPlus v-else :size="20" class="text-[var(--ui-accent)]" />
        <div class="min-w-0 flex-1">
          <strong class="text-sm">1. 添加一个项目</strong>
          <p class="mt-1 text-xs text-[var(--ui-text-secondary)]">{{ hasWorkspace ? '已添加 ' + workspaces.length + ' 个工作区' : '选择代码所在的文件夹，只共享需要开发的项目。' }}</p>
        </div>
        <BaseButton size="sm" :variant="hasWorkspace ? 'secondary' : 'primary'" @click="emit('add-workspace')">添加项目</BaseButton>
      </div>
      <div class="ui-inset flex flex-wrap items-center gap-3 p-3">
        <CheckCircle2 v-if="running" :size="20" class="text-[var(--ui-success)]" />
        <PlugZap v-else :size="20" class="text-[var(--ui-accent)]" />
        <div class="min-w-0 flex-1">
          <strong class="text-sm">2. 启动 MCP 并连接 AI</strong>
          <p class="mt-1 text-xs text-[var(--ui-text-secondary)]">{{ running ? '本机服务运行中；接下来在 AI 客户端添加连接。' : '在连接页面启动服务。本机使用不需要公网隧道。' }}</p>
        </div>
        <BaseButton size="sm" :variant="hasWorkspace ? 'primary' : 'secondary'" @click="emit('open-connection')">{{ running ? '连接 AI 客户端' : '前往启动' }}</BaseButton>
      </div>
      <div class="ui-inset flex flex-wrap items-center gap-3 p-3">
        <CheckCircle2 v-if="verified" :size="20" class="text-[var(--ui-success)]" />
        <span v-else class="grid h-5 w-5 shrink-0 place-items-center text-xs font-semibold text-[var(--ui-text-muted)]">3</span>
        <div class="min-w-0 flex-1">
          <strong class="text-sm">3. 在 AI 对话中验证{{ verified ? " · 曾由你确认" : "" }}</strong>
          <p class="mt-1 text-xs text-[var(--ui-text-secondary)]">连接后发送验证提示词；AI 能列出你的项目才表示接入成功。</p>
        </div>
        <BaseButton size="sm" variant="secondary" @click="copyText(prompt, { key: 'quick-start-prompt', label: '验证提示词' })">复制验证提示词</BaseButton>
        <BaseButton v-if="!verified" size="sm" :disabled="!running || !hasWorkspace" @click="confirmVerified">我已验证成功</BaseButton>
      </div>
    </div>
    <div v-else class="mt-2 flex flex-wrap items-center justify-between gap-2">
      <span class="text-xs text-[var(--ui-text-secondary)]">{{ running ? 'MCP 服务运行中' : 'MCP 服务尚未运行' }} · {{ workspaces.length }} 个工作区</span>
      <BaseButton size="sm" variant="secondary" @click="emit('open-connection')">连接 AI 客户端</BaseButton>
    </div>
  </GlassCard>
</template>
