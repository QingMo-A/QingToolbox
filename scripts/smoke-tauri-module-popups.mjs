// Native host-service probe: only generated fixtures and a disposable profile.
import { spawn } from 'node:child_process'
import { createServer } from 'node:net'
import { cpSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { resolve } from 'node:path'
import assert from 'node:assert/strict'

const root = resolve(import.meta.dirname, '..')
const executable = resolve(process.argv[2] ?? resolve(root, 'QingToolbox.Tauri/src-tauri/target/debug/qingtoolbox-tauri.exe'))
const profile = mkdtempSync(resolve(tmpdir(), 'qing-module-popups-'))
const artifacts = resolve(root, 'artifacts/ui-check/module-popups')
mkdirSync(artifacts, { recursive: true })
const fixture = resolve(profile, 'local/QingToolbox.Dev/Modules/qing.convert')
cpSync(resolve(root, 'QingToolbox.Tauri/src-tauri/resources/modules/qing.convert'), fixture, { recursive: true })
const manifest = JSON.parse(readFileSync(resolve(fixture, 'module.json'), 'utf8'))
manifest.hostCapabilities = ['fileDialog.openFiles', 'fileDialog.openDirectory', 'notification.show', 'dialog.show']
writeFileSync(resolve(fixture, 'module.json'), JSON.stringify(manifest))
mkdirSync(resolve(profile, 'roaming'), { recursive: true })
const allocator = createServer()
await new Promise(done => allocator.listen(0, '127.0.0.1', done))
const port = allocator.address().port
await new Promise(done => allocator.close(done))
const pause = ms => new Promise(done => setTimeout(done, ms))
let vite, host, nextId = 0

try {
  if (!await fetch('http://localhost:1420').then(r => r.ok).catch(() => false)) {
    vite = spawn(process.execPath, ['node_modules/vite/bin/vite.js', '--host', 'localhost', '--port', '1420', '--strictPort'], { cwd: resolve(root, 'QingToolbox.WebUI'), stdio: 'ignore', windowsHide: true })
    await wait(() => fetch('http://localhost:1420').then(r => r.ok).catch(() => false))
  }
  host = spawn(executable, [], { cwd: resolve(root, 'QingToolbox.Tauri/src-tauri'), stdio: 'ignore', windowsHide: true, env: {
    ...process.env, LOCALAPPDATA: resolve(profile, 'local'), APPDATA: resolve(profile, 'roaming'), WEBVIEW2_USER_DATA_FOLDER: resolve(profile, 'webview'),
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`, QING_TAURI_DISABLE_SINGLE_INSTANCE: '1', QING_TAURI_DISABLE_AUTOSTART_SYNC: '1', QING_TAURI_STARTUP_PRESENTATION: 'main',
  } })
  const main = await target(v => v.type === 'page' && !v.url?.includes('surface=') && !v.url?.includes('qmod.localhost'))
  await wait(() => evaluate(main, 'Boolean(window.__TAURI_INTERNALS__)'))
  await invoke(main, 'list_modules')
  await invoke(main, 'start_module', { moduleId: 'qing.convert' })
  await wait(() => invoke(main, 'get_module_runtime', { moduleId: 'qing.convert' }).then(v => v.state === 'loaded'))
  await invoke(main, 'open_module', { moduleId: 'qing.convert' })
  const module = await target(v => v.url?.includes('/qing.convert/'))
  await wait(() => evaluate(module, 'Boolean(window.__TAURI_INTERNALS__)'))
  const context = await invoke(module, 'get_module_window_context')
  assert.equal(context.hostCapabilities.includes('dialog.show'), true)
  assert.equal(context.hostApiCapabilities.length, 5)
  // A real module declaring only file services cannot borrow popup grants.
  await invoke(main, 'start_module', { moduleId: 'qing.pdf' })
  await wait(() => invoke(main, 'get_module_runtime', { moduleId: 'qing.pdf' }).then(v => v.state === 'loaded'))
  await invoke(main, 'open_module', { moduleId: 'qing.pdf' })
  const pdf = await target(v => v.url?.includes('/qing.pdf/'))
  await wait(() => evaluate(pdf, 'Boolean(window.__TAURI_INTERNALS__)'))
  assert.equal(await errorCode(pdf, 'module_show_notification', { request: { title: 'x', message: 'x' } }), 'hostCapabilityNotDeclared')
  assert.equal(await errorCode(pdf, 'module_show_dialog', { request: { title: 'x', buttons: [{ id: 'ok', label: 'OK' }] } }), 'hostCapabilityNotDeclared')
  await invoke(main, 'stop_module', { moduleId: 'qing.pdf' })
  await invoke(main, 'update_settings', { update: { themeMode: 'dark', appearancePresetId: 'aurora-flow' } })
  const request = { title: '修改名称', labels: ['<b>这是纯文本</b>'], inputs: [{ id: 'name', label: '名称', value: '原名称', maxLength: 80 }], buttons: [{ id: 'cancel', label: '取消' }, { id: 'save', label: '确定', variant: 'primary' }] }
  await beginDialog(module, request)
  let dialog = await target(v => v.url?.includes('surface=module-dialog'))
  try { await wait(() => evaluate(dialog, 'Boolean(document.querySelector("[role=dialog]"))')) }
  catch (error) {
    console.error('Disposable dialog diagnosis', await evaluate(dialog, `({url:location.href,body:document.body.innerHTML,theme:document.documentElement.dataset.theme})`), await errorCode(dialog, 'get_module_dialog'), await evaluate(module, 'window.popupError ?? null'))
    throw error
  }
  assert.match(await evaluate(dialog, 'document.querySelector(".module-dialog-source").textContent'), /Qing Convert.*qing.convert/)
  assert.equal(await evaluate(dialog, 'document.querySelector(".module-dialog-text").textContent'), '<b>这是纯文本</b>')
  assert.equal(await evaluate(dialog, 'Boolean(document.querySelector(".module-dialog-text b"))'), false)
  const snapshot = await invoke(dialog, 'get_module_dialog')
  assert.equal(snapshot.theme, 'dark')
  assert.equal(await evaluate(dialog, 'document.documentElement.dataset.appearancePreset'), 'aurora-flow')
  await capture(dialog, 'dark.png')
  assert.equal(await errorCode(module, 'module_show_dialog', { request }), 'moduleDialogBusy')
  assert.equal(await errorCode(module, 'get_module_dialog'), 'moduleDialogUnauthorized')
  assert.equal(await errorCode(main, 'get_module_dialog'), 'moduleDialogUnauthorized')
  assert.equal(await errorCode(module, 'complete_module_dialog', { id: snapshot.id, result: null }), 'moduleDialogUnauthorized')
  assert.equal(await errorCode(dialog, 'complete_module_dialog', { id: snapshot.id, result: { buttonId: 'save', values: { name: 'x', extra: 'x' } } }), 'moduleUiResultInvalid')
  await evaluate(dialog, `const input=document.querySelector('input'); input.value='新名称'; input.dispatchEvent(new Event('input',{bubbles:true})); true`)
  await invoke(main, 'update_settings', { update: { themeMode: 'light', appearancePresetId: 'qing-default' } })
  await wait(() => evaluate(dialog, 'document.documentElement.dataset.theme === "light"'))
  assert.equal(await evaluate(dialog, 'document.querySelector("input").value'), '新名称')
  await capture(dialog, 'light.png')
  await evaluate(dialog, 'document.querySelector(".q-button.is-primary").click(); true')
  await wait(() => evaluate(module, 'window.popupDone === true'))
  assert.deepEqual(await evaluate(module, 'window.popupResult'), { buttonId: 'save', values: { name: '新名称' } })
  await wait(() => gone(dialog))

  await beginDialog(module, request)
  dialog = await target(v => v.url?.includes('surface=module-dialog'))
  await wait(() => evaluate(dialog, 'Boolean(document.querySelector(".q-modal-close"))'))
  await evaluate(dialog, 'document.querySelector(".q-modal-close").click(); true')
  await wait(() => evaluate(module, 'window.popupDone === true'))
  assert.equal(await evaluate(module, 'window.popupResult'), null)
  await wait(() => gone(dialog))

  await beginDialog(module, request)
  dialog = await target(v => v.url?.includes('surface=module-dialog'))
  await wait(() => evaluate(dialog, 'Boolean(document.querySelector(".q-modal-close"))'))
  await invoke(module, 'hide_module_window')
  await wait(() => evaluate(module, 'window.popupDone === true'))
  assert.equal(await evaluate(module, 'window.popupResult'), null)
  await wait(() => gone(dialog))
  assert.equal(await errorCode(module, 'module_show_dialog', { request }), 'moduleWindowUnauthorized')

  const receipt = await invoke(module, 'module_show_notification', { request: { title: '模块信息测试', message: '由隐藏但仍驻留的模块界面调用。' } })
  assert.match(receipt.id, /^module-popup-/)
  const popup = await target(v => v.url?.includes('surface=info-popup'))
  await wait(() => evaluate(popup, 'document.querySelector(".q-info-popup-title")?.textContent === "模块信息测试"'))
  assert.match(await evaluate(popup, 'document.querySelector(".q-info-popup-source").textContent'), /Qing Convert.*模块/)
  await capture(popup, 'notification.png')
  assert.equal(await errorCode(main, 'module_show_notification', { request: { title: 'x', message: 'x' } }), 'moduleWindowUnauthorized')
  assert.equal(await errorCode(module, 'module_show_notification', { request: { title: 'x', message: 'x', deviceName: 'trusted' } }), 'moduleUiInvalid')
  await invoke(main, 'open_module', { moduleId: 'qing.convert' })
  await beginDialog(module, request)
  dialog = await target(v => v.url?.includes('surface=module-dialog'))
  await wait(() => evaluate(dialog, 'Boolean(document.querySelector(".q-modal-close"))'))
  await invoke(main, 'stop_module', { moduleId: 'qing.convert' })
  await wait(() => gone(dialog))
  writeFileSync(resolve(artifacts, 'report.json'), JSON.stringify({ testProfile: profile, checks: ['manifest capability', 'host surface provenance and plain text', 'dialog returned values', 'live theme / skin / unsaved draft', 'forged completion denied', 'close / hide / unload cleanup', 'hidden resident notification'] }, null, 2))
  console.log(`Native module popup API passed. Screenshots: ${artifacts}`)
} finally { await stop(host); await stop(vite) }

async function beginDialog(module, request) {
  await evaluate(module, `window.popupDone=false;window.popupResult=undefined;window.__TAURI_INTERNALS__.invoke('module_show_dialog',{request:${JSON.stringify(request)}}).then(v=>{window.popupResult=v;window.popupDone=true},e=>{window.popupError=e;window.popupDone=true});true`)
}
async function wait(predicate, ms = 15000) {
  const until = Date.now() + ms
  while (Date.now() < until) { const value = await predicate().catch(() => false); if (value) return value; await pause(100) }
  throw Error('Module popup smoke timed out')
}
function list() { return fetch(`http://127.0.0.1:${port}/json/list`).then(r => r.json()) }
function target(predicate) { return wait(async () => (await list()).find(predicate)) }
async function gone(target) { return !(await list()).some(v => v.id === target.id) }
async function rpc(target, method, params) {
  const socket = new WebSocket(target.webSocketDebuggerUrl)
  await new Promise((done, reject) => { socket.addEventListener('open', done, { once: true }); socket.addEventListener('error', reject, { once: true }) })
  try {
    const id = ++nextId
    return await new Promise((done, reject) => {
      const timer = setTimeout(() => reject(Error(`CDP timed out: ${method}`)), 15000)
      socket.addEventListener('message', event => { const result = JSON.parse(event.data); if (result.id !== id) return; clearTimeout(timer); result.error ? reject(Error(result.error.message)) : done(result.result) })
      socket.send(JSON.stringify({ id, method, params }))
    })
  } finally { socket.close() }
}
async function evaluate(target, expression) {
  const result = await rpc(target, 'Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true })
  if (result.exceptionDetails) throw Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text)
  return result.result?.value
}
function invoke(target, command, args = {}) { return evaluate(target, `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)},${JSON.stringify(args)}).catch(e=>{throw Error(JSON.stringify(e))})`) }
function errorCode(target, command, args = {}) { return evaluate(target, `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)},${JSON.stringify(args)}).then(()=>'',e=>e.code)`) }
async function capture(target, name) {
  // A hidden WebView may defer its first animation frame until it is shown.
  // Wait for real paint readiness, not only the presence of dialog DOM nodes.
  await wait(() => evaluate(target, `(() => { const card=document.querySelector('.q-modal-card'); const layer=document.querySelector('.q-modal-layer'); return !card || (getComputedStyle(card).opacity === '1' && getComputedStyle(layer).opacity === '1'); })()`))
  await pause(250)
  console.log(name, await evaluate(target, `(() => { const card=document.querySelector('.q-modal-card') ?? document.querySelector('.q-info-popup'); const css=getComputedStyle(card); return {theme:document.documentElement.dataset.theme,background:css.background,opacity:css.opacity,visibility:document.visibilityState}; })()`))
  const result = await rpc(target, 'Page.captureScreenshot', { format: 'png' })
  writeFileSync(resolve(artifacts, name), Buffer.from(result.data, 'base64'))
}
async function stop(child) {
  if (!child || child.exitCode !== null) return
  const killer = spawn('taskkill.exe', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true })
  await new Promise(done => killer.once('exit', done))
}
