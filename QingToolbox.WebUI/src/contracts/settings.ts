import { isRecord } from './app'

export type MainWindowCloseBehavior = 'Ask'|'MinimizeToNotificationArea'|'ExitApplication'
export type StartupPresentationMode = 'MainWindow'|'Minimized'|'FloatingBadge'
export type LanguageCode = 'system'|'zh-CN'|'en-US'
export type EffectiveLanguageCode = 'zh-CN'|'en-US'
export type FontSource = 'default'|'system'|'imported'
export type InfoPopupCorner = 'rightTop'|'rightBottom'|'leftTop'|'leftBottom'
export const DEFAULT_FONT_ID = 'Default'
export interface UpdateCheckPreferences {
  checkHostUpdatesOnStartup?: boolean
  checkModuleUpdatesOnStartup?: boolean
  hostUpdateIntervalMinutes?: number
  moduleUpdateIntervalMinutes?: number
}
export const validUpdateInterval = (value: unknown): value is number => typeof value === 'number' && Number.isInteger(value) && (value === 0 || value >= 5 && value <= 10080)

export interface SettingsFont {
  id: string
  source: FontSource
  displayName: string
  familyName?: string|null
  resourceUrl?: string|null
}

export type SettingsFontOption = SettingsFont

export interface SettingsLanguageOption {
  code: LanguageCode
  displayName: string
  nativeName: string
}

export interface SettingsLanguage {
  code: LanguageCode
  effectiveCode: EffectiveLanguageCode
  displayName: string
  options: SettingsLanguageOption[]
}

export interface SettingsSnapshot {
  checkHostUpdatesOnStartup?: boolean
  checkModuleUpdatesOnStartup?: boolean
  hostUpdateIntervalMinutes?: number
  moduleUpdateIntervalMinutes?: number
  generatedAt: string
  /** Host-selected workspace appearance. Older hosts may omit this field. */
  appearancePresetId?: string
  /**
   * Host-selected light/dark choice, independent of the palette above. Older
   * hosts folded the two into `appearancePresetId` and may omit this field.
   */
  themeMode?: string
  /** Host-selected font. Older hosts may omit this field and use the built-in Default. */
  font?: SettingsFont
  /** Safe system/imported catalog; paths are never included. */
  fonts?: SettingsFontOption[]
  language: SettingsLanguage
  showLogsInSidebar: boolean
  mainWindowCloseBehavior: MainWindowCloseBehavior
  windowWidth?: number
  windowHeight?: number
  startupFullscreen?: boolean
  infoPopupCorner?: InfoPopupCorner
  infoPopupAnimation?: boolean
  floatingBadgeSize?: number
  infoPopupDurationMs?: number
  infoPopupDismissSeconds?: number
  closeBehaviorMessage: string
  launchAtLogin: boolean
  canConfigureLaunchAtLogin: boolean
  canRepairStartup: boolean
  startupPresentationMode: StartupPresentationMode
  startupBackend: string
  startupStatus: string
  startupMessage: string
}

export interface SettingsFontImportResponse {
  disposition: 'Imported'|'Cancelled'
  snapshot: SettingsSnapshot
}

const languageCodes: readonly LanguageCode[] = ['system', 'zh-CN', 'en-US']
const isLanguageCode = (value: unknown): value is LanguageCode =>
  typeof value === 'string' && languageCodes.includes(value as LanguageCode)
const isEffectiveLanguageCode = (value: unknown): value is EffectiveLanguageCode =>
  value === 'zh-CN' || value === 'en-US'
const isLanguageOption = (value: unknown): value is SettingsLanguageOption =>
  isRecord(value) && isLanguageCode(value.code) && typeof value.displayName === 'string' &&
  typeof value.nativeName === 'string'
const isLanguage = (value: unknown): value is SettingsLanguage => {
  if (!isRecord(value) || !isLanguageCode(value.code) ||
      !isEffectiveLanguageCode(value.effectiveCode) || typeof value.displayName !== 'string' ||
      !Array.isArray(value.options) || !value.options.every(isLanguageOption)) return false
  const codes = value.options.map(option => option.code)
  return codes.length === languageCodes.length && new Set(codes).size === codes.length &&
    languageCodes.every(code => codes.includes(code))
}
const date = (value: unknown): value is string =>
  typeof value === 'string' && !Number.isNaN(Date.parse(value))

const isFontSource = (value: unknown): value is FontSource =>
  value === 'default' || value === 'system' || value === 'imported'
const isFont = (value: unknown): value is SettingsFont =>
  isRecord(value) && typeof value.id === 'string' && value.id.length > 0 && value.id.length <= 256 &&
  isFontSource(value.source) && typeof value.displayName === 'string' && value.displayName.length <= 256 &&
  (value.familyName === undefined || value.familyName === null || typeof value.familyName === 'string') &&
  (value.resourceUrl === undefined || value.resourceUrl === null || typeof value.resourceUrl === 'string')

const safeFontResource = (value: string|null|undefined): string|null => {
  if (!value) return null
  try {
    const url = new URL(value)
    const isLegacyWebResource = url.origin === 'https://app.qingtoolbox.local'
    const isTauriResource = (url.protocol === 'qfont:' && url.hostname === 'localhost')
      || url.origin === 'http://qfont.localhost' || url.origin === 'https://qfont.localhost'
    if ((!isLegacyWebResource && !isTauriResource) || !/^\/user-fonts\/(?:font-)?[0-9a-f]{64}\.(ttf|otf|ttc)$/i.test(url.pathname)) return null
    return url.href
  } catch { return null }
}

export const normalizeFont = (value: SettingsFont|undefined|null): SettingsFont => {
  if (!value || value.id === DEFAULT_FONT_ID || value.source === 'default')
    return { id: DEFAULT_FONT_ID, source: 'default', displayName: 'Default', familyName: null, resourceUrl: null }
  if (value.source === 'system' && value.id.startsWith('system:') && value.familyName)
    return { ...value, familyName: value.familyName.slice(0, 128), resourceUrl: null }
  if (value.source === 'imported' && /^imported:[0-9a-f]{64}$/i.test(value.id) && value.resourceUrl) {
    const resourceUrl = safeFontResource(value.resourceUrl)
    return resourceUrl ? { ...value, resourceUrl } : { id: DEFAULT_FONT_ID, source: 'default', displayName: 'Default', familyName: null, resourceUrl: null }
  }
  return { id: DEFAULT_FONT_ID, source: 'default', displayName: 'Default', familyName: null, resourceUrl: null }
}

export const normalizeFontOptions = (value: SettingsFontOption[]|undefined|null): SettingsFontOption[] => {
  const options = [normalizeFont(null), ...(value ?? []).filter(isFont).map(normalizeFont)]
  return options.filter((option, index, all) => all.findIndex(item => item.id === option.id) === index)
}

export const normalizeSettingsSnapshot = (value: SettingsSnapshot): SettingsSnapshot => {
  if (!('font' in value) && !('fonts' in value)) return value
  return {
    ...value,
    font: normalizeFont(value.font),
    fonts: normalizeFontOptions(value.fonts),
  }
}

export const isSettingsFontImportResponse = (value: unknown): value is SettingsFontImportResponse =>
  isRecord(value) && (value.disposition === 'Imported' || value.disposition === 'Cancelled') &&
  isSettingsSnapshot(value.snapshot)

export const isSettingsSnapshot = (value: unknown): value is SettingsSnapshot =>
  isRecord(value) && date(value.generatedAt) &&
  (value.checkHostUpdatesOnStartup === undefined || typeof value.checkHostUpdatesOnStartup === 'boolean') &&
  (value.checkModuleUpdatesOnStartup === undefined || typeof value.checkModuleUpdatesOnStartup === 'boolean') &&
  (value.hostUpdateIntervalMinutes === undefined || validUpdateInterval(value.hostUpdateIntervalMinutes)) &&
  (value.moduleUpdateIntervalMinutes === undefined || validUpdateInterval(value.moduleUpdateIntervalMinutes)) &&
  (!('appearancePresetId' in value) || typeof value.appearancePresetId === 'string') &&
  (!('themeMode' in value) || typeof value.themeMode === 'string') &&
  (!('font' in value) || value.font === null || isFont(value.font)) &&
  (!('fonts' in value) || value.fonts === null || Array.isArray(value.fonts) && value.fonts.every(isFont)) &&
  isLanguage(value.language) &&
  typeof value.showLogsInSidebar === 'boolean' &&
  (value.mainWindowCloseBehavior === 'Ask' || value.mainWindowCloseBehavior === 'MinimizeToNotificationArea' || value.mainWindowCloseBehavior === 'ExitApplication') &&
  (value.windowWidth === undefined || typeof value.windowWidth === 'number' && Number.isInteger(value.windowWidth) && value.windowWidth >= 760 && value.windowWidth <= 7680) &&
  (value.windowHeight === undefined || typeof value.windowHeight === 'number' && Number.isInteger(value.windowHeight) && value.windowHeight >= 520 && value.windowHeight <= 4320) &&
  (value.startupFullscreen === undefined || typeof value.startupFullscreen === 'boolean') &&
  (value.infoPopupCorner === undefined || ['rightTop', 'rightBottom', 'leftTop', 'leftBottom'].includes(value.infoPopupCorner as string)) &&
  (value.infoPopupAnimation === undefined || typeof value.infoPopupAnimation === 'boolean') &&
  (value.floatingBadgeSize === undefined || typeof value.floatingBadgeSize === 'number' && Number.isInteger(value.floatingBadgeSize) && value.floatingBadgeSize >= 40 && value.floatingBadgeSize <= 100) &&
  (value.infoPopupDurationMs === undefined || typeof value.infoPopupDurationMs === 'number' && Number.isInteger(value.infoPopupDurationMs) && value.infoPopupDurationMs >= 100 && value.infoPopupDurationMs <= 2000) &&
  (value.infoPopupDismissSeconds === undefined || typeof value.infoPopupDismissSeconds === 'number' && Number.isInteger(value.infoPopupDismissSeconds) && value.infoPopupDismissSeconds >= 3 && value.infoPopupDismissSeconds <= 60) &&
  typeof value.closeBehaviorMessage === 'string' && typeof value.launchAtLogin === 'boolean' &&
  typeof value.canConfigureLaunchAtLogin === 'boolean' && typeof value.canRepairStartup === 'boolean' &&
  (value.startupPresentationMode === 'MainWindow' || value.startupPresentationMode === 'Minimized' || value.startupPresentationMode === 'FloatingBadge') &&
  typeof value.startupBackend === 'string' && typeof value.startupStatus === 'string' &&
  typeof value.startupMessage === 'string'
