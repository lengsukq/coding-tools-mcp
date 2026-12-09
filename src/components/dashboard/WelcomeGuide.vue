<script setup lang="ts">
import { computed } from "vue";
import { FolderPlus, PlugZap, TerminalSquare } from "@lucide/vue";
import BaseButton from "$src/components/ui/BaseButton.vue";
import ModalDialog from "$src/components/ui/ModalDialog.vue";
import { globalMcpRuntimeState, workspaces } from "$lib/stores/app";

defineProps<{ open: boolean; busy: boolean }>();
const emit = defineEmits<{ add: []; connect: []; close: [] }>();
const hasWorkspace = computed(() => workspaces.value.length > 0);
</script>

<template>
  <ModalDialog :open="open" title="欢迎使用 Coding Tools MCP" description="把 AI 连接到你的代码项目。只需要几个简单步骤，不必先配置复杂的网络和工具。" :dismissible="!busy" @close="emit('close')">
    <div class="space-y-3">
      <div class="ui-inset flex items-start gap-3 p-3">
        <FolderPlus :size="20" class="shrink-0 text-[var(--ui-accent)]" />
        <div><strong class="text-sm">1. 添加项目{{ hasWorkspace ? " · 已添加" : "" }}</strong><p class="mt-1 text-xs leading-5 text-[var(--ui-text-secondary)]">选择想让 AI 协助开发的文件夹。</p></div>
      </div>
      <div class="ui-inset flex items-start gap-3 p-3">
        <PlugZap :size="20" class="shrink-0 text-[var(--ui-accent)]" />
        <div><strong class="text-sm">2. 连接 AI 客户端{{ globalMcpRuntimeState === "running" ? " · 服务运行中" : "" }}</strong><p class="mt-1 text-xs leading-5 text-[var(--ui-text-secondary)]">启动 MCP，检测本机客户端并添加连接，最后在 AI 对话中验证。</p></div>
      </div>
      <div class="ui-inset flex items-start gap-3 p-3">
        <TerminalSquare :size="20" class="shrink-0 text-[var(--ui-accent)]" />
        <div><strong class="text-sm">3. 开始开发</strong><p class="mt-1 text-xs leading-5 text-[var(--ui-text-secondary)]">默认推荐可信命令、原生进程执行，按已授权项目工作。公网访问和额外权限可按需设置。</p></div>
      </div>
      <div class="flex flex-wrap justify-end gap-2">
        <BaseButton variant="ghost" :disabled="busy" @click="emit('close')">稍后设置</BaseButton>
        <BaseButton v-if="!hasWorkspace" :busy="busy" @click="emit('add')">选择第一个项目</BaseButton>
        <BaseButton v-else :disabled="busy" @click="emit('connect')">继续连接 AI</BaseButton>
      </div>
    </div>
  </ModalDialog>
</template>
