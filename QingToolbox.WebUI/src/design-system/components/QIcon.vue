<script setup lang="ts">
import { computed } from 'vue'

type QIconName =
  | 'home'
  | 'modules'
  | 'apps'
  | 'devices'
  | 'island'
  | 'desktopDevice'
  | 'phoneDevice'
  | 'running'
  | 'logs'
  | 'settings'
  | 'diagnostics'
  | 'pin'
  | 'unpin'
  | 'refresh'
  | 'import'
  | 'download'
  | 'install'
  | 'statusSuccess'
  | 'statusInfo'
  | 'statusWarning'
  | 'statusDanger'
  | 'back'
  | 'search'
  | 'close'
  | 'folder'
  | 'edit'
  | 'remove'
  | 'window'
  | 'power'
  | 'arrowRight'
  | 'plus'

const props = defineProps<{ name: QIconName; size?: number }>()

const fluentGlyphs: Partial<Record<QIconName, string>> = {
  home: '\uE80F',
  modules: '\uE71D',
  devices: '\uE772',
  running: '\uE768',
  logs: '\uE9D9',
  settings: '\uE713',
  diagnostics: '\uE9D2',
  pin: '\uE718',
  unpin: '\uE77A',
}

const fluentGlyph = computed(() => fluentGlyphs[props.name])
</script>

<template>
  <span
    v-if="fluentGlyph"
    class="q-icon q-fluent-icon"
    :style="{ width: `${size ?? 20}px`, height: `${size ?? 20}px`, fontSize: `${size ?? 20}px` }"
    aria-hidden="true"
  >{{ fluentGlyph }}</span>
  <svg
    v-else
    class="q-icon"
    :width="size ?? 20"
    :height="size ?? 20"
    viewBox="0 0 20 20"
    fill="none"
    stroke="currentColor"
    stroke-width="1.7"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
    focusable="false"
  >
    <template v-if="name === 'apps'">
      <rect x="2" y="2" width="6" height="6" rx="1.5" />
      <rect x="2" y="12" width="6" height="6" rx="1.5" />
      <rect x="12" y="12" width="6" height="6" rx="1.5" />
      <path d="M15 2v6m-3-3h6" />
    </template>
    <template v-else-if="name === 'island'">
      <rect x="1" y="5" width="18" height="10" rx="5" />
      <circle cx="6" cy="10" r="1.2" fill="currentColor" />
      <path d="M11 10h4" />
    </template>
    <template v-else-if="name === 'desktopDevice'">
      <rect x="2.5" y="3.5" width="15" height="10.5" rx="1.5" />
      <path d="M10 14v2.5M6.5 16.5h7" />
    </template>
    <template v-else-if="name === 'phoneDevice'">
      <rect x="5.5" y="1.8" width="9" height="16.4" rx="1.8" />
      <path d="M8.5 4.2h3M9.8 15.8h.4" />
    </template>
    <template v-else-if="name === 'refresh'">
      <path d="M16.5 7A7 7 0 1 0 17 11" />
      <path d="M13 3h4v4" />
    </template>
    <template v-else-if="name === 'import'">
      <path d="M10 3v9" />
      <path d="m6.5 8.5 3.5 3.5 3.5-3.5" />
      <path d="M4 13.5v2.5h12v-2.5" />
    </template>
    <template v-else-if="name === 'download'">
      <path d="M10 2.8v9" />
      <path d="m6.4 8.5 3.6 3.6 3.6-3.6" />
      <path d="M3.2 13.8v2.4h13.6v-2.4" />
    </template>
    <template v-else-if="name === 'install'">
      <path d="M10 2.8v8.6" />
      <path d="m6.6 8.1 3.4 3.4 3.4-3.4" />
      <rect x="3" y="13.2" width="14" height="3.8" rx="1.2" />
    </template>
    <template v-else-if="name === 'statusSuccess'">
      <circle cx="10" cy="10" r="7" />
      <path d="m6.8 10.2 2.1 2.1 4.5-4.6" />
    </template>
    <template v-else-if="name === 'statusInfo'">
      <circle cx="10" cy="10" r="7" />
      <path d="M10 9v4M10 6.5h.01" />
    </template>
    <template v-else-if="name === 'statusWarning'">
      <path d="M9 3.7 2.8 15a1.2 1.2 0 0 0 1.1 1.8h12.2a1.2 1.2 0 0 0 1.1-1.8L11 3.7a1.2 1.2 0 0 0-2 0Z" />
      <path d="M10 7v4M10 14h.01" />
    </template>
    <template v-else-if="name === 'statusDanger'">
      <circle cx="10" cy="10" r="7" />
      <path d="m7.5 7.5 5 5m0-5-5 5" />
    </template>
    <template v-else-if="name === 'back'">
      <path d="m9 4-6 6 6 6M3 10h14" />
    </template>
    <template v-else-if="name === 'search'">
      <circle cx="8.5" cy="8.5" r="5.5" />
      <path d="m13 13 4 4" />
    </template>
    <template v-else-if="name === 'close'">
      <path d="m5 5 10 10M15 5 5 15" />
    </template>
    <template v-else-if="name === 'folder'">
      <path d="M2.8 5.5h5l1.5 1.8h7.9v8.2H2.8z" />
      <path d="M2.8 7.3V4.5h4.3l1.4 1.6" />
    </template>
    <template v-else-if="name === 'edit'">
      <path d="m12.7 3.3 4 4L7 17l-4 .8.8-4zM11 5l4 4" />
    </template>
    <template v-else-if="name === 'remove'">
      <path d="M4.5 6.2h11" />
      <path d="M8 3.8h4l.7 2.4H7.3z" />
      <path d="m6.2 6.2.7 10h6.2l.7-10M8.5 9v4.6M11.5 9v4.6" />
    </template>
    <template v-else-if="name === 'window'">
      <rect x="2.5" y="3.5" width="15" height="13" rx="2" />
      <path d="M2.5 7.3h15M5.2 5.4h.1M7.4 5.4h.1" />
    </template>
    <template v-else-if="name === 'power'">
      <path d="M10 2.8v6.4" />
      <path d="M6.2 5.2a6 6 0 1 0 7.6 0" />
    </template>
    <template v-else-if="name === 'arrowRight'">
      <path d="M4 10h12M11.5 5.5 16 10l-4.5 4.5" />
    </template>
    <template v-else-if="name === 'plus'">
      <path d="M10 4v12M4 10h12" />
    </template>
  </svg>
</template>

<style scoped>
/* A shared icon must not depend on the host sidebar stylesheet. */
.q-fluent-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  font-family: "Segoe Fluent Icons", "Segoe MDL2 Assets";
  font-weight: 400;
  line-height: 1;
  opacity: 1 !important;
  pointer-events: none;
}
</style>
