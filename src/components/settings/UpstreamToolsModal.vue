<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { ChevronDown, ChevronRight, Pin, Search } from "@lucide/vue";
import BaseButton from "$src/components/ui/BaseButton.vue";
import ModalDialog from "$src/components/ui/ModalDialog.vue";
import type { UpstreamServerOverviewDto } from "$lib/api/upstream-mcp";

const props = defineProps<{
  server: UpstreamServerOverviewDto | null;
  saving: boolean;
}>();

const emit = defineEmits<{
  close: [];
  save: [serverId: string, disabledTools: string[], pinnedDirectTools: string[]];
}>();

const searchQuery = ref("");
const onlyPinned = ref(false);
const disabledSet = ref<Set<string>>(new Set());
const pinnedSet = ref<Set<string>>(new Set());
const expandedTool = ref<string | null>(null);

const isProxyMode = computed(() => props.server?.config.exposeMode === "proxy");

watch(
  () => props.server,
  (srv) => {
    searchQuery.value = "";
    onlyPinned.value = false;
    expandedTool.value = null;
    const disabled = new Set(srv?.config.disabledTools ?? []);
    disabledSet.value = disabled;
    pinnedSet.value = new Set(
      (srv?.config.pinnedDirectTools ?? []).filter((name) => !disabled.has(name)),
    );
  },
  { immediate: true },
);

const filteredTools = computed(() => {
  const list = props.server?.tools ?? [];
  const q = searchQuery.value.trim().toLowerCase();
  return list.filter((t) => {
    if (onlyPinned.value && isProxyMode.value && !pinnedSet.value.has(t.originalName)) {
      return false;
    }
    if (!q) return true;
    return (
      t.originalName.toLowerCase().includes(q) ||
      t.exposedName.toLowerCase().includes(q) ||
      t.description.toLowerCase().includes(q)
    );
  });
});

const enabledCount = computed(() => {
  const list = props.server?.tools ?? [];
  return list.filter((t) => !disabledSet.value.has(t.originalName)).length;
});

const pinnedCount = computed(() => {
  if (!isProxyMode.value) return 0;
  const list = props.server?.tools ?? [];
  return list.filter(
    (t) => !disabledSet.value.has(t.originalName) && pinnedSet.value.has(t.originalName),
  ).length;
});

function toggleTool(originalName: string) {
  const nextDisabled = new Set(disabledSet.value);
  if (nextDisabled.has(originalName)) {
    nextDisabled.delete(originalName);
  } else {
    nextDisabled.add(originalName);
    if (pinnedSet.value.has(originalName)) {
      const nextPinned = new Set(pinnedSet.value);
      nextPinned.delete(originalName);
      pinnedSet.value = nextPinned;
    }
  }
  disabledSet.value = nextDisabled;
}

function togglePin(originalName: string) {
  const nextPinned = new Set(pinnedSet.value);
  if (nextPinned.has(originalName)) {
    nextPinned.delete(originalName);
  } else {
    nextPinned.add(originalName);
    if (disabledSet.value.has(originalName)) {
      const nextDisabled = new Set(disabledSet.value);
      nextDisabled.delete(originalName);
      disabledSet.value = nextDisabled;
    }
  }
  pinnedSet.value = nextPinned;
}

function enableAllFiltered() {
  const next = new Set(disabledSet.value);
  for (const t of filteredTools.value) {
    next.delete(t.originalName);
  }
  disabledSet.value = next;
}

function disableAllFiltered() {
  const nextDisabled = new Set(disabledSet.value);
  const nextPinned = new Set(pinnedSet.value);
  for (const t of filteredTools.value) {
    nextDisabled.add(t.originalName);
    nextPinned.delete(t.originalName);
  }
  disabledSet.value = nextDisabled;
  pinnedSet.value = nextPinned;
}

function clearAllPins() {
  pinnedSet.value = new Set();
  onlyPinned.value = false;
}

function handleSave() {
  if (!props.server) return;
  const disabled = [...disabledSet.value];
  const pinned = [...pinnedSet.value].filter((name) => !disabledSet.value.has(name));
  emit("save", props.server.config.id, disabled, pinned);
}
</script>

<template>
  <ModalDialog
    :open="Boolean(server)"
    :title="server ? `${server.config.name} · 工具过滤${isProxyMode ? '与置顶直出' : ''}` : '工具过滤'"
    :description="
      isProxyMode
        ? '取消勾选的工具将被彻底禁用；点击图钉可将高频工具置顶直出到 tools/list，其余启用工具继续经专属门面与代理按需调用。'
        : '取消勾选的工具将不会暴露给 AI 客户端；如需“仅直出少量高频工具、其余走代理”，请先切为代理模式后再置顶。'
    "
    :dismissible="!saving"
    @close="emit('close')"
  >
    <div v-if="server" class="space-y-3">
      <div class="flex flex-wrap items-center gap-2">
        <div class="relative min-w-0 flex-1">
          <Search
            :size="13"
            class="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-[var(--ui-text-muted)]"
          />
          <input
            v-model="searchQuery"
            type="text"
            placeholder="筛选工具名称或说明…"
            class="h-8 w-full rounded-full border border-[var(--ui-line)] bg-[var(--ui-surface-subtle)] pl-8 pr-3 text-xs text-[var(--ui-text)] outline-none focus:border-[var(--ui-accent)]"
          />
        </div>
        <BaseButton
          v-if="isProxyMode"
          :variant="onlyPinned ? 'primary' : 'secondary'"
          size="sm"
          @click="onlyPinned = !onlyPinned"
        >
          <Pin :size="12" />
          仅看置顶 ({{ pinnedCount }})
        </BaseButton>
        <BaseButton
          v-if="isProxyMode && pinnedCount > 0"
          variant="ghost"
          size="sm"
          @click="clearAllPins"
        >
          清空置顶
        </BaseButton>
        <BaseButton variant="secondary" size="sm" @click="enableAllFiltered">全选</BaseButton>
        <BaseButton variant="secondary" size="sm" @click="disableAllFiltered">全禁用</BaseButton>
      </div>

      <div class="max-h-[48vh] divide-y divide-[var(--ui-line)] overflow-y-auto rounded-[var(--ui-radius-control)] border border-[var(--ui-line)]">
        <div
          v-for="tool in filteredTools"
          :key="tool.originalName"
          class="p-2.5 transition-colors hover:bg-[var(--ui-surface-hover)]"
        >
          <div class="flex items-start gap-2.5">
            <input
              type="checkbox"
              class="mt-1 h-4 w-4 accent-[var(--ui-accent)]"
              :checked="!disabledSet.has(tool.originalName)"
              @change="toggleTool(tool.originalName)"
            />
            <div class="min-w-0 flex-1">
              <div class="flex flex-wrap items-center gap-1.5">
                <span class="font-mono text-xs font-semibold text-[var(--ui-text)]">
                  {{
                    server.config.exposeMode === "direct" ||
                    (isProxyMode && pinnedSet.has(tool.originalName))
                      ? tool.exposedName
                      : tool.originalName
                  }}
                </span>
                <span
                  v-if="
                    (server.config.exposeMode === 'direct' ||
                      (isProxyMode && pinnedSet.has(tool.originalName))) &&
                    tool.exposedName !== tool.originalName
                  "
                  class="font-mono text-[10px] text-[var(--ui-text-muted)]"
                >
                  (原名: {{ tool.originalName }})
                </span>
                <span
                  v-if="isProxyMode && pinnedSet.has(tool.originalName)"
                  class="rounded-full bg-[var(--ui-accent-soft)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--ui-accent)]"
                >
                  置顶直出
                </span>
              </div>
              <p v-if="tool.description" class="mt-0.5 text-xs text-[var(--ui-text-secondary)]">
                {{ tool.description }}
              </p>
            </div>
            <button
              v-if="isProxyMode"
              type="button"
              class="shrink-0 rounded-md border px-1.5 py-1 text-[11px] transition-colors"
              :class="
                pinnedSet.has(tool.originalName)
                  ? 'border-[var(--ui-accent)]/40 bg-[var(--ui-accent-soft)] text-[var(--ui-accent)]'
                  : 'border-transparent text-[var(--ui-text-muted)] hover:border-[var(--ui-line)] hover:text-[var(--ui-text)]'
              "
              :title="pinnedSet.has(tool.originalName) ? '取消置顶直出（改回仅代理调用）' : '置顶直出到 tools/list'"
              :aria-label="pinnedSet.has(tool.originalName) ? '取消置顶直出' : '置顶直出'"
              @click="togglePin(tool.originalName)"
            >
              <Pin :size="13" />
            </button>
            <button
              type="button"
              class="shrink-0 rounded p-1 text-[var(--ui-text-muted)] hover:text-[var(--ui-text)]"
              aria-label="展开或收起 Schema"
              @click="expandedTool = expandedTool === tool.originalName ? null : tool.originalName"
            >
              <ChevronDown v-if="expandedTool === tool.originalName" :size="14" />
              <ChevronRight v-else :size="14" />
            </button>
          </div>

          <pre
            v-if="expandedTool === tool.originalName"
            class="mt-2 max-h-40 overflow-auto rounded-md bg-[var(--ui-surface-subtle)] p-2 font-mono text-[11px] text-[var(--ui-text-secondary)]"
          >{{ JSON.stringify(tool.inputSchema, null, 2) }}</pre>
        </div>

        <p v-if="!filteredTools.length" class="p-6 text-center text-xs text-[var(--ui-text-muted)]">
          没有匹配的工具
        </p>
      </div>

      <div class="flex items-center justify-between border-t border-[var(--ui-line)] pt-3">
        <span class="text-xs text-[var(--ui-text-muted)]">
          已启用 {{ enabledCount }} / {{ server.tools.length }} 个工具
          <template v-if="isProxyMode">
            · 置顶直出 <strong class="font-mono text-[var(--ui-accent)]">{{ pinnedCount }}</strong> 个（其余 {{ Math.max(0, enabledCount - pinnedCount) }} 个走代理）
          </template>
        </span>
        <div class="flex items-center gap-2">
          <BaseButton variant="secondary" :disabled="saving" @click="emit('close')">取消</BaseButton>
          <BaseButton variant="primary" :busy="saving" @click="handleSave">保存设置</BaseButton>
        </div>
      </div>
    </div>
  </ModalDialog>
</template>
