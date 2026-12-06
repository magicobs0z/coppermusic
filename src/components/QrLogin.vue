<script setup lang="ts">
import { LogIn, LogOut, RefreshCw } from "@lucide/vue";
import { computed, onBeforeUnmount, ref } from "vue";
import type { AuthPollStatus, ProviderId, QrSession } from "../api/types";
import type { CopperHostSdkV1 } from "../sdk/hostSdkV1";
import type { PlayerSession } from "../stores";
import { describeError } from "../utils/error";

const props = defineProps<{
  host: CopperHostSdkV1;
  session: PlayerSession;
  provider: ProviderId;
}>();

const t = props.host.i18n.t;
const qr = ref<QrSession>();
const pollStatus = ref<AuthPollStatus>("pending");
const failure = ref<unknown>();
const busy = ref(false);
let timer: ReturnType<typeof setTimeout> | undefined;

const status = computed(() => props.session.sources.authOf(props.provider));
const loggedIn = computed(() => Boolean(status.value?.loggedIn));

function stopPolling(): void {
  if (timer) clearTimeout(timer);
  timer = undefined;
}

async function cancel(): Promise<void> {
  stopPolling();
  const current = qr.value;
  qr.value = undefined;
  if (!current) return;
  try {
    await props.session.api.qrCancel(props.provider, current.sessionId);
  } catch {
    // 取消失败不影响界面：二维码已本地丢弃。
  }
}

async function poll(): Promise<void> {
  const current = qr.value;
  if (!current) return;
  try {
    const result = await props.session.api.qrPoll(props.provider, current.sessionId);
    pollStatus.value = result.status;
    if (result.status === "confirmed") {
      qr.value = undefined;
      await props.session.sources.refreshAuth();
      props.host.toast?.(t("loginSuccess"), "success");
      return;
    }
    if (result.status === "expired" || result.status === "canceled") return;
  } catch (error) {
    failure.value = error;
    return;
  }
  timer = setTimeout(() => { void poll(); }, 2000);
}

async function begin(): Promise<void> {
  busy.value = true;
  failure.value = undefined;
  pollStatus.value = "pending";
  try {
    qr.value = await props.session.api.qrBegin(props.provider);
    stopPolling();
    timer = setTimeout(() => { void poll(); }, 2000);
  } catch (error) {
    failure.value = error;
  } finally {
    busy.value = false;
  }
}

async function logout(): Promise<void> {
  busy.value = true;
  try {
    await props.session.api.logout(props.provider);
    await props.session.sources.refreshAuth();
    props.host.toast?.(t("logoutSuccess"), "info");
  } catch (error) {
    failure.value = error;
  } finally {
    busy.value = false;
  }
}

onBeforeUnmount(() => { void cancel(); });
</script>

<template>
  <div class="cp-qr">
    <div class="cp-qr__info">
      <b>{{ session.sources.provider(provider)?.label ?? provider }}</b>
      <span v-if="loggedIn" class="cp-muted">{{ status?.account?.nickname ?? t("loggedIn") }}</span>
      <span v-else class="cp-muted">{{ t("loggedOut") }}</span>
      <span v-if="failure" class="cp-error-text">{{ describeError(host, failure) }}</span>
    </div>
    <div class="cp-qr__actions">
      <template v-if="qr">
        <img class="cp-qr__img" :src="qr.qrDataUrl" :alt="t('scanQr')" />
        <span class="cp-muted">
          {{ pollStatus === "scanned" ? t("qrScanned") : pollStatus === "expired" ? t("qrExpired") : t("scanQr") }}
        </span>
        <div class="cp-qr__buttons">
          <button v-if="pollStatus === 'expired'" class="cp-pill" type="button" @click="begin">
            <RefreshCw :size="14" />{{ t("refreshQr") }}
          </button>
          <button class="cp-pill" type="button" @click="cancel">{{ t("cancel") }}</button>
        </div>
      </template>
      <template v-else-if="loggedIn">
        <button class="cp-pill" type="button" :disabled="busy" @click="logout">
          <LogOut :size="14" />{{ t("logout") }}
        </button>
      </template>
      <template v-else>
        <button class="cp-pill cp-pill--primary" type="button" :disabled="busy" @click="begin">
          <LogIn :size="14" />{{ t("login") }}
        </button>
      </template>
    </div>
  </div>
</template>

<style scoped>
.cp-qr {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--copper-space-4);
  padding: var(--copper-space-3);
  border-radius: var(--copper-radius-md);
  background: var(--copper-surface-2);
}

.cp-qr__info {
  display: grid;
  gap: 2px;
  min-width: 0;
}

.cp-qr__actions {
  display: flex;
  align-items: center;
  gap: var(--copper-space-3);
}

.cp-qr__buttons {
  display: grid;
  gap: var(--copper-space-2);
}

.cp-qr__img {
  width: 112px;
  height: 112px;
  border-radius: var(--copper-radius-md);
  background: var(--copper-surface-3);
}
</style>
