<script setup lang="ts">
import { RotateCw } from "@lucide/vue";
import BaseButton from "$src/components/ui/BaseButton.vue";
import GlassCard from "$src/components/ui/GlassCard.vue";
import StatusPill from "$src/components/ui/StatusPill.vue";
import type { GatewayHealthItemDto } from "$lib/api/global-gateway";
import { connectionHealthPresentation } from "$lib/ui-model";
import { isActionableHealthFailure } from "$lib/ui-model";

const props = defineProps<{
  health: GatewayHealthItemDto[];
  healthSummaryStatus: string;
  healthSummary: string;
  lastCheckedLabel: string;
  healthError: string;
  checking: boolean;
  healthCheckFailed: boolean;
  busy: boolean;
  canForceRestartCloudflare: boolean;
}>();

const emit = defineEmits<{
  "restart-cloudflare": [];
}>();

function shouldOfferTunnelRecovery(item: GatewayHealthItemDto) {
  return props.canForceRestartCloudflare && item.label.includes("公网") && !item.ok;
}

function recoveryHint(item: GatewayHealthItemDto) {
  if (!isActionableHealthFailure(item)) return "";
  if (/HTTP (401|403)\b/.test(item.detail)) return "服务有响应，但当前请求未获授权；检查客户端认证方式和凭据。";
  if (item.label.includes("公网")) return "外部客户端可能无法访问。若需要网页接入，请确认公网地址与隧道状态；仅本机使用时无需公网。";
  return "本机服务可能尚未启动或端口无法访问。返回第一步查看服务状态，再重新检查。";
}
</script>

<template>
  <GlassCard id="settings-health">
    <div class="section-heading flex flex-wrap items-start justify-between gap-3">
      <div>
        <h2 class="text-base font-semibold">连接健康</h2>
        <p class="mt-1 text-xs text-[var(--ui-text-muted)]">
          检查本地与公网 MCP 端点；进程运行中不等于公网请求一定可达。
        </p>
      </div>
      <div class="health-summary" aria-live="polite">
        <StatusPill :status="healthSummaryStatus" :label="healthSummary" />
        <span class="text-xs text-[var(--ui-text-muted)]">{{ lastCheckedLabel }}</span>
      </div>
    </div>

    <p v-if="healthError" class="ui-danger mt-3 break-words text-xs" role="alert" aria-live="assertive">
      检查失败：{{ healthError }}。已有结果会保留，点击健康检查重试。
    </p>

    <div class="mt-3 space-y-2">
      <div v-for="item in health" :key="item.label" class="health-row ui-inset p-3">
        <div class="min-w-0 flex-1">
          <div class="flex flex-wrap items-center gap-2">
            <strong class="text-xs">{{ item.label }}</strong>
            <StatusPill
              :status="connectionHealthPresentation(item).status"
              :label="connectionHealthPresentation(item).label"
            />
          </div>
          <p v-if="recoveryHint(item)" class="mt-1 text-xs leading-5 text-[var(--ui-text-secondary)]">{{ recoveryHint(item) }}</p>
          <details class="mt-1 text-xs text-[var(--ui-text-muted)]">
            <summary class="cursor-pointer">技术详情</summary>
            <p class="mt-1 break-all leading-5">{{ item.detail }}</p>
          </details>
        </div>
        <BaseButton
          v-if="shouldOfferTunnelRecovery(item)"
          variant="ghost"
          size="sm"
          :busy="busy"
          :disabled="checking"
          @click="emit('restart-cloudflare')"
        >
          <RotateCw :size="12" />重启隧道
        </BaseButton>
      </div>

      <p v-if="health.length === 0" class="py-4 text-center text-xs text-[var(--ui-text-muted)]" aria-live="polite">
        {{ checking ? "正在检查连接…" : healthCheckFailed ? "连接健康未知" : "暂无连接检查结果" }}
      </p>
    </div>
  </GlassCard>
</template>

<style scoped>
.section-heading { min-width: 0; }
.health-row {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  min-width: 0;
}
.health-summary {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
}
@container app-main (max-width: 700px) {
  .health-summary { justify-content: flex-start; }
}
@container app-main (max-width: 480px) {
  .health-row { flex-wrap: wrap; }
  .health-row > button { margin-left: auto; }
}
</style>
