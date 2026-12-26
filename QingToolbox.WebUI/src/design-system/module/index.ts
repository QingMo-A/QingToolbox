// Build-time reuse only. Each module still packages its own static assets.
// No dependency on the shell runtime, router, Pinia stores or main-window IPC.
export { default as QButton } from '../components/QButton.vue'
export { default as QIconButton } from '../components/QIconButton.vue'
export { default as QIcon } from '../components/QIcon.vue'
export { default as QModal } from '../components/QModal.vue'
export { default as QModalInput } from '../components/QModalInput.vue'
export { default as QModalLabel } from '../components/QModalLabel.vue'
export { adoptHostAppearance, applyAppearance } from './hostAppearance'
export { selectFiles, selectDirectory, selectSavePath } from './hostFiles'
export type { HostFileCapability, FileFilter, FileDialogOptions, DirectoryDialogOptions } from './hostFiles'
export { showNotification, showDialog } from './hostPopups'
export type { HostPopupCapability, ModuleNotification, ModuleDialog, ModuleDialogInput, ModuleDialogButton, ModuleDialogResult } from './hostPopups'
