import { invoke } from '@tauri-apps/api/core'

export type HostFileCapability = 'fileDialog.openFiles' | 'fileDialog.openDirectory' | 'fileDialog.saveFile'
export type FileFilter = { name: string; extensions: string[] }
export type FileDialogOptions = { title?: string; defaultPath?: string; filters?: FileFilter[] }
export type DirectoryDialogOptions = Pick<FileDialogOptions, 'title' | 'defaultPath'>
type Context = { hostCapabilities?: string[]; hostApiCapabilities?: string[] }

async function select(capability: HostFileCapability, request: Record<string, unknown>): Promise<string[] | null> {
  // Feature detection allows additive API-v1 services without guessing based
  // on a host release string. Old hosts give an actionable error, not a broken picker.
  const context = await invoke<Context>('get_module_window_context')
  if (!context.hostApiCapabilities?.includes(capability)) {
    throw { code: 'hostCapabilityUnavailable', message: '此工具箱尚不支持通用文件选择接口，请更新工具箱本体。' }
  }
  if (!context.hostCapabilities?.includes(capability)) {
    throw { code: 'hostCapabilityNotDeclared', message: `模块身份文件未声明 ${capability} 能力。` }
  }
  const result = await invoke<unknown>('module_file_dialog', { request })
  if (result === null) return null
  if (!result || typeof result !== 'object' || !('paths' in result) ||
      !Array.isArray(result.paths) || result.paths.length < 1 || result.paths.length > 256 ||
      !result.paths.every(path => typeof path === 'string' && path.length > 0)) {
    throw { code: 'fileDialogResultInvalid', message: '文件选择器返回了无效结果。' }
  }
  return result.paths as string[]
}

/** Selected files are always an array; cancellation is null, never an error. */
export function selectFiles(options: FileDialogOptions & { multiple?: boolean } = {}): Promise<string[] | null> {
  return select('fileDialog.openFiles', { ...options, kind: 'openFiles' })
}

export async function selectDirectory(options: DirectoryDialogOptions = {}): Promise<string | null> {
  const paths = await select('fileDialog.openDirectory', { ...options, kind: 'openDirectory' })
  return paths?.[0] ?? null
}

/** Chooses a destination only; the module remains responsible for writing. */
export async function selectSavePath(options: FileDialogOptions = {}): Promise<string | null> {
  const paths = await select('fileDialog.saveFile', { ...options, kind: 'saveFile' })
  return paths?.[0] ?? null
}
