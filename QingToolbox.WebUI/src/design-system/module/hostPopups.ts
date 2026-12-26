import { invoke } from '@tauri-apps/api/core'

export type HostPopupCapability = 'notification.show' | 'dialog.show'
export type ModuleNotification = { title: string; message: string }
export type ModuleDialogInput = { id: string; label: string; value?: string; placeholder?: string; type?: 'text' | 'password'; maxLength?: number }
export type ModuleDialogButton = { id: string; label: string; variant?: 'primary' | 'secondary' | 'danger' | 'ghost' }
export type ModuleDialog = { title: string; labels?: string[]; inputs?: ModuleDialogInput[]; buttons: ModuleDialogButton[] }
export type ModuleDialogResult = { buttonId: string; values: Record<string, string> }

async function requireCapability(capability: HostPopupCapability) {
  const context = await invoke<{ hostApiCapabilities?: string[]; hostCapabilities?: string[] }>('get_module_window_context')
  if (!context.hostApiCapabilities?.includes(capability)) throw { code: 'hostCapabilityUnavailable', message: '此工具箱尚不支持宿主弹窗接口，请更新工具箱本体。' }
  if (!context.hostCapabilities?.includes(capability)) throw { code: 'hostCapabilityNotDeclared', message: `模块身份文件未声明 ${capability} 能力。` }
}

/** Uses the host's corner, stacking, animation, hover pause and dismissal settings. */
export async function showNotification(request: ModuleNotification): Promise<{ id: string }> {
  await requireCapability('notification.show')
  const result = await invoke<unknown>('module_show_notification', { request })
  if (!result || typeof result !== 'object' || !('id' in result) || typeof result.id !== 'string' || !result.id) {
    throw { code: 'moduleUiResultInvalid', message: '信息弹窗未返回有效回执。' }
  }
  return { id: result.id }
}

/** A host-owned themed dialog; close/Escape/module shutdown returns null. */
export async function showDialog(request: ModuleDialog): Promise<ModuleDialogResult | null> {
  await requireCapability('dialog.show')
  const result = await invoke<unknown>('module_show_dialog', { request })
  if (result === null) return null
  const value = result as Partial<ModuleDialogResult> | null
  const inputs = request.inputs ?? []
  if (!value || typeof value !== 'object' || typeof value.buttonId !== 'string' || !request.buttons.some(v => v.id === value.buttonId)
    || !value.values || typeof value.values !== 'object' || Array.isArray(value.values)
    || Object.keys(value.values).length !== inputs.length || inputs.some(v => typeof value.values?.[v.id] !== 'string')) {
    throw { code: 'moduleUiResultInvalid', message: '交互弹窗返回了无效结果。' }
  }
  return value as ModuleDialogResult
}
