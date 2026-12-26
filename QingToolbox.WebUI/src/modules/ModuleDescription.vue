<script setup lang="ts">
import { computed, inject } from 'vue'
import type { ModuleClient } from '../bridge/clients/ModuleClient'
import { useToastStore } from '../app/toastStore'
import { useLocalization } from '../localization/localization'
import { descriptionParts } from './description'
const props = defineProps<{ text: string }>()
const parts = computed(() => descriptionParts(props.text))
const client = inject<ModuleClient | null>('moduleClient', null)
const toast = useToastStore()
const { t } = useLocalization()
async function open(url: string) {
  try {
    if (!client) throw new Error('Host bridge unavailable')
    await client.openExternalLink(url)
  } catch { toast.show(t('modules.description.openLinkFailed'), 'error') }
}
</script>

<template>
  <span class="module-description"><template v-for="(part, i) in parts" :key="i"><a v-if="part.url" :href="part.url" :title="part.url" target="_blank" rel="noopener noreferrer" @click.stop.prevent="open(part.url)" @keydown.stop>{{ part.text }}</a><template v-else>{{ part.text }}</template></template></span>
</template>

<style scoped>
.module-description { white-space: pre-wrap; overflow-wrap: anywhere; }
.module-description a { color: var(--q-brand); text-decoration: underline; text-decoration-color: color-mix(in srgb, var(--q-brand) 35%, transparent); text-underline-offset: 3px; border-radius: 3px; transition: color 160ms ease, text-decoration-color 160ms ease, background 160ms ease; }
.module-description a:hover { text-decoration-color: currentColor; background: var(--q-brand-soft); }
.module-description a:focus-visible { outline: 2px solid var(--q-brand); outline-offset: 3px; }
@media (prefers-reduced-motion: reduce) { .module-description a { transition: none; } }
</style>
