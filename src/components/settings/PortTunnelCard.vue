<script setup lang="ts">
import { computed, onMounted, onBeforeUnmount, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { ask } from "@tauri-apps/plugin-dialog";
import BaseButton from "$src/components/ui/BaseButton.vue";
import SelectField from "$src/components/ui/SelectField.vue";
import TextField from "$src/components/ui/TextField.vue";

interface Mapping {
  tunnel_id: string;
  port: number;
  label: string;
  public_url?: string;
  device_id?: string | null;
  status: string;
  active_connections: number;
  remaining_seconds: number;
  requests: number;
  response_bytes: number;
}

async function configureIncoming(enabled: boolean) {
  if (busy.value) return;
  const allowed = [...new Set(incomingPorts.value.split(/[,，\s]+/).filter(Boolean).map(Number))];
  if (enabled && (!incomingPeer.value || !allowed.length || allowed.some((p) => !Number.isInteger(p) || p < 1024 || p > 65535))) {
    error.value = "请选择已配对来源设备并输入有效的本机 HTTP 端口";
    return;
  }
  busy.value = true;
  try {
    if (enabled && !await ask(`允许配对设备 ${deviceName(incomingPeer.value)} 使用加密通道访问本机端口 ${allowed.join(", ")} 并临时共享至其公网入口？单次最长 ${incomingDuration.value} 分钟，链接持有者可访问服务。仅批准可信开发服务。`, {title: "批准配对设备端口访问", kind: "warning"})) return;
    await invoke("set_port_tunnel_incoming_policy", {peerId:enabled ? incomingPeer.value : null, minutes:Number(incomingDuration.value), ports:enabled ? allowed : []});
    notice.value = enabled ? "已批准来源设备，等待远程映射" : "已关闭入站授权和连接";
    error.value = "";
  } catch (e) { error.value = String(e); }
  finally { busy.value = false; void refresh(); }
}

interface Status {
  enabled: boolean;
  max_minutes: number;
  allowed_ports: number[];
  public_base: string;
  device_id: string | null;
  peers: { id: string; name: string }[];
  incoming: {
    peer_id: string | null;
    max_minutes: number;
    allowed_ports: number[];
    leases: { tunnel_id: string; port: number; remaining_seconds: number; active_connections: number }[];
  };
  tunnels: Mapping[];
}

const duration = ref("10");
const ports = ref("");
const target = ref("local");
const incomingPeer = ref("");
const incomingDuration = ref("10");
const incomingPorts = ref("");
const status = ref<Status | null>(null);
const error = ref("");
const busy = ref(false);
const notice = ref("");
let timer: ReturnType<typeof setInterval> | undefined;
let disposed = false;
let reading = false;
let loaded = false;
const options = [10, 30, 60, 120, 360, 720, 1440].map((minutes) => ({
  value: String(minutes),
  label: minutes < 60 ? `${minutes} 分钟` : `${minutes / 60} 小时`,
}));
const deviceOptions = computed(() => [
  { value: "local", label: "本机" },
  ...(status.value?.peers ?? []).map((p) => ({ value: p.id, label: p.name })),
]);
const incomingOptions = computed(() => [
  { value: "", label: "请选择已配对设备" },
  ...(status.value?.peers ?? []).map((p) => ({ value: p.id, label: p.name })),
]);
function deviceName(id?: string | null) {
  return id ? status.value?.peers.find((p) => p.id === id)?.name ?? id : "本机";
}

async function refresh() {
  if (busy.value || reading || disposed) return;
  reading = true;
  try {
    const next = await invoke<Status>("get_port_tunnel_status");
    if (disposed || busy.value) return;
    status.value = next;
    if (!loaded) {
      duration.value = String(next.max_minutes);
      ports.value = next.allowed_ports.join(", ");
      target.value = next.device_id ?? "local";
      incomingPeer.value = next.incoming.peer_id ?? "";
      incomingDuration.value = String(next.incoming.max_minutes);
      incomingPorts.value = next.incoming.allowed_ports.join(", ");
      loaded = true;
    }
    error.value = "";
  } catch (e) {
    if (!disposed && !busy.value) { status.value = null; error.value = String(e); }
  } finally {
    reading = false;
  }
}

async function configure(enabled: boolean) {
  if (busy.value) return;
  const allowed = [...new Set(ports.value.split(/[,，\s]+/).filter(Boolean).map(Number))];
  if (enabled && (!allowed.length || allowed.some((p) => !Number.isInteger(p) || p < 1024 || p > 65535))) {
    error.value = "请输入有效的本机 HTTP 端口，例如 3000, 5173, 8080";
    return;
  }
  busy.value = true;
  try {
    if (enabled && !await ask(`允许已认证 AI 将 ${deviceName(target.value === "local" ? null : target.value)} 的端口 ${allowed.join(", ")} 通过现有 HTTPS 公网地址临时共享？默认 10 分钟，单次最长 ${duration.value} 分钟。远程设备必须另行批准。链接持有者可访问服务，请勿填写敏感端口。`, { title: "允许临时端口穿透", kind: "warning" })) return;
    status.value = await invoke<Status>("set_port_tunnel_policy", {
      enabled,
      minutes: Number(duration.value),
      ports: enabled ? allowed : [],
      deviceId: enabled && target.value !== "local" ? target.value : null,
    });
    error.value = "";
    notice.value = enabled ? "已授权，等待 AI 创建映射" : "已关闭所有临时映射";
  } catch (e) { error.value = String(e); }
  finally { busy.value = false; void refresh(); }
}

async function close(id: string) {
  if (busy.value) return;
  busy.value = true;
  try {
    status.value = await invoke<Status>("close_port_tunnel", { tunnelId: id });
    notice.value = "映射已关闭";
    error.value = "";
  } catch (e) { error.value = String(e); }
  finally { busy.value = false; void refresh(); }
}
async function copy(url: string) {
  try { await navigator.clipboard.writeText(url); notice.value = "已复制临时访问链接"; }
  catch (e) { error.value = String(e); }
}
function remaining(seconds: number) {
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor(seconds % 3600 / 60);
  return `${hours ? `${hours}:` : ""}${String(minutes).padStart(2, "0")}:${String(seconds % 60).padStart(2, "0")}`;
}
onMounted(() => { void refresh(); timer = setInterval(() => void refresh(), 1000); });
onBeforeUnmount(() => { disposed = true; clearInterval(timer); });
</script>

<template>
  <div class="ui-inset ui-stack p-3.5">
    <div class="ui-section-heading">
      <div>
        <h3 class="font-semibold">临时端口穿透</h3>
        <p>复用统一公网地址，不创建额外 Cloudflare / FRP 隧道。重启时自动关闭。</p>
      </div>
      <span class="ui-muted text-xs">{{ status?.enabled ? "已授权" : status ? "未授权" : "状态未知" }}</span>
    </div>
    <p class="ui-muted text-xs break-all">{{ status?.public_base || "当前没有可用的 HTTPS 公网地址，或网关尚未同步" }}</p>
    <div v-if="error" class="ui-danger text-xs" role="alert">{{ error }}</div>
    <p v-if="notice" class="ui-muted text-xs" role="status">{{ notice }}</p>
    <template v-if="status?.enabled">
      <p class="ui-muted text-xs">目标：{{ deviceName(status.device_id) }} · 允许端口：{{ status.allowed_ports.join(", ") }}；最长 {{ status.max_minutes }} 分钟，同时最多 5 个映射。到期或关闭后需要重新授权对应端口。</p>
      <div v-for="entry in status.tunnels" :key="entry.tunnel_id" class="ui-inset ui-stack p-3">
        <div class="flex items-center justify-between gap-2">
          <strong class="text-sm">{{ entry.label || `端口 ${entry.port}` }}</strong>
          <span class="font-mono text-xs tabular-nums">{{ remaining(entry.remaining_seconds) }}</span>
        </div>
        <p class="ui-muted text-xs">{{ deviceName(entry.device_id) }}:{{ entry.port }} · {{ entry.status === "connecting" ? "连接中" : "活动" }} · {{ entry.active_connections }} 个连接 · {{ entry.requests }} 次请求 · {{ entry.response_bytes }} B HTTP 响应</p>
        <div class="flex flex-wrap gap-2">
          <BaseButton v-if="entry.public_url" size="sm" variant="secondary" @click="copy(entry.public_url)">复制访问链接</BaseButton>
          <BaseButton size="sm" variant="secondary" :disabled="busy" @click="close(entry.tunnel_id)">关闭映射</BaseButton>
        </div>
      </div>
      <p v-if="!status.tunnels.length" class="ui-muted text-xs">暂无运行中的映射。</p>
      <BaseButton variant="danger" :disabled="busy" @click="configure(false)">撤销授权并关闭全部</BaseButton>
    </template>
    <template v-else>
      <SelectField v-model="target" label="目标设备" :options="deviceOptions" :disabled="busy || !status" />
      <TextField v-model="ports" label="允许穿透的目标 HTTP 端口" placeholder="3000, 5173, 8080" :disabled="busy || !status" hint="仅批准开发预览服务；远程设备还需独立授权。" />
      <SelectField v-model="duration" label="单次有效期上限（默认 10 分钟）" :options="options" :disabled="busy || !status" />
      <BaseButton :disabled="busy || !status" @click="configure(true)">开启端口穿透授权</BaseButton>
      <BaseButton v-if="!status" variant="secondary" :disabled="busy" @click="configure(false)">撤销任何现有授权</BaseButton>
    </template>
    <div class="ui-inset ui-stack p-3">
      <div class="ui-section-heading">
        <div><h3 class="font-semibold">配对设备入站授权</h3><p>允许指定来源设备访问本机开发端口。与本机公网入口独立。</p></div>
        <span class="ui-muted text-xs">{{ status?.incoming.peer_id ? "已授权" : "未授权" }}</span>
      </div>
      <template v-if="status?.incoming.peer_id">
        <p class="ui-muted text-xs">{{ deviceName(status.incoming.peer_id) }} · 端口 {{ status.incoming.allowed_ports.join(", ") }} · 最长 {{ status.incoming.max_minutes }} 分钟</p>
        <div v-for="lease in status.incoming.leases" :key="lease.tunnel_id" class="flex items-center justify-between gap-2 text-xs">
          <span>端口 {{ lease.port }} · {{ lease.active_connections }} 个连接</span>
          <span class="font-mono tabular-nums">{{ remaining(lease.remaining_seconds) }}</span>
        </div>
        <BaseButton variant="danger" :disabled="busy" @click="configureIncoming(false)">撤销入站授权</BaseButton>
      </template>
      <template v-else>
        <SelectField v-model="incomingPeer" label="来源设备" :options="incomingOptions" :disabled="busy || !status" />
        <TextField v-model="incomingPorts" label="本机允许的端口" placeholder="5173, 8080" :disabled="busy || !status" />
        <SelectField v-model="incomingDuration" label="入站单次有效期上限" :options="options" :disabled="busy || !status" />
        <BaseButton :disabled="busy || !status || !incomingPeer" @click="configureIncoming(true)">批准此设备的入站访问</BaseButton>
        <BaseButton v-if="!status" variant="secondary" :disabled="busy" @click="configureIncoming(false)">撤销任何入站授权</BaseButton>
      </template>
    </div>
    <p class="ui-muted text-xs">链接即访问凭证。为避免同源越权，预览页面在隔离的浏览器沙箱运行，不透传 Cookie、Authorization 或网关会话。</p>
  </div>
</template>
