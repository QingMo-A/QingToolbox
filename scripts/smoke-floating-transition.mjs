// Own process + disposable profile only; no changes to the installed toolbox.
import { spawn } from 'node:child_process'
import { createServer } from 'node:net'
import { mkdirSync, mkdtempSync, realpathSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, dirname, resolve } from 'node:path'
import assert from 'node:assert/strict'

const root = resolve(import.meta.dirname, '..')
const executable = resolve(process.argv[2] ?? resolve(root, 'QingToolbox.Tauri/src-tauri/target/debug/qingtoolbox-tauri.exe'))
const profile = mkdtempSync(resolve(tmpdir(), 'qing-floating-transition-'))
for (const name of ['local', 'roaming']) mkdirSync(resolve(profile, name), { recursive: true })
const allocator = createServer()
await new Promise(done => allocator.listen(0, '127.0.0.1', done))
const port = allocator.address().port
await new Promise(done => allocator.close(done))
let vite, host, sequence = 0
const pause = ms => new Promise(done => setTimeout(done, ms))
try {
  if (!await fetch('http://localhost:1420').then(r => r.ok).catch(() => false)) {
    vite = spawn(process.execPath, ['node_modules/vite/bin/vite.js', '--host', 'localhost', '--port', '1420', '--strictPort'], { cwd: resolve(root, 'QingToolbox.WebUI'), stdio: 'ignore', windowsHide: true })
    await wait(() => fetch('http://localhost:1420').then(r => r.ok).catch(() => false))
  }
  host = spawn(executable, [], { cwd: resolve(root, 'QingToolbox.Tauri/src-tauri'), stdio: 'ignore', windowsHide: true, env: {
    ...process.env, LOCALAPPDATA: resolve(profile, 'local'), APPDATA: resolve(profile, 'roaming'), WEBVIEW2_USER_DATA_FOLDER: resolve(profile, 'webview'),
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`, QING_TAURI_DISABLE_SINGLE_INSTANCE: '1',
    QING_TAURI_DISABLE_AUTOSTART_SYNC: '1', QING_TAURI_DISABLE_UPDATE_CHECK: '1', QING_TAURI_STARTUP_PRESENTATION: 'main',
  } })
  const main = await target(v => v.type === 'page' && !v.url?.includes('surface=') && !v.url?.includes('qmod.localhost'))
  const badge = await target(v => v.type === 'page' && v.url?.includes('surface=floating-badge'))
  await wait(() => evaluate(badge, 'Boolean(document.querySelector(".floating-badge"))'))
  await invoke(main, 'set_devices_discovery_enabled', { enabled: false })
  const geometry = async () => ({
    position: await invoke(main, 'plugin:window|outer_position', { label: 'main' }),
    size: await invoke(main, 'plugin:window|outer_size', { label: 'main' }),
    maximized: await invoke(main, 'plugin:window|is_maximized', { label: 'main' }),
  })
  const visible = label => invoke(main, 'plugin:window|is_visible', { label })
  const before = await geometry()
  await evaluate(badge, `(async () => {
    window.__arrivals = [];
    await window.__TAURI_INTERNALS__.invoke('plugin:event|listen', {
      event:'floating-badge:arrived', target:{kind:'Any'},
      handler:window.__TAURI_INTERNALS__.transformCallback(event => __arrivals.push(event.payload))
    }); return true;
  })()`)
  // Normal handoff: real HWND visibility, DOM arrival, unchanged real geometry.
  await invoke(main, 'control_main_window', { action: 'floatingBadge' })
  await wait(async () => !await visible('main'))
  assert.equal(await visible('floating-badge'), true)
  await wait(() => evaluate(badge, '__arrivals.length === 1'))
  await invoke(badge, 'show_main_from_floating_badge')
  await wait(() => visible('main'))
  assert.deepEqual(await geometry(), before)
  console.log('Native handoff + badge arrival + restore geometry passed')

  // Restore while animation/painting is still pending; no stale hide later.
  await invoke(main, 'control_main_window', { action: 'floatingBadge' })
  await pause(100)
  await invoke(badge, 'show_main_from_floating_badge')
  await pause(550)
  assert.equal(await visible('main'), true)
  assert.deepEqual(await geometry(), before)
  console.log('Interrupted transition cannot hide a restored window')

  // If the badge does not acknowledge a paint, keep the original main window.
  await evaluate(badge, 'window.__savedRaf=requestAnimationFrame; window.requestAnimationFrame=()=>0; true')
  await invoke(main, 'control_main_window', { action: 'floatingBadge' })
  await pause(1800)
  assert.equal(await visible('main'), true)
  await evaluate(badge, 'window.requestAnimationFrame=window.__savedRaf; true')
  await invoke(badge, 'show_main_from_floating_badge')
  console.log('Missing painted acknowledgment preserves main window')

  // A non-badge window must not be allowed to forge presentation readiness.
  await assert.rejects(invoke(main, 'acknowledge_floating_badge_presentation', { generation: 1, animate: true }), /floatingBadgeUnauthorized/)
  const session = await connect(badge)
  try {
    await session.call('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] })
    const old = await evaluate(badge, '__arrivals.length')
    await invoke(main, 'control_main_window', { action: 'floatingBadge' })
    await wait(async () => !await visible('main'))
    await wait(() => evaluate(badge, `__arrivals.length > ${old}`))
    assert.equal(await evaluate(badge, '__arrivals.at(-1).animate'), false)
    await invoke(badge, 'show_main_from_floating_badge')
  } finally { session.close() }
  assert.deepEqual(await geometry(), before)
  console.log('Reduced-motion handoff + native caller boundary passed')

  await invoke(main, 'control_main_window', { action: 'toggleMaximize' })
  const maximized = await geometry()
  assert.equal(maximized.maximized, true)
  await invoke(main, 'control_main_window', { action: 'floatingBadge' })
  await wait(async () => !await visible('main'))
  await invoke(badge, 'show_main_from_floating_badge')
  await wait(() => visible('main'))
  assert.deepEqual(await geometry(), maximized)
  console.log('Maximized window restores without changing native bounds')
  console.log('Floating transition smoke passed; disposable profile: ' + profile)
} finally {
  for (const child of [host, vite]) {
    if (child && child.exitCode === null) {
      const killer = spawn('taskkill.exe', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true })
      await new Promise(done => killer.once('exit', done))
    }
  }
  // Remove only this run's generated profile, after its owned process tree
  // exits. Resolve and verify the absolute path before recursive cleanup.
  const resolved = realpathSync(profile)
  if (resolved === realpathSync(resolve(profile)) && dirname(resolved).toLowerCase() === realpathSync(tmpdir()).toLowerCase()
      && basename(resolved).startsWith('qing-floating-transition-')) {
    rmSync(resolved, { recursive: true, force: true, maxRetries: 8, retryDelay: 120 })
  }
}
async function wait(predicate) {
  const until = Date.now() + 20000
  while (Date.now() < until) { const value = await predicate().catch(() => false); if (value) return value; await pause(50) }
  throw Error('Floating transition probe timed out')
}
function target(predicate) { return wait(async () => (await fetch(`http://127.0.0.1:${port}/json/list`).then(r => r.json())).find(predicate)) }
async function connect(page) {
  const socket = new WebSocket(page.webSocketDebuggerUrl)
  await new Promise((done, reject) => { socket.addEventListener('open', done, { once: true }); socket.addEventListener('error', reject, { once: true }) })
  return {
    close: () => socket.close(),
    call: (method, params) => new Promise((done, reject) => {
      const id = ++sequence
      const timer = setTimeout(() => reject(Error(`CDP timeout: ${method}`)), 10000)
      const handler = event => {
        const message = JSON.parse(event.data)
        if (message.id !== id) return
        clearTimeout(timer); socket.removeEventListener('message', handler)
        message.error ? reject(Error(message.error.message)) : done(message.result)
      }
      socket.addEventListener('message', handler)
      socket.send(JSON.stringify({ id, method, params }))
    }),
  }
}
async function evaluate(page, expression) {
  const session = await connect(page)
  try {
    const result = await session.call('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true })
    if (result.exceptionDetails) throw Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text)
    return result.result?.value
  } finally { session.close() }
}
function invoke(page, command, args = {}) { return evaluate(page, `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)},${JSON.stringify(args)}).catch(error=>{throw Error(JSON.stringify(error))})`) }
