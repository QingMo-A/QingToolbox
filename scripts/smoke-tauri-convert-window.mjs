// Fresh host profile and generated fixtures only; never use the installed host.
import { spawn } from 'node:child_process'
import { createServer } from 'node:net'
import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { resolve } from 'node:path'
import assert from 'node:assert/strict'

const root = resolve(import.meta.dirname, '..')
const executable = resolve(process.argv[2] ?? resolve(root, 'QingToolbox.Tauri/src-tauri/target/debug/qingtoolbox-tauri.exe'))
const profile = mkdtempSync(resolve(tmpdir(), 'qing-convert-window-'))
const artifacts = resolve(root, 'artifacts/ui-check/convert')
mkdirSync(artifacts, { recursive: true })
const allocator = createServer()
await new Promise(done => allocator.listen(0, '127.0.0.1', done))
const port = allocator.address().port
await new Promise(done => allocator.close(done))
let vite, host, nextId = 0
const pause = ms => new Promise(done => setTimeout(done, ms))

try {
  if (!await fetch('http://localhost:1420').then(r => r.ok).catch(() => false)) {
    vite = spawn(process.execPath, ['node_modules/vite/bin/vite.js', '--host', 'localhost', '--port', '1420', '--strictPort'], { cwd: resolve(root, 'QingToolbox.WebUI'), stdio: 'ignore', windowsHide: true })
    await wait(() => fetch('http://localhost:1420').then(r => r.ok).catch(() => false))
  }
  for (const folder of ['local', 'roaming']) mkdirSync(resolve(profile, folder), { recursive: true })
  host = spawn(executable, [], { cwd: resolve(root, 'QingToolbox.Tauri/src-tauri'), stdio: 'ignore', windowsHide: true, env: {
    ...process.env, LOCALAPPDATA: resolve(profile, 'local'), APPDATA: resolve(profile, 'roaming'),
    WEBVIEW2_USER_DATA_FOLDER: resolve(profile, 'webview'), WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    QING_TAURI_DISABLE_SINGLE_INSTANCE: '1', QING_TAURI_DISABLE_AUTOSTART_SYNC: '1', QING_TAURI_STARTUP_PRESENTATION: 'main',
  } })
  const main = await waitTarget(v => !v.url?.includes('surface=') && !v.url?.includes('qmod.localhost') && v.type === 'page')
  await wait(() => evaluate(main, 'Boolean(window.__TAURI_INTERNALS__)'))
  await invoke(main, 'list_modules')
  await invoke(main, 'start_module', { moduleId: 'qing.convert' })
  await wait(() => invoke(main, 'get_module_runtime', { moduleId: 'qing.convert' }).then(v => v.state === 'loaded'))
  await invoke(main, 'open_module', { moduleId: 'qing.convert' })
  const converter = await waitTarget(v => v.url?.includes('/qing.convert/'))
  await wait(() => evaluate(converter, 'Boolean(document.querySelector(".convert-workspace"))'))
  assert.match(await evaluate(converter, 'getComputedStyle(document.querySelector(".q-fluent-icon")).fontFamily'), /Segoe Fluent Icons/)
  const permission = await evaluate(converter, `window.__TAURI_INTERNALS__.invoke('plugin:dialog|open', { options: 'invalid-test-options' }).then(() => '', e => String(e))`)
  assert.match(permission, /not allowed|denied/i)
  const savePermission = await evaluate(converter, `window.__TAURI_INTERNALS__.invoke('plugin:dialog|save', { options: 'invalid-test-options' }).then(() => '', e => String(e))`)
  assert.match(savePermission, /not allowed|denied/i)
  const context = await invoke(converter, 'get_module_window_context')
  assert.deepEqual(context.hostCapabilities, ['fileDialog.openFiles', 'fileDialog.openDirectory'])
  assert.equal(context.apiVersion, 1)
  assert.equal(context.hostApiCapabilities.length, 5)
  // Invalid titles prove authorization succeeded without presenting a dialog.
  for (const kind of ['openFiles', 'openDirectory']) {
    const code = await pickerError(converter, { kind, title: '\0' })
    assert.equal(code, 'fileDialogInvalid')
  }
  assert.equal(await pickerError(converter, { kind: 'saveFile' }), 'hostCapabilityNotDeclared')
  assert.equal(await pickerError(main, { kind: 'openFiles' }), 'moduleWindowUnauthorized')
  assert.equal(await pickerError(converter, { kind: 'openFiles', moduleId: 'qing.pdf' }), 'fileDialogInvalid')

  const snapshots = []
  for (const preset of ['qing-default', 'aurora-flow', 'greenline', 'neon-circuit', 'qing-nova']) {
    for (const theme of ['light', 'dark']) {
      await invoke(main, 'update_settings', { update: { appearancePresetId: preset, themeMode: theme } })
      await wait(() => evaluate(converter, `document.documentElement.dataset.appearancePreset === ${JSON.stringify(preset)} && document.documentElement.dataset.theme === ${JSON.stringify(theme)}`))
      await pause(220)
      const snapshot = await evaluate(converter, `(() => { const css=getComputedStyle(document.querySelector('.queue-panel')); return {preset:document.documentElement.dataset.appearancePreset,theme:document.documentElement.dataset.theme,bg:css.backgroundColor,color:css.color,overflow:document.documentElement.scrollWidth>innerWidth}; })()`)
      assert.equal(snapshot.overflow, false)
      snapshots.push(snapshot)
      if (preset === 'qing-default') await screenshot(converter, `image-${theme}.png`)
    }
  }
  assert.notEqual(snapshots[0].bg, snapshots[1].bg)
  await invoke(main, 'update_settings', { update: { appearancePresetId: 'qing-default', themeMode: 'light' } })

  await click(converter, '.header-actions .q-button')
  await wait(() => evaluate(converter, 'Boolean(document.querySelector("[role=dialog]"))'))
  await screenshot(converter, 'engines.png')
  await click(converter, '[aria-label="关闭引擎设置"]')
  await wait(() => evaluate(converter, '!document.querySelector("[role=dialog]")'))
  await click(converter, '.category-tabs button:nth-of-type(2)')
  await wait(() => evaluate(converter, 'Boolean(document.querySelector(".engine-missing"))'))
  assert.equal(await evaluate(converter, 'document.querySelector(".start-button").disabled'), true)
  await screenshot(converter, 'audio.png')
  await click(converter, '.category-tabs button:nth-of-type(3)')
  await wait(() => evaluate(converter, 'Boolean(document.querySelector(".direction"))'))
  await click(converter, '.direction button:nth-of-type(2)')
  await wait(() => evaluate(converter, 'Boolean(document.querySelector(".conversion-boundary"))'))
  await screenshot(converter, 'pdf-word.png')

  await click(converter, '.category-tabs button:nth-of-type(1)')
  await wait(() => evaluate(converter, 'document.querySelector("[role=tab][aria-selected=true]")?.textContent.includes("图片")'))
  const bitmap = resolve(profile, '中文 & 图片.bmp')
  makeBmp(bitmap)
  await invoke(converter, 'invoke_module_window', { method: 'addFiles', payload: { paths: [bitmap], target: 'png' } })
  await wait(() => evaluate(converter, 'document.querySelectorAll(".file-row").length === 1'))
  assert.equal(await evaluate(converter, 'document.querySelector(".start-button").disabled'), false)
  await click(converter, '.start-button')
  await wait(() => evaluate(converter, 'Boolean(document.querySelector(".file-row.succeeded"))'), 30000)
  assert.equal(await evaluate(converter, 'document.querySelector(".error-banner")?.textContent ?? ""'), '')
  await screenshot(converter, 'complete.png')
  for (const width of [480, 1280]) {
    const client = await connect(converter)
    try {
      await client.call('Emulation.setDeviceMetricsOverride', { width, height: 760, deviceScaleFactor: 1, mobile: false })
      await pause(220)
      const size = await client.call('Runtime.evaluate', { expression: '({width:innerWidth,overflow:document.documentElement.scrollWidth>innerWidth})', returnByValue: true })
      assert.equal(size.result.value.width, width)
      assert.equal(size.result.value.overflow, false)
      const capture = await client.call('Page.captureScreenshot', { format: 'png' })
      writeFileSync(resolve(artifacts, `width-${width}.png`), Buffer.from(capture.data, 'base64'))
      await client.call('Emulation.clearDeviceMetricsOverride', {})
    } finally { client.close() }
  }
  writeFileSync(resolve(artifacts, 'report.json'), JSON.stringify({ testProfile: profile, permissions: 'manifest-gated open/directory, no raw plugin or save grant', themes: snapshots, conversion: 'Chinese BMP → PNG through native module window' }, null, 2))
  console.log(`Converter UI, file-dialog ACL, live themes, responsiveness and image conversion passed. Screenshots: ${artifacts}`)
  await invoke(main, 'stop_module', { moduleId: 'qing.convert' })
} finally {
  await stop(host)
  await stop(vite)
}

async function wait(predicate, ms = 15000) {
  const until = Date.now() + ms
  while (Date.now() < until) { const value = await predicate().catch(() => false); if (value) return value; await pause(100) }
  throw Error('Converter window smoke timed out')
}
async function waitTarget(predicate) {
  return wait(async () => (await fetch(`http://127.0.0.1:${port}/json/list`).then(r => r.json())).find(predicate))
}
async function connect(target) {
  const socket = new WebSocket(target.webSocketDebuggerUrl)
  await new Promise((done, reject) => { socket.addEventListener('open', done, { once: true }); socket.addEventListener('error', reject, { once: true }) })
  return {
    close: () => socket.close(),
    call(method, params) {
      const id = ++nextId
      return new Promise((done, reject) => {
        const listener = event => {
          const message = JSON.parse(event.data)
          if (message.id !== id) return
          clearTimeout(timer); socket.removeEventListener('message', listener)
          message.error ? reject(Error(message.error.message)) : done(message.result)
        }
        const timer = setTimeout(() => { socket.removeEventListener('message', listener); reject(Error(`CDP timed out: ${method}`)) }, 15000)
        socket.addEventListener('message', listener)
        socket.send(JSON.stringify({ id, method, params }))
      })
    },
  }
}
async function rpc(target, method, params) {
  const client = await connect(target)
  try { return await client.call(method, params) }
  finally { client.close() }
}
async function evaluate(target, expression) {
  const result = await rpc(target, 'Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true })
  if (result.exceptionDetails) throw Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text)
  return result.result?.value
}
function invoke(target, command, args = {}) { return evaluate(target, `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)}).catch(e => { throw Error(JSON.stringify(e)) })`) }
function pickerError(target, request) { return evaluate(target, `window.__TAURI_INTERNALS__.invoke('module_file_dialog', {request:${JSON.stringify(request)}}).then(() => '', error => error.code)`) }
function click(target, selector) { return evaluate(target, `document.querySelector(${JSON.stringify(selector)}).click(); true`) }
async function screenshot(target, name) {
  // Capture settled controls rather than the middle of their entrance animation.
  await pause(350)
  const result = await rpc(target, 'Page.captureScreenshot', { format: 'png' })
  writeFileSync(resolve(artifacts, name), Buffer.from(result.data, 'base64'))
}
async function stop(child) {
  if (!child || child.exitCode !== null) return
  const killer = spawn('taskkill.exe', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true })
  await new Promise(done => killer.once('exit', done))
}
function makeBmp(path) {
  const bytes = Buffer.alloc(54 + 16 * 16 * 3)
  bytes.write('BM'); bytes.writeUInt32LE(bytes.length, 2); bytes.writeUInt32LE(54, 10); bytes.writeUInt32LE(40, 14)
  bytes.writeInt32LE(16, 18); bytes.writeInt32LE(16, 22); bytes.writeUInt16LE(1, 26); bytes.writeUInt16LE(24, 28)
  for (let i = 54; i < bytes.length; i += 3) { bytes[i] = 180; bytes[i + 1] = 140; bytes[i + 2] = 30 }
  writeFileSync(path, bytes)
}
