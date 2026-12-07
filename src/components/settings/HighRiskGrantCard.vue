<script setup lang="ts">
import { onMounted, onBeforeUnmount, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { ask } from "@tauri-apps/plugin-dialog";
import BaseButton from "$src/components/ui/BaseButton.vue";
import SelectField from "$src/components/ui/SelectField.vue";

interface GrantStatus {
  active: boolean;
  remaining_ms: number;
}

const options = [1, 3, 5, 10].map((minutes) => ({ value: String(minutes), label: `${minutes} 分钟` }));
const duration = ref("1");
const status = ref<GrantStatus | null>(null);
const busy = ref(false);
const error = ref("");
let timer: ReturnType<typeof setInterval> | undefined;
let disposed = false;
let reading = false;

async function refresh() {
  if (busy.value || reading || disposed) return;
  reading = true;
  try {
    const result = await invoke<GrantStatus>("get_high_risk_grant");
    if (!disposed && !busy.value) { status.value = result; error.value = ""; }
  } catch (e) {
    if (!disposed && !busy.value) { status.value = null; error.value = String(e); }
  } finally {
    reading = false;
  }
}

async function enable() {
  if (busy.value || status.value?.active !== false) return;
  busy.value = true;
  try {
    const minutes = Number(duration.value);
    if (!await ask(`允许当前设备的已接入 AI 在 ${minutes} 分钟内执行受策略允许的高风险命令？授权不会扩大工作区范围，已完成的操作无法撤销。`, { title: "高风险命令临时授权", kind: "warning" })) return;
    status.value = await invoke<GrantStatus>("enable_high_risk_grant", { minutes });
    error.value = "";
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
    void refresh();
  }
}

async function revoke() {
  if (busy.value) return;
  busy.value = true;
  try {
    status.value = await invoke<GrantStatus>("revoke_high_risk_grant");
    error.value = "";
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = false;
    void refresh();
  }
}

function countdown(ms: number) {
  const seconds = Math.ceil(ms / 1000);
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

onMounted(() => {
  void refresh();
  timer = setInterval(() => void refresh(), 1000);
});
onBeforeUnmount(() => {
  disposed = true;
  clearInterval(timer);
});
</script>

<template>
  <div class="ui-inset ui-stack p-3.5">
    <div class="ui-section-heading">
      <div>
        <h3 class="font-semibold">高风险命令临时授权</h3>
        <p>仅对此设备生效；与命令权限模式独立。到期或重启自动关闭。</p>
      </div>
      <strong v-if="status?.active" class="font-mono text-sm tabular-nums">{{ countdown(status.remaining_ms) }}</strong>
      <span v-else class="ui-muted text-xs">{{ status ? "未授权" : "状态未知" }}</span>
    </div>
    <p class="ui-muted text-xs">递归删除、Git 强制操作等已识别的高风险命令需要本机临时授权。此机制不是操作系统沙箱，不会授予主机终端权限。</p>
    <div v-if="error" class="ui-danger text-xs" role="alert">{{ error }}</div>
    <template v-if="status?.active">
      <BaseButton variant="secondary" :disabled="busy" @click="revoke">立即撤销授权</BaseButton>
    </template>
    <template v-else>
      <SelectField v-model="duration" label="授权时长" :options="options" :disabled="busy || !status" />
      <BaseButton :disabled="busy || !status" @click="enable">开启临时授权</BaseButton>
      <BaseButton v-if="!status" variant="secondary" :disabled="busy" @click="revoke">撤销任何现有授权</BaseButton>
    </template>
  </div>
</template>
