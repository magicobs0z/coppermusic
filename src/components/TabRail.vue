<script setup lang="ts">
import { AudioLines, BarChart3, Check, ChevronDown, Disc3, Home, Library, ListMusic, Search, Settings } from "@lucide/vue";
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import type { ProviderId } from "../api/types";
import type { CopperHostSdkV1 } from "../sdk/hostSdkV1";
import type { PlayerSession } from "../stores";
import type { TabId } from "../types/ui";

const props = defineProps<{
  host: CopperHostSdkV1;
  session: PlayerSession;
  active: TabId;
}>();

const emit = defineEmits<{ select: [tab: TabId] }>();

const t = props.host.i18n.t;
const menuOpen = ref(false);
const root = ref<HTMLElement>();

const tabs = computed(() => [
  { id: "home" as const, icon: Home, label: t("tabHome") },
  { id: "search" as const, icon: Search, label: t("tabSearch") },
  { id: "charts" as const, icon: BarChart3, label: t("tabCharts") },
  { id: "playlists" as const, icon: ListMusic, label: t("tabPlaylists") },
  { id: "library" as const, icon: Library, label: t("tabLibrary") },
  { id: "playing" as const, icon: AudioLines, label: t("tabPlaying") },
  { id: "settings" as const, icon: Settings, label: t("tabSettings") },
]);

const sources = props.session.sources;
const activeProvider = computed(() => sources.active.value);

async function choose(id: ProviderId): Promise<void> {
  menuOpen.value = false;
  await sources.setActive(id);
  props.host.toast?.(props.host.i18n.t("sourceSwitched", { source: sources.provider(id)?.label ?? id }), "info");
}

function onDocumentPointerdown(event: PointerEvent): void {
  if (!menuOpen.value) return;
  const target = event.target;
  if (target instanceof Node && root.value?.contains(target)) return;
  menuOpen.value = false;
}

onMounted(() => document.addEventListener("pointerdown", onDocumentPointerdown));
onBeforeUnmount(() => document.removeEventListener("pointerdown", onDocumentPointerdown));
</script>

<template>
  <nav ref="root" class="cp-rail" :aria-label="t('navLabel')">
    <div class="cp-rail__source">
      <button
        class="cp-rail__item cp-rail__source-btn"
        type="button"
        :title="t('sourceSwitch')"
        :aria-expanded="menuOpen"
        @click="menuOpen = !menuOpen"
      >
        <Disc3 :size="20" aria-hidden="true" />
        <span class="cp-rail__label cp-ellipsis">{{ activeProvider?.label ?? t("sourceNone") }}</span>
        <ChevronDown class="cp-rail__chevron" :size="14" aria-hidden="true" />
      </button>
      <div v-if="menuOpen" class="cp-rail__menu cp-popover" role="menu">
        <button
          v-for="provider in sources.providers.value"
          :key="provider.id"
          class="cp-rail__menu-item"
          :class="{ 'cp-rail__menu-item--on': provider.id === sources.activeId.value }"
          type="button"
          role="menuitemradio"
          :aria-checked="provider.id === sources.activeId.value"
          @click="choose(provider.id)"
        >
          <span class="cp-ellipsis">{{ provider.label }}</span>
          <span class="cp-rail__menu-meta">
            <span v-if="!provider.capabilities.playback">{{ t("sourceNoPlayback") }}</span>
            <span v-else-if="sources.authOf(provider.id)?.loggedIn">{{ t("sourceLoggedIn") }}</span>
            <span v-else>{{ t("sourceLoggedOut") }}</span>
          </span>
          <Check v-if="provider.id === sources.activeId.value" :size="14" aria-hidden="true" />
        </button>
        <p class="cp-rail__hint">{{ t("singleSourceHint") }}</p>
      </div>
    </div>

    <div class="cp-rail__items">
      <button
        v-for="tab in tabs"
        :key="tab.id"
        class="cp-rail__item"
        :class="{ 'cp-rail__item--on': tab.id === active }"
        type="button"
        :title="tab.label"
        :aria-current="tab.id === active ? 'page' : undefined"
        @click="emit('select', tab.id)"
      >
        <component :is="tab.icon" :size="20" aria-hidden="true" />
        <span class="cp-rail__label cp-ellipsis">{{ tab.label }}</span>
      </button>
    </div>
  </nav>
</template>

<style scoped>
/* 左侧区域：无卡片包裹、无描边；只有选中的标签页叠一层淡底。 */
.cp-rail {
  position: relative;
  flex: none;
  display: flex;
  flex-direction: column;
  gap: var(--copper-space-3);
  width: 208px;
  padding: var(--copper-space-4) var(--copper-space-2);
  overflow-y: auto;
  scrollbar-width: none;
}

.cp-rail__source {
  position: relative;
}

.cp-rail__items {
  display: grid;
  gap: 2px;
}

.cp-rail__item {
  display: flex;
  align-items: center;
  gap: var(--copper-space-3);
  width: 100%;
  height: 40px;
  padding: 0 var(--copper-space-3);
  border-radius: var(--copper-radius-md);
  color: var(--copper-text-secondary);
  text-align: left;
  transition:
    background-color var(--copper-duration-fast) var(--copper-easing),
    color var(--copper-duration-fast) var(--copper-easing);
}

.cp-rail__item:hover {
  background: var(--copper-hover);
  color: var(--copper-text);
}

.cp-rail__item--on,
.cp-rail__item--on:hover {
  background: color-mix(in srgb, var(--copper-accent) 14%, transparent);
  color: var(--copper-accent);
}

.cp-rail__label {
  flex: 1;
  min-width: 0;
  font-weight: 500;
}

.cp-rail__chevron {
  flex: none;
  color: var(--copper-text-disabled);
}

.cp-rail__menu {
  position: absolute;
  z-index: 20;
  top: calc(100% + var(--copper-space-1));
  left: 0;
  width: 248px;
  padding: var(--copper-space-2);
  display: grid;
  gap: 2px;
}

.cp-rail__menu-item {
  display: flex;
  align-items: center;
  gap: var(--copper-space-2);
  width: 100%;
  min-height: var(--copper-control-h);
  padding: 0 var(--copper-space-2);
  border-radius: var(--copper-radius-md);
  color: var(--copper-text);
  text-align: left;
  transition: background-color var(--copper-duration-fast) var(--copper-easing);
}

.cp-rail__menu-item:hover {
  background: var(--copper-hover);
}

.cp-rail__menu-item--on {
  color: var(--copper-accent);
}

.cp-rail__menu-meta {
  margin-left: auto;
  color: var(--copper-text-secondary);
  font-size: var(--copper-font-size-xs);
  white-space: nowrap;
}

.cp-rail__hint {
  margin: var(--copper-space-1) var(--copper-space-2) 0;
  color: var(--copper-text-disabled);
  font-size: var(--copper-font-size-xs);
  line-height: 1.5;
}

/* 两层适应：窄页面只留 icon，宽页面 icon + 标题。 */
@container (max-width: 900px) {
  .cp-rail {
    width: 64px;
    padding-inline: var(--copper-space-2);
  }

  .cp-rail__item {
    justify-content: center;
    padding: 0;
  }

  .cp-rail__label,
  .cp-rail__chevron {
    display: none;
  }
}
</style>
