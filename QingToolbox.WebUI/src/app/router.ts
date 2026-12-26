import { createRouter, createWebHashHistory } from 'vue-router'
import HomePage from '../pages/HomePage.vue'
import ModulesPage from '../pages/ModulesPage.vue'
import DevicesPage from '../pages/DevicesPage.vue'
import LogsPage from '../pages/LogsPage.vue'
import SettingsPage from '../pages/SettingsPage.vue'
import DevelopmentDiagnosticsPage from '../pages/DevelopmentHomePage.vue'
import type { TranslationKey } from '../localization/messages/en-US'
import { useModuleStore } from './moduleStore'

export const routeTitleKeyByPath = {
  '/': 'navigation.home',
  '/modules': 'navigation.modules',
  '/apps': 'navigation.apps',
  '/island': 'navigation.island',
  '/devices': 'navigation.devices',
  '/running': 'navigation.running',
  '/logs': 'navigation.logs',
  '/settings': 'navigation.settings',
  '/diagnostics': 'navigation.diagnostics',
} as const satisfies Record<string, TranslationKey>

export const router = createRouter({ history: createWebHashHistory(), scrollBehavior:()=>({top:0}), routes: [
  { path: '/', component: HomePage, meta:{titleKey:routeTitleKeyByPath['/']} },
  { path: '/modules', component: ModulesPage, meta:{titleKey:routeTitleKeyByPath['/modules']} },
  { path: '/apps', component: () => import('../pages/AppsPage.vue'), meta:{titleKey:routeTitleKeyByPath['/apps']} },
  { path: '/devices', component: DevicesPage, meta:{titleKey:routeTitleKeyByPath['/devices']} },
  { path: '/island', component: () => import('../island/App.vue'), meta: { titleKey: routeTitleKeyByPath['/island'] } },
  // Running modules live in the module list now; old links land on that filter.
  { path: '/running', redirect: () => { useModuleStore().stateFilter = 'running'; return '/modules' } },
  { path: '/logs', component: LogsPage, meta:{titleKey:routeTitleKeyByPath['/logs']} },
  { path: '/settings', component: SettingsPage, meta:{titleKey:routeTitleKeyByPath['/settings']} },
  { path: '/diagnostics', component: DevelopmentDiagnosticsPage, meta:{titleKey:routeTitleKeyByPath['/diagnostics']} }
] })
