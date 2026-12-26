import type { RequestClient } from '../protocol/RequestClient'
import { isModuleImportPrompt, isModuleImportResult, isModuleManagementResult, isModuleSnapshot, isModuleUpdateInstallResult, type ModuleImportPrompt, type ModuleImportResult, type ModuleManagementResult, type ModuleSnapshot, type ModuleUpdateInstallResult } from '../../contracts/modules'

export class ModuleClient {
  constructor(private readonly requests: RequestClient) {}
  getSnapshot() { return this.requestSnapshot('modules.getSnapshot') }
  async openExternalLink(url: string): Promise<void> {
    const value = await this.requests.request<{ opened: boolean }>('app.openExternalUrl', { url })
    if (value.opened !== true) throw new Error('External link open response validation failed.')
  }
  async importModule(): Promise<ModuleImportResult | ModuleImportPrompt> {
    const value = await this.requests.request<unknown>('modules.import', {})
    if (!isModuleImportResult(value) && !isModuleImportPrompt(value)) throw new Error('Module import result validation failed.')
    return value
  }
  async replaceFromPicker(moduleId: string): Promise<ModuleImportResult | ModuleImportPrompt> {
    const value = await this.requests.request<unknown>('modules.updateFromPicker', { moduleId })
    if (!isModuleImportResult(value) && !isModuleImportPrompt(value)) throw new Error('Module replacement result validation failed.')
    return value
  }
  async confirmIncompatibleImport(token: string): Promise<ModuleImportResult> {
    const value = await this.requests.request<unknown>('modules.confirmIncompatibleImport', { token })
    if (!isModuleImportResult(value) || value.disposition !== 'Imported') throw new Error('Module confirmation result validation failed.')
    return value
  }
  async cancelPendingImport(token: string): Promise<void> {
    await this.requests.request<unknown>('modules.cancelPendingImport', { token })
  }
  load(moduleId: string) { return this.requestSnapshot('modules.load', { moduleId }) }
  activate(moduleId: string) { return this.requestSnapshot('modules.activate', { moduleId }) }
  open(moduleId: string) { return this.requestSnapshot('modules.open', { moduleId }) }
  deactivate(moduleId: string) { return this.requestSnapshot('modules.deactivate', { moduleId }) }
  unload(moduleId: string) { return this.requestSnapshot('modules.unload', { moduleId }) }
  openDirectory(moduleId: string) { return this.requestManagement('modules.openDirectory', moduleId) }
  remove(moduleId: string) { return this.requestManagement('modules.remove', moduleId) }
  checkUpdate(moduleId: string) { return this.requestSnapshot('modules.checkUpdate', { moduleId }) }
  setUpdateCheck(moduleId: string, enabled: boolean) { return this.requestSnapshot('modules.setUpdateCheck', { moduleId, enabled }) }
  downloadUpdate(moduleId: string) { return this.requestSnapshot('modules.downloadUpdate', { moduleId }) }
  async installVerifiedUpdate(moduleId: string): Promise<ModuleUpdateInstallResult> {
    const value = await this.requests.request<unknown>('modules.installVerifiedUpdate', { moduleId })
    if (!isModuleUpdateInstallResult(value)) throw new Error('Module update install result validation failed.')
    return value
  }
  setStartupAuthorization(moduleId: string, enabled: boolean) { return this.requestSnapshot('modules.setStartupAuthorization', { moduleId, enabled }) }
  private async requestSnapshot(command: string, payload: Record<string, unknown> = {}): Promise<ModuleSnapshot> {
    const value = await this.requests.request<unknown>(command, payload)
    if (!isModuleSnapshot(value)) throw new Error('Module snapshot validation failed.')
    return value
  }
  private async requestManagement(command: string, moduleId: string): Promise<ModuleManagementResult> {
    const value = await this.requests.request<unknown>(command, { moduleId })
    if (!isModuleManagementResult(value)) throw new Error('Module management result validation failed.')
    return value
  }
}
