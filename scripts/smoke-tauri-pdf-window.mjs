// Uses a fresh test profile, never the installed host or the user's PDFs.
import { spawn } from 'node:child_process'
import { createServer } from 'node:net'
import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { resolve } from 'node:path'
import assert from 'node:assert/strict'

const root = resolve(import.meta.dirname, '..')
const executable = resolve(process.argv[2] ?? resolve(root, 'QingToolbox.Tauri/src-tauri/target/debug/qingtoolbox-tauri.exe'))
const profile = mkdtempSync(resolve(tmpdir(), 'qing-pdf-window-'))
const artifacts = resolve(root, 'artifacts/ui-check/pdf')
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
  const main = await waitTarget(value => !value.url?.includes('surface=') && !value.url?.includes('qmod.localhost') && value.type === 'page')
  await wait(() => evaluate(main, 'Boolean(window.__TAURI_INTERNALS__)'))
  await invoke(main, 'list_modules')
  await invoke(main, 'start_module', { moduleId: 'qing.pdf' })
  await wait(() => invoke(main, 'get_module_runtime', { moduleId: 'qing.pdf' }).then(value => value.state === 'loaded'))
  await invoke(main, 'open_module', { moduleId: 'qing.pdf' })
  const pdf = await waitTarget(value => value.url?.includes('/qing.pdf/'))
  await wait(() => evaluate(pdf, 'Boolean(document.querySelector(".pdf-workspace")) && document.querySelector(".runtime")?.textContent === "已就绪"'))

  const context = await invoke(pdf, 'get_module_window_context')
  assert.deepEqual(context.hostCapabilities, ['fileDialog.openFiles', 'fileDialog.openDirectory', 'fileDialog.saveFile'])
  for (const kind of ['openFiles', 'openDirectory', 'saveFile']) {
    const code = await evaluate(pdf, `window.__TAURI_INTERNALS__.invoke('module_file_dialog', {request:{kind:${JSON.stringify(kind)},title:'\u0000'}}).then(() => '', e => e.code)`)
    assert.equal(code, 'fileDialogInvalid')
  }

  // Published old PDF packages retain their narrowly scoped compatibility API.
  for (const command of ['plugin:dialog|open', 'plugin:dialog|save']) {
    const result = await evaluate(pdf, `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, { options: 'invalid-test-options' }).then(() => '', e => String(e))`)
    assert.match(result, /invalid args|invalid type/i)
    assert.doesNotMatch(result, /not allowed|denied/i)
  }
  const popup = await waitTarget(value => value.url?.includes('surface=info-popup'))
  const denied = await evaluate(popup, `window.__TAURI_INTERNALS__.invoke('plugin:dialog|open', { options: 'invalid-test-options' }).then(() => '', e => String(e))`)
  assert.match(denied, /not allowed|denied/i)
  console.log('PDF open/save ACL passed; unrelated popup remains denied.')

  const snapshots = []
  for (const preset of ['qing-default', 'aurora-flow', 'greenline', 'neon-circuit', 'qing-nova']) {
    for (const theme of ['light', 'dark']) {
      await invoke(main, 'update_settings', { update: { appearancePresetId: preset, themeMode: theme } })
      await wait(() => evaluate(pdf, `document.documentElement.dataset.appearancePreset === ${JSON.stringify(preset)} && document.documentElement.dataset.theme === ${JSON.stringify(theme)}`))
      await pause(350)
      const snapshot = await evaluate(pdf, `(() => { const css=getComputedStyle(document.querySelector('.tool-card')); return {preset:document.documentElement.dataset.appearancePreset,theme:document.documentElement.dataset.theme,bg:css.backgroundColor,color:css.color,overflow:document.documentElement.scrollWidth>innerWidth,ready:document.querySelector('.runtime').textContent}; })()`)
      assert.equal(snapshot.overflow, false)
      assert.equal(snapshot.ready, '已就绪')
      assert.equal(await evaluate(pdf, `document.querySelector('.pdf-viewport').scrollHeight <= document.querySelector('.pdf-viewport').clientHeight + 1`), true)
      snapshots.push(snapshot)
      await screenshot(pdf, `${preset}-${theme}.png`)
    }
  }
  assert.notEqual(snapshots[0].bg, snapshots[1].bg)
  writeFileSync(resolve(artifacts, 'themes.json'), JSON.stringify(snapshots, null, 2))
  console.log('All 5 skins × light/dark changed live without restarting the PDF process.')

  const first = resolve(profile, '中文一.pdf'), second = resolve(profile, '中文二.pdf')
  fixture(first, 2); fixture(second, 1)
  await invoke(pdf, 'invoke_module_window', { method: 'addMergeFiles', payload: { paths: [first, second] } })
  await evaluate(pdf, `document.querySelector('.header-actions button').click(); true`)
  await wait(() => evaluate(pdf, `document.querySelectorAll('.file-row').length === 2`))
  await screenshot(pdf, 'files.png')
  await evaluate(pdf, `document.querySelectorAll('.file-row')[1].querySelector('[aria-label="上移"]').click(); true`)
  await wait(() => evaluate(pdf, `document.querySelector('.file-copy strong')?.textContent === '中文二.pdf'`))
  const merged = await invoke(pdf, 'invoke_module_window', { method: 'runMerge', payload: { outputPath: resolve(profile, '合并结果.pdf') } })
  assert.equal(merged.result.operation, 'merge')
  const inspected = await invoke(pdf, 'invoke_module_window', { method: 'setSource', payload: { path: resolve(profile, '合并结果.pdf') } })
  assert.equal(inspected.source.pages, 3)
  await evaluate(pdf, `document.querySelector('.header-actions button').click(); document.getElementById('tab-split').click(); true`)
  await wait(() => evaluate(pdf, `document.querySelector('.source-card strong')?.textContent === '合并结果.pdf'`))
  await screenshot(pdf, 'split.png')
  await invoke(main, 'update_settings', { update: { appearancePresetId: 'qing-default', themeMode: 'light' } })
  for (const width of [480, 1280]) {
    // Emulation belongs to the CDP connection. Keep that connection alive
    // until the geometry assertions and screenshot are complete.
    const client = await connect(pdf)
    try {
      await client.call('Emulation.setDeviceMetricsOverride', { width, height: 760, deviceScaleFactor: 1, mobile: false })
      await pause(250)
      const size = await client.call('Runtime.evaluate', { expression: '({width:innerWidth,overflow:document.documentElement.scrollWidth>innerWidth})', returnByValue: true })
      assert.equal(size.result.value.width, width)
      assert.equal(size.result.value.overflow, false)
      const capture = await client.call('Page.captureScreenshot', { format: 'png' })
      writeFileSync(resolve(artifacts, `width-${width}.png`), Buffer.from(capture.data, 'base64'))
      await client.call('Emulation.clearDeviceMetricsOverride', {})
    } finally { client.close() }
  }
  const before = await invoke(main, 'get_module_runtime', { moduleId: 'qing.pdf' })
  assert.equal(before.state, 'loaded')
  writeFileSync(resolve(artifacts, 'report.json'), JSON.stringify({ permissions: 'open/save scoped', themes: snapshots.length, pages: inspected.source.pages, testProfile: profile }, null, 2))
  console.log(`PDF import/sort/merge (3 pages) passed. Screenshots: ${artifacts}`)
  await invoke(main, 'stop_module', { moduleId: 'qing.pdf' })
} finally {
  await stop(host); await stop(vite)
}

async function wait(predicate, ms = 15000) {
  const until = Date.now() + ms
  while (Date.now() < until) { const value = await predicate().catch(() => false); if (value) return value; await pause(100) }
  throw Error('PDF window smoke timed out')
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
        const timer = setTimeout(() => reject(Error(`CDP timed out: ${method}`)), 15000)
        const listener = event => {
          const message = JSON.parse(event.data)
          if (message.id !== id) return
          clearTimeout(timer); socket.removeEventListener('message', listener)
          message.error ? reject(Error(message.error.message)) : done(message.result)
        }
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
async function screenshot(target, name) {
  const result = await rpc(target, 'Page.captureScreenshot', { format: 'png' })
  writeFileSync(resolve(artifacts, name), Buffer.from(result.data, 'base64'))
}
async function stop(child) {
  if (!child || child.exitCode !== null) return
  const killer = spawn('taskkill.exe', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true })
  await new Promise(done => killer.once('exit', done))
}
function fixture(path, pages) {
  const objects = ['<< /Type /Catalog /Pages 2 0 R >>', `<< /Type /Pages /Kids [${Array.from({ length: pages }, (_, i) => `${i + 3} 0 R`).join(' ')}] /Count ${pages} >>`, ...Array.from({ length: pages }, () => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << >> >>')]
  let document = '%PDF-1.4\n', offsets = [0]
  for (let i = 0; i < objects.length; i++) { offsets.push(Buffer.byteLength(document)); document += `${i + 1} 0 obj\n${objects[i]}\nendobj\n` }
  const xref = Buffer.byteLength(document)
  document += `xref\n0 ${offsets.length}\n0000000000 65535 f \n${offsets.slice(1).map(value => `${String(value).padStart(10, '0')} 00000 n \n`).join('')}trailer\n<< /Size ${offsets.length} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`
  writeFileSync(path, document)
}
