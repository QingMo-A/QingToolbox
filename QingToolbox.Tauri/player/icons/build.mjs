// Generate Windows resources from the same SVG used by the player title bar.
import { execFileSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const here = fileURLToPath(new URL('.', import.meta.url))
const sizes = [256, 128, 96, 64, 48, 40, 32, 24, 20, 16]
const dir = '../../../artifacts/qing-player/win-frames'
execFileSync(process.execPath, [
  '../../node_modules/@tauri-apps/cli/tauri.js', 'icon', 'qing-player.svg', '-o', dir,
  ...sizes.flatMap(size => ['-p', String(size)]),
], { cwd: here, stdio: 'inherit' })

// Tauri uses the first frame for the window. Keep the largest first.
const header = Buffer.alloc(6 + sizes.length * 16)
header.writeUInt16LE(1, 2)
header.writeUInt16LE(sizes.length, 4)
let offset = header.length
const frames = sizes.map((size, i) => {
  const png = readFileSync(new URL(`${dir}/${size}x${size}.png`, import.meta.url))
  if (png.readUInt32BE(16) !== size || png.readUInt32BE(20) !== size || png[25] !== 6)
    throw new Error(`Expected ${size}px RGBA icon`)
  const entry = 6 + 16 * i
  header[entry] = header[entry + 1] = size % 256
  header.writeUInt16LE(1, entry + 4)
  header.writeUInt16LE(32, entry + 6)
  header.writeUInt32LE(png.length, entry + 8)
  header.writeUInt32LE(offset, entry + 12)
  offset += png.length
  return png
})
writeFileSync(new URL('qing-player.ico', import.meta.url), Buffer.concat([header, ...frames]))
