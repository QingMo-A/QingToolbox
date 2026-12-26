// Keep Win32 extended paths intact in the transfer engine and on disk.
export function displayDirectory(value?: string | null): string {
  if (!value) return ''
  if (/^\\\\\?\\UNC\\/i.test(value)) return '\\\\' + value.slice(8)
  return value.replace(/^\\\\\?\\(?=[a-z]:\\)/i, '')
}
