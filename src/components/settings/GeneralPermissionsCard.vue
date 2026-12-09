<script setup lang="ts">
import { ref } from "vue";
import GlassCard from "$src/components/ui/GlassCard.vue";
import SaveBar from "$src/components/ui/SaveBar.vue";
import SelectField from "$src/components/ui/SelectField.vue";
import TextAreaField from "$src/components/ui/TextAreaField.vue";
import HighRiskGrantCard from "$src/components/settings/HighRiskGrantCard.vue";
import PortTunnelCard from "$src/components/settings/PortTunnelCard.vue";
import type { GlobalRuntimeSettingsDto } from "$lib/api/settings";

const PERMISSION_OPTIONS = [
  { value: "trusted", label: "可信命令（默认推荐）" },
  { value: "safe", label: "安全受限" },
  { value: "dangerous", label: "全命令权限（工作区）" },
];
const advancedOpen = ref(false);

defineProps<{
  runtime: GlobalRuntimeSettingsDto;
  dirty: boolean;
  saving: boolean;
  error: string;
}>();

const emit = defineEmits<{
  "update-runtime": [patch: Partial<GlobalRuntimeSettingsDto>];
  save: [];
}>();
</script>

<template>
  <GlassCard>
    <div class="ui-section-heading">
      <div>
        <h2>默认权限与命令白名单</h2>
        <p>作为新工作区默认值；已开启「继承全局执行权限」的工作区会实时使用此策略。</p>
      </div>
    </div>
    <div class="ui-stack">
      <SelectField
        :model-value="runtime.permissionMode"
        label="默认权限模式"
        :options="PERMISSION_OPTIONS"
        @update:model-value="emit('update-runtime', { permissionMode: $event })"
      />
      <p class="text-xs leading-5 text-[var(--ui-text-secondary)]">默认使用目标设备原生进程执行可信命令，工作目录限定在授权工作区。整机终端访问不在当前版本的授权范围内。</p>
      <div
        v-if="runtime.permissionMode === 'dangerous'"
        class="ui-banner ui-banner--warning text-xs leading-5"
      >
        全命令权限无需添加命令白名单；程序仍须存在于 PATH 或有效的工作区入口。此模式不会授权工作区以外的目录或 Shell 组合语法。
      </div>
      <details class="ui-disclosure" :open="advancedOpen" @toggle="advancedOpen = ($event.target as HTMLDetailsElement).open">
        <summary>高级命令配置（白名单与 PATH）</summary>
        <div class="ui-disclosure-body space-y-3">
      <TextAreaField
        v-if="runtime.permissionMode !== 'dangerous'"
        :model-value="runtime.allowedCommands"
        label="默认允许的系统命令（逗号分隔）"
        :rows="4"
        placeholder="git,npm,pnpm,node,cargo,python3,..."
        @update:model-value="emit('update-runtime', { allowedCommands: $event })"
      />
      <TextAreaField
        :model-value="runtime.executablePaths"
        label="默认执行路径（PATH，每行一个目录）"
        :rows="5"
        mono
        placeholder="/opt/homebrew/bin&#10;/usr/local/bin&#10;~/.cargo/bin"
        @update:model-value="emit('update-runtime', { executablePaths: $event })"
      />
        </div>
      </details>
      <SaveBar :dirty="dirty" :busy="saving" :error="error" @save="emit('save')" />
      <HighRiskGrantCard />
      <PortTunnelCard />
    </div>
  </GlassCard>
</template>
