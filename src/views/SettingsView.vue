<script setup lang="ts">
import { Check, Gamepad2, RefreshCw, Trash2 } from "@lucide/vue";
import { computed, onMounted } from "vue";
import type { CacheKind, ProviderId, Quality } from "../api/types";
import QrLogin from "../components/QrLogin.vue";
import type { CopperHostSdkV1 } from "../sdk/hostSdkV1";
import type { PlayerSession } from "../stores";
import { formatBytes } from "../utils/format";

const props = defineProps<{ host: CopperHostSdkV1; session: PlayerSession }>();

const t = props.host.i18n.t;
const sources = props.session.sources;
const settings = props.session.settings;

const loginProviders = computed(() => sources.providers.value.filter(provider => provider.capabilities.login));
const qualityOptions = computed<Quality[]>(() => {
  const fromProvider = sources.active.value?.qualities ?? [];
  const fallback: Quality[] = ["128k", "320k", "flac"];
  return fromProvider.length ? fromProvider : fallback;
});

async function chooseSource(id: ProviderId): Promise<void> {
  await sources.setActive(id);
  props.host.toast?.(t("sourceSwitched", { source: sources.provider(id)?.label ?? id }), "info");
}

function setQuality(quality: Quality): void {
  void settings.patch({ defaultQuality: quality });
}

function setDevice(deviceId: string): void {
  void props.session.player.setOutputDevice(deviceId || undefined);
  void settings.patch({ outputDeviceId: deviceId || undefined });
}

function clearCache(kind: CacheKind): void {
  void settings.clearCache(kind);
}

function refreshAll(): void {
  void settings.refreshCache();
  void settings.refreshDevices();
  void settings.refreshModStatus();
  void settings.refreshDiagnostics();
}

onMounted(refreshAll);
</script>

<template>
  <div class="cp-page">
    <div class="cp-page-head">
      <h1 class="cp-page-title">{{ t("tabSettings") }}</h1>
      <button class="cp-pill" type="button" @click="refreshAll"><RefreshCw :size="14" />{{ t("refresh") }}</button>
    </div>

    <section class="cp-settings__group">
      <h2 class="cp-section-title">{{ t("settingsSource") }}</h2>
      <p class="cp-muted cp-settings__hint">{{ t("singleSourceHint") }}</p>
      <div class="cp-settings__list">
        <button
          v-for="provider in sources.providers.value"
          :key="provider.id"
          class="cp-dialog__item"
          :class="{ 'cp-settings__item--on': provider.id === sources.activeId.value }"
          type="button"
          role="radio"
          :aria-checked="provider.id === sources.activeId.value"
          @click="chooseSource(provider.id)"
        >
          <span class="cp-settings__name">{{ provider.label }}</span>
          <span class="cp-muted">{{ sources.authOf(provider.id)?.loggedIn ? t("sourceLoggedIn") : t("sourceLoggedOut") }}</span>
          <Check v-if="provider.id === sources.activeId.value" :size="16" aria-hidden="true" />
        </button>
      </div>
    </section>

    <section v-if="loginProviders.length" class="cp-settings__group">
      <h2 class="cp-section-title">{{ t("settingsAccount") }}</h2>
      <div class="cp-settings__stack">
        <QrLogin v-for="provider in loginProviders" :key="provider.id" :host="host" :session="session" :provider="provider.id" />
      </div>
    </section>

    <section class="cp-settings__group">
      <h2 class="cp-section-title">{{ t("settingsPlayback") }}</h2>
      <div class="cp-settings__row">
        <span class="cp-muted">{{ t("defaultQuality") }}</span>
        <div class="cp-settings__chips">
          <button
            v-for="quality in qualityOptions"
            :key="quality"
            class="cp-chip"
            :class="{ 'cp-chip--on': settings.settings.value?.defaultQuality === quality }"
            type="button"
            @click="setQuality(quality)"
          >
            {{ quality }}
          </button>
        </div>
      </div>
      <div class="cp-settings__row">
        <span class="cp-muted">{{ t("outputDevice") }}</span>
        <div class="cp-settings__chips">
          <button
            class="cp-chip"
            :class="{ 'cp-chip--on': !settings.devices.value?.currentId }"
            type="button"
            @click="setDevice('')"
          >
            {{ t("defaultDevice") }}
          </button>
          <button
            v-for="device in settings.devices.value?.devices ?? []"
            :key="device.id"
            class="cp-chip"
            :class="{ 'cp-chip--on': settings.devices.value?.currentId === device.id }"
            type="button"
            @click="setDevice(device.id)"
          >
            {{ device.name }}
          </button>
        </div>
      </div>
    </section>

    <section class="cp-settings__group">
      <h2 class="cp-section-title">{{ t("settingsCache") }}</h2>
      <div class="cp-settings__row">
        <span class="cp-muted">
          {{ t("cacheSummary", {
            audio: formatBytes(settings.cache.value?.audioBytes ?? 0),
            audioCount: settings.cache.value?.audioCount ?? 0,
            cover: formatBytes(settings.cache.value?.coverBytes ?? 0),
            coverCount: settings.cache.value?.coverCount ?? 0,
            limit: formatBytes(settings.cache.value?.limitBytes ?? 0),
          }) }}
        </span>
        <div class="cp-settings__chips">
          <button class="cp-pill" type="button" @click="clearCache('audio')"><Trash2 :size="14" />{{ t("clearAudio") }}</button>
          <button class="cp-pill" type="button" @click="clearCache('cover')"><Trash2 :size="14" />{{ t("clearCover") }}</button>
          <button class="cp-pill" type="button" @click="clearCache('all')"><Trash2 :size="14" />{{ t("clearAll") }}</button>
        </div>
      </div>
    </section>

    <section class="cp-settings__group">
      <h2 class="cp-section-title">{{ t("settingsMod") }}</h2>
      <div class="cp-settings__row">
        <span class="cp-muted">
          <template v-if="!settings.modStatus.value?.supported">{{ t("modUnsupported") }}</template>
          <template v-else-if="settings.modStatus.value.registered">
            {{ t("modRegistered", { version: settings.modStatus.value.modVersion ?? "-" }) }}
          </template>
          <template v-else>{{ t("modNotRegistered") }}</template>
          <span v-if="settings.modStatus.value?.lastError" class="cp-error-text"> · {{ settings.modStatus.value.lastError }}</span>
        </span>
        <button
          class="cp-pill"
          type="button"
          :disabled="!settings.modStatus.value?.supported || settings.modStatus.value.registered"
          @click="settings.registerMod()"
        >
          <Gamepad2 :size="14" />{{ t("registerMod") }}
        </button>
      </div>
    </section>

    <section class="cp-settings__group">
      <h2 class="cp-section-title">{{ t("settingsDiagnostics") }}</h2>
      <dl class="cp-settings__facts">
        <div><dt>{{ t("backendVersion") }}</dt><dd>{{ sources.hello.value?.backendVersion ?? "-" }}</dd></div>
        <div><dt>{{ t("rpcVersion") }}</dt><dd>{{ sources.hello.value?.rpcVersion ?? "-" }}</dd></div>
        <div><dt>{{ t("platform") }}</dt><dd>{{ sources.hello.value?.platform ?? "-" }}</dd></div>
        <div><dt>{{ t("dataDir") }}</dt><dd class="cp-settings__path">{{ settings.diagnostics.value?.dataDir ?? "-" }}</dd></div>
        <div><dt>{{ t("dbVersion") }}</dt><dd>{{ settings.diagnostics.value?.dbVersion ?? "-" }}</dd></div>
        <div><dt>{{ t("uptime") }}</dt><dd>{{ Math.round((settings.diagnostics.value?.uptimeMs ?? 0) / 1000) }}s</dd></div>
      </dl>
    </section>
  </div>
</template>

<style scoped>
.cp-settings__group {
  margin-bottom: var(--copper-space-6);
}

.cp-settings__hint {
  margin: 0 0 var(--copper-space-3);
  font-size: var(--copper-font-size-sm);
}

.cp-settings__list {
  display: grid;
  gap: 2px;
  max-width: 560px;
}

.cp-settings__item--on {
  background: color-mix(in srgb, var(--copper-accent) 12%, transparent);
  color: var(--copper-accent);
}

.cp-settings__name {
  font-weight: 500;
}

.cp-settings__list .cp-muted {
  margin-left: auto;
  font-size: var(--copper-font-size-sm);
}

.cp-settings__stack {
  display: grid;
  gap: var(--copper-space-2);
  max-width: 640px;
}

.cp-settings__row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: var(--copper-space-3);
  padding: var(--copper-space-3);
  border-radius: var(--copper-radius-md);
  background: var(--copper-surface-2);
  margin-bottom: var(--copper-space-2);
}

.cp-settings__chips {
  display: flex;
  flex-wrap: wrap;
  gap: var(--copper-space-2);
}

.cp-settings__facts {
  display: grid;
  gap: var(--copper-space-2);
  margin: 0;
  max-width: 720px;
}

.cp-settings__facts > div {
  display: flex;
  gap: var(--copper-space-3);
  padding: var(--copper-space-2) var(--copper-space-3);
  border-radius: var(--copper-radius-md);
  background: var(--copper-surface-2);
}

.cp-settings__facts dt {
  flex: none;
  width: 120px;
  color: var(--copper-text-secondary);
  font-size: var(--copper-font-size-sm);
}

.cp-settings__facts dd {
  margin: 0;
  min-width: 0;
}

.cp-settings__path {
  overflow-wrap: anywhere;
  user-select: text;
}
</style>
