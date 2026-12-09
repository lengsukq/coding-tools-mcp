<script setup lang="ts">
import { Activity, Check, Copy, Globe2, Play, RefreshCw, Square } from "@lucide/vue";
import { computed, ref, watch } from "vue";
import { useRouter } from "vue-router";
import GatewayHealthCard from "$src/components/settings/GatewayHealthCard.vue";
import GatewayTunnelConfigCard from "$src/components/settings/GatewayTunnelConfigCard.vue";
import GeminiAppConnector from "$src/components/settings/GeminiAppConnector.vue";
import LocalClientSetup from "$src/components/settings/LocalClientSetup.vue";
import BaseButton from "$src/components/ui/BaseButton.vue";
import GlassCard from "$src/components/ui/GlassCard.vue";
import StatusPill from "$src/components/ui/StatusPill.vue";
import { getGlobalRuntimeSettings } from "$lib/api/settings";
import { useGatewaySettings } from "$lib/settings/use-gateway-settings";
import { recordConnectionHealth } from "$lib/stores/health";

const props = withDefaults(
  defineProps<{
    panel?: "gateway" | "gemini";
    showHealth?: boolean;
  }>(),
  { panel: "gateway" },
);

const router = useRouter();
const connectionMode = ref<"local" | "remote">("local");
const advancedOpen = ref(false);
const healthOpen = ref(false);
watch(() => props.showHealth, value => { if (value) healthOpen.value = true; }, { immediate: true });

const {
  config,
  error,
  loadError,
  healthError,
  tunnelActionError,
  health,
  authType,
  mcpServerName,
  loading,
  saving,
  busy,
  checking,
  healthCheckFailed,
  copiedEndpoint,
  running,
  canForceRestartCloudflare,
  dirty,
  mcpState,
  mcpDetail,
  tunnelState,
  tunnelLabel,
  tunnelDetail,
  localEndpoint,
  publicEndpoint,
  publicEndpointAvailable,
  publicEndpointStale,
  geminiPublicHealth,
  healthSummary,
  healthSummaryStatus,
  lastCheckedLabel,
  tunnelOptions,
  frpOptions,
  patchConfig,
  refresh,
  saveConfig,
  start,
  stop,
  restartCloudflareTunnel,
  runHealth: checkServiceHealth,
  copyEndpoint,
} = useGatewaySettings({
  panel: () => props.panel,
  loadRuntimeSettings: getGlobalRuntimeSettings,
  onRecordHealth: recordConnectionHealth,
});
const showPublic = computed(() => connectionMode.value === "remote" || config.enabled);
function runHealth() {
  healthOpen.value = true;
  return checkServiceHealth();
}
</script>

<template>
  <div id="settings-gateway" class="ui-stack">
    <div v-if="loadError" class="ui-banner ui-banner--warning" role="alert" aria-live="assertive">
      <span>{{ loadError }}</span>
      <BaseButton variant="secondary" @click="refresh()">重试</BaseButton>
    </div>

    <template v-if="panel === 'gemini'">
      <GeminiAppConnector
        :endpoint="publicEndpoint"
        :local-endpoint="localEndpoint"
        :server-name="mcpServerName"
        :public-enabled="config.enabled"
        :mcp-running="running"
        :auth-type="authType"
        :public-health="geminiPublicHealth"
        :config-dirty="dirty"
      />
    </template>

    <template v-else>
      <GlassCard>
        <div class="section-heading flex flex-wrap items-start justify-between gap-4">
          <div class="flex min-w-0 items-center gap-3">
            <div class="grid h-11 w-11 shrink-0 place-items-center rounded-[var(--ui-radius-row)] bg-[var(--ui-accent-soft)] text-[var(--ui-accent)]">
              <Globe2 :size="20" />
            </div>
            <div class="min-w-0">
              <h2 class="text-base font-semibold">第一步 · 启动 MCP 服务</h2>
              <p class="mt-1 text-xs text-[var(--ui-text-muted)]">让 AI 访问你授权的项目。默认推荐本机连接，不需要公网隧道。</p>
            </div>
          </div>
          <div class="status-summary-grid" aria-label="连接状态">
            <div class="status-summary">
              <span class="text-xs text-[var(--ui-text-muted)]">本地 MCP</span>
              <StatusPill :status="mcpState" />
              <span class="text-xs text-[var(--ui-text-muted)]">{{ mcpDetail }}</span>
            </div>
            <div v-if="showPublic" class="status-summary">
              <span class="text-xs text-[var(--ui-text-muted)]">公网隧道</span>
              <StatusPill :status="tunnelState" :label="tunnelLabel" />
              <span class="text-xs text-[var(--ui-text-muted)]">{{ tunnelDetail }}</span>
            </div>
          </div>
        </div>

        <div class="mt-4 flex flex-wrap gap-2">
          <BaseButton :busy="busy && !running" :disabled="running || loading" @click="start">
            <Play v-if="!(busy && !running)" :size="13" />{{ running ? "MCP 服务运行中" : "启动 MCP 服务" }}
          </BaseButton>
          <BaseButton v-if="running" variant="secondary" :busy="busy" :disabled="busy" @click="stop">
            <Square v-if="!busy" :size="12" />停止服务
          </BaseButton>
          <BaseButton variant="ghost" :busy="loading" :disabled="busy" @click="refresh()">
            <RefreshCw v-if="!loading" :size="13" />刷新状态
          </BaseButton>
        </div>
      </GlassCard>


      <GlassCard>
        <div class="ui-section-heading">
          <div><h2>第二步 · 选择 AI 客户端连接方式</h2><p>同一台电脑优先选本机连接，网页端或远程客户端再选择公网。</p></div>
        </div>
        <div class="mt-3 grid gap-2 sm:grid-cols-2" role="group" aria-label="连接方式">
          <button type="button" class="ui-inset p-3 text-left" :class="connectionMode === 'local' ? 'border-[var(--ui-accent)]' : ''" :aria-pressed="connectionMode === 'local'" @click="connectionMode = 'local'">
            <strong class="text-sm">本机连接（推荐）</strong>
            <p class="mt-1 text-xs text-[var(--ui-text-muted)]">Codex、Claude Code、Cursor 等本地客户端</p>
          </button>
          <button type="button" class="ui-inset p-3 text-left" :class="connectionMode === 'remote' ? 'border-[var(--ui-accent)]' : ''" :aria-pressed="connectionMode === 'remote'" @click="connectionMode = 'remote'">
            <strong class="text-sm">网页与远程连接</strong>
            <p class="mt-1 text-xs text-[var(--ui-text-muted)]">ChatGPT、Gemini 网页端等支持远程 MCP 的客户端</p>
          </button>
        </div>
        <div v-if="!running" class="mt-3 text-xs text-[var(--ui-text-muted)]">请先启动 MCP 服务，再配置客户端。</div>
        <div class="mt-3 grid gap-2">
          <div v-if="connectionMode === 'local'" class="endpoint-row ui-inset p-3">
            <div class="min-w-0 flex-1">
              <span class="text-xs text-[var(--ui-text-muted)]">本地 MCP 端点</span>
              <code class="mt-1 block break-all text-xs">{{ localEndpoint }}</code>
            </div>
            <BaseButton
              variant="ghost"
              size="sm"
              :disabled="!running || loading"
              :aria-label="copiedEndpoint === 'local' ? '本地端点已复制' : '复制本地端点'"
              @click="copyEndpoint('local')"
            >
              <Check v-if="copiedEndpoint === 'local'" :size="13" class="text-[var(--ui-success)]" />
              <Copy v-else :size="13" />
              {{ copiedEndpoint === "local" ? "已复制" : "复制" }}
            </BaseButton>
          </div>
          <div v-else class="endpoint-row ui-inset p-3" :class="publicEndpointStale ? 'endpoint-row--stale' : undefined">
            <div class="min-w-0 flex-1">
              <div class="flex flex-wrap items-center gap-2">
                <span class="text-xs text-[var(--ui-text-muted)]">公网 MCP 端点</span>
                <span v-if="publicEndpointStale" class="text-[11px] text-[var(--ui-warning)]">最近地址</span>
              </div>
              <code class="mt-1 block break-all text-xs">{{ publicEndpoint }}</code>
            </div>
            <BaseButton
              v-if="publicEndpointAvailable"
              :disabled="!running || publicEndpointStale || loading"
              variant="ghost"
              size="sm"
              :aria-label="copiedEndpoint === 'public' ? '公网端点已复制' : '复制公网端点'"
              @click="copyEndpoint('public')"
            >
              <Check v-if="copiedEndpoint === 'public'" :size="13" class="text-[var(--ui-success)]" />
              <Copy v-else :size="13" />
              {{ copiedEndpoint === "public" ? "已复制" : "复制" }}
            </BaseButton>
          </div>
        </div>

        <p v-if="connectionMode === 'local'" class="mt-3 text-xs leading-6 text-[var(--ui-text-secondary)]">在支持 Streamable HTTP 的 AI 客户端中添加 MCP 服务器，使用上方地址，并根据当前服务认证方式完成授权。仅支持 stdio 的客户端可使用原生桥接；不要为方便连接而关闭安全设置。</p>
        <p v-else class="mt-3 text-xs leading-6 text-[var(--ui-text-secondary)]">先配置公网 HTTPS 隧道和访问认证，再在 AI 客户端中添加 MCP 地址并完成授权。请勿将密钥附加到 URL。</p>
        <div class="mt-3 flex flex-wrap gap-2">
          <BaseButton v-if="connectionMode === 'remote'" variant="secondary" size="sm" @click="advancedOpen = true">配置公网连接</BaseButton>
          <BaseButton variant="secondary" size="sm" @click="router.push('/settings/connection?panel=gemini')">Gemini 专用向导</BaseButton>
          <BaseButton variant="ghost" size="sm" @click="router.push('/settings/connection?panel=auth')">访问认证</BaseButton>
        </div>
      </GlassCard>

      <LocalClientSetup v-if="connectionMode === 'local'" :running="running" :endpoint="localEndpoint" @open-backups="router.push('/settings/connection?panel=upstream-mcp&backups=1')" />
      <GlassCard v-else>
        <div class="ui-section-heading"><div><h2>ChatGPT 网页接入</h2><p>适用于支持远程 MCP 自定义应用的账号。</p></div></div>
        <ol class="mt-2 list-decimal space-y-1 pl-5 text-xs leading-6 text-[var(--ui-text-secondary)]">
          <li>启用公网 HTTPS 连接并检查可达性。</li>
          <li>在 ChatGPT 的自定义应用或 MCP 设置中创建连接，填写公网 MCP 地址。</li>
          <li>按当前认证方式完成授权，在新对话启用连接，验证 workspace_list。</li>
        </ol>
        <p class="mt-2 text-xs text-[var(--ui-text-muted)]">不同账号、版本和客户端的入口可能不同；本页面不会替你开启公网访问或关闭认证。</p>
      </GlassCard>

      <GlassCard>
        <div class="ui-section-heading">
          <div><h2>第三步 · 验证连接</h2><p>在 AI 对话中让它调用 workspace_list。能看到你的项目，才代表客户端连接成功。</p></div>
        </div>
        <div class="mt-3 flex flex-wrap gap-2">
          <BaseButton variant="secondary" size="sm" :busy="checking" :disabled="busy" @click="runHealth">
            <Activity v-if="!checking" :size="13" />检查服务状态
          </BaseButton>
          <BaseButton variant="ghost" size="sm" :aria-expanded="healthOpen" @click="healthOpen = !healthOpen">{{ healthOpen ? "收起诊断" : "查看诊断详情" }}</BaseButton>
        </div>
      </GlassCard>

      <div class="ui-stack">
        <BaseButton variant="secondary" :aria-expanded="advancedOpen || dirty" :disabled="dirty" @click="advancedOpen = !advancedOpen">{{ advancedOpen || dirty ? "收起高级连接配置" : "展开高级连接配置（端口、Cloudflare、FRP）" }}</BaseButton>
        <GatewayTunnelConfigCard
          v-if="advancedOpen || dirty"
          :config="config"
          :tunnel-state="tunnelState"
          :tunnel-label="tunnelLabel"
          :tunnel-options="tunnelOptions"
          :frp-options="frpOptions"
          :can-force-restart-cloudflare="canForceRestartCloudflare"
          :tunnel-action-error="tunnelActionError"
          :dirty="dirty"
          :saving="saving"
          :busy="busy"
          :loading="loading"
          :checking="checking"
          :load-error="loadError"
          :error="error"
          @update-config="patchConfig"
          @save="saveConfig"
          @restart-cloudflare="restartCloudflareTunnel"
        />

        <GatewayHealthCard
          v-if="healthOpen"
          :health="health"
          :health-summary-status="healthSummaryStatus"
          :health-summary="healthSummary"
          :last-checked-label="lastCheckedLabel"
          :health-error="healthError"
          :checking="checking"
          :health-check-failed="healthCheckFailed"
          :busy="busy"
          :can-force-restart-cloudflare="canForceRestartCloudflare"
          @restart-cloudflare="restartCloudflareTunnel"
        />
      </div>
    </template>
  </div>
</template>

<style scoped>
.section-heading { min-width: 0; }
.status-summary-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(150px, 1fr));
  gap: 8px;
  min-width: min(100%, 340px);
}
.status-summary {
  display: grid;
  grid-template-columns: auto auto;
  align-items: center;
  gap: 4px 8px;
  min-width: 0;
  padding: 10px 12px;
  border: 1px solid var(--ui-line);
  border-radius: var(--ui-radius-row);
  background: var(--ui-surface-subtle);
}
.status-summary > span:last-child { grid-column: 1 / -1; overflow-wrap: anywhere; }
.endpoint-row {
  display: flex;
  align-items: center;
  gap: 12px;
  min-width: 0;
}
.endpoint-row--stale { border-color: color-mix(in srgb, var(--ui-warning) 35%, var(--ui-line)); }
@container app-main (max-width: 700px) {
  .status-summary-grid { grid-template-columns: 1fr; min-width: 0; width: 100%; }
}
@container app-main (max-width: 480px) {
  .endpoint-row { align-items: flex-start; flex-wrap: wrap; }
  .endpoint-row > button { margin-left: auto; }
}
</style>
