// Disposable profile and our own WebView only. Never touch the installed toolbox.
import { spawn } from 'node:child_process'
import { createServer } from 'node:net'
import { cpSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, dirname, resolve } from 'node:path'
import assert from 'node:assert/strict'
import { moduleSource } from './module-sources.mjs'

const root = resolve(import.meta.dirname, '..')
const executable = resolve(process.argv[2] ?? resolve(root, 'QingToolbox.Tauri/src-tauri/target/debug/qingtoolbox-tauri.exe'))
const profile = mkdtempSync(resolve(tmpdir(), 'qing-liveactivity-window-'))
const artifacts = resolve(root, 'artifacts/ui-check/liveactivity')
mkdirSync(artifacts, { recursive: true })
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
  for (const name of ['local', 'roaming']) mkdirSync(resolve(profile, name), { recursive: true })
  if (process.argv.includes('--from-source')) {
    // Test freshly built source without replacing a running user's Dev module.
    const source = moduleSource('liveactivity')
    const isolated = resolve(profile, 'local/QingToolbox.Dev/Modules/qing.liveactivity')
    mkdirSync(resolve(isolated, 'bin'), { recursive: true })
    for (const name of ['module.json', 'icon.svg', 'i18n']) cpSync(resolve(source, name), resolve(isolated, name), { recursive: true })
    cpSync(resolve(source, 'target/release/qing-liveactivity-module.exe'), resolve(isolated, 'bin/qing-liveactivity-module.exe'))
    cpSync(resolve(source, 'ui-src/dist'), resolve(isolated, 'ui'), { recursive: true })
  }
  host = spawn(executable, [], { cwd: resolve(root, 'QingToolbox.Tauri/src-tauri'), stdio: 'ignore', windowsHide: true, env: {
    ...process.env, LOCALAPPDATA: resolve(profile, 'local'), APPDATA: resolve(profile, 'roaming'),
    WEBVIEW2_USER_DATA_FOLDER: resolve(profile, 'webview'), WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    QING_TAURI_DISABLE_SINGLE_INSTANCE: '1', QING_TAURI_DISABLE_AUTOSTART_SYNC: '1', QING_TAURI_STARTUP_PRESENTATION: 'main',
  } })
  const main = await target(v => v.type === 'page' && !v.url?.includes('surface=') && !v.url?.includes('qmod.localhost'))
  await wait(() => evaluate(main, 'Boolean(window.__TAURI_INTERNALS__)'))
  await invoke(main, 'list_modules')
  await invoke(main, 'start_module', { moduleId: 'qing.liveactivity' })
  await wait(() => invoke(main, 'get_module_runtime', { moduleId: 'qing.liveactivity' }).then(v => v.state === 'loaded'))
  await invoke(main, 'open_module', { moduleId: 'qing.liveactivity' })
  const page = await target(v => v.url?.includes('/qing.liveactivity/'))
  await wait(() => evaluate(page, 'Boolean(document.querySelector(".shell .grid"))'))
  assert.equal(await evaluate(page, 'getComputedStyle(document.querySelector(".card-preview")).position'), 'static', 'Preview must never float over later settings')
  assert.equal(await evaluate(page, 'Boolean(document.querySelector(".data-position"))'), false, 'Retired external-data presets must not be rendered')
  assert.equal(await evaluate(page, 'document.querySelector(".card-providers").textContent.includes("Codex 数据位置")'), false)
  const moduleInvoke = (method, payload = {}) => invoke(page, 'invoke_module_window', { method, payload })
  assert.equal((await moduleInvoke('getState')).active, false)
  assert.match(await evaluate(page, 'document.body.textContent'), /未启用/)
  await invoke(main, 'set_module_active', { moduleId: 'qing.liveactivity', active: true })
  await moduleInvoke('setSettings', { enabled: true, fullscreenPolicy: 'always' })
  await wait(() => evaluate(page, 'document.querySelector(".mock-actions button")?.disabled === false'))
  await wait(() => moduleInvoke('getState').then(v => v.overlay.visible && v.counts.activities === 0 && Boolean(v.island.ambient?.clock)))
  await moduleInvoke('timerCommand', {kind:'stopwatch',action:'start'})
  await moduleInvoke('setSettings', {countdownSeconds:2})
  await moduleInvoke('timerCommand', {kind:'countdown',action:'start'})
  await invoke(page, 'hide_module_window')
  // Timers never write into the capsule; they only fill placeholders.
  await wait(() => moduleInvoke('getState').then(v => v.timers.countdown.finished && v.timers.stopwatch.seconds >= 2 && v.templateValues['countdown.state'] === '已结束' && !v.island.ambient.text.includes('倒计时')))
  const timerText = (await moduleInvoke('getState')).settings.customText
  await moduleInvoke('setSettings', { customText: '{countdown.state} · {stopwatch}' })
  await wait(() => moduleInvoke('getState').then(v => /^已结束 · \d{2}:\d{2}:\d{2}$/.test(v.island.ambient.text)))
  await moduleInvoke('setSettings', { customText: timerText })
  await invoke(main, 'open_module', {moduleId:'qing.liveactivity'})
  await moduleInvoke('timerCommand', {kind:'stopwatch',action:'pause'})
  const pausedTime = (await moduleInvoke('getState')).timers.stopwatch.seconds
  await pause(1200)
  assert.equal((await moduleInvoke('getState')).timers.stopwatch.seconds, pausedTime)
  await wait(() => evaluate(page, 'document.querySelector(".timer-tile.finished") !== null'))
  await captureElement(page, '.card-timers', 'stopwatch-countdown.png')
  await moduleInvoke('setSettings', {clickThrough:true})
  await wait(() => moduleInvoke('getState').then(v => v.overlay.visible && v.overlay.clickThrough))
  await moduleInvoke('hideTemporarily')
  await wait(() => moduleInvoke('getState').then(v => !v.overlay.visible && v.hiddenSeconds > 0))
  await moduleInvoke('restoreIsland')
  await wait(() => moduleInvoke('getState').then(v => v.overlay.visible && v.hiddenSeconds === 0 && v.overlay.clickThrough))
  await moduleInvoke('setSettings', {clickThrough:false})
  await wait(() => moduleInvoke('getState').then(v => !v.overlay.clickThrough))
  await moduleInvoke('timerCommand', {kind:'stopwatch',action:'reset'})
  await moduleInvoke('timerCommand', {kind:'countdown',action:'reset'})
  await moduleInvoke('setSettings', {countdownSeconds:300})
  await wait(() => evaluate(page, 'Array.from(document.querySelectorAll(".timer-status")).every(el => el.textContent === "未开始")'))
  await verifyQuietPolling(page)
  const originalTextSettings = (await moduleInvoke('getState')).settings
  assert.equal(originalTextSettings.version, 4)
  assert.equal(originalTextSettings.peekText, '{date}')
  assert.equal(originalTextSettings.expandedText, '{date}\n{time}')
  await evaluate(page, `Array.from(document.querySelectorAll('.text-modes button')).find(el => el.textContent.trim() === '悬停').click()`)
  await wait(() => evaluate(page, 'document.querySelector("#peek-text")?.value === "{date}"'))
  await captureElement(page, '.card-content', 'editable-hover-default.png')
  await evaluate(page, `Array.from(document.querySelectorAll('.text-modes button')).find(el => el.textContent.trim() === '展开').click()`)
  await wait(() => evaluate(page, 'document.querySelector("#expanded-text")?.value === "{date}\\n{time}"'))
  await captureElement(page, '.card-content', 'editable-expanded-default.png')
  await moduleInvoke('setSettings', {peekText:'', expandedText:''})
  await wait(() => moduleInvoke('getState').then(v => v.settings.peekText === '' && v.settings.expandedText === '' && v.island.ambient.peekText === null && v.island.ambient.expandedText === null))
  await wait(() => evaluate(page, 'document.querySelector("#expanded-text")?.value === "" && !document.querySelector(".card-preview .expanded-caption") && !document.querySelector(".card-preview .island-row")'))
  await captureElement(page, '.card-preview', 'cleared-expanded-template.png')
  await evaluate(page, `Array.from(document.querySelectorAll('.text-modes button')).find(el => el.textContent.trim() === '悬停').click()`)
  await wait(() => evaluate(page, 'document.querySelector("#peek-text")?.value === "" && !document.querySelector(".card-preview .island-row")'))
  await captureElement(page, '.card-preview', 'cleared-hover-template.png')
  await moduleInvoke('setSettings', {peekText:originalTextSettings.peekText, expandedText:originalTextSettings.expandedText})
  await moduleInvoke('setSettings', {showCodexData:false})
  await evaluate(page, `Array.from(document.querySelectorAll('.text-modes button')).find(el => el.textContent.trim() === '悬停').click()`)
  await wait(() => evaluate(page, '!document.querySelector("#peek-text").disabled'))
  await evaluate(page, `(() => { const input=document.querySelector('#peek-text'); input.value='悬停 {time} · {codex.remaining|未接入}'; input.dispatchEvent(new Event('input',{bubbles:true})); return true })()`)
  await wait(() => evaluate(page, '!document.querySelector(".custom-text-field .text-editor button").disabled'))
  await evaluate(page, 'document.querySelector(".custom-text-field .text-editor button").click()')
  await wait(() => moduleInvoke('getState').then(v => /^悬停 \d{2}:\d{2} · 未接入$/.test(v.island.ambient.peekText)))
  await wait(() => evaluate(page, '/^悬停 \\d{2}:\\d{2} · 未接入$/.test(document.querySelector(".card-preview .island-row").textContent)'))
  await evaluate(page, `Array.from(document.querySelectorAll('.text-modes button')).find(el => el.textContent.trim() === '展开').click()`)
  await wait(() => evaluate(page, '!document.querySelector("#expanded-text").disabled'))
  await evaluate(page, `(() => { const input=document.querySelector('#expanded-text'); input.value='展开 {date}\\n剩余 {codex.remaining|暂无额度}'; input.dispatchEvent(new Event('input',{bubbles:true})); return true })()`)
  await wait(() => evaluate(page, '!document.querySelector(".custom-text-field .text-editor button").disabled'))
  await evaluate(page, 'document.querySelector(".custom-text-field .text-editor button").click()')
  await wait(() => moduleInvoke('getState').then(v => v.settings.expandedText.includes('\n') && v.island.ambient.expandedText.endsWith('\n剩余 暂无额度')))
  await wait(() => evaluate(page, 'document.querySelector(".expanded-caption")?.textContent.includes("剩余 暂无额度")'))
  await captureElement(page, '.card-content', 'state-text-controls.png')
  await captureElement(page, '.card-preview', 'expanded-text-preview.png')
  await evaluate(page, `(() => { const input=document.querySelector('#expanded-text'); input.value='未保存的展开草稿'; input.dispatchEvent(new Event('input',{bubbles:true})); document.activeElement?.blur(); return true })()`)
  await pause(1800)
  assert.equal(await evaluate(page, 'document.querySelector("#expanded-text").value'), '未保存的展开草稿')
  await moduleInvoke('setSettings', {peekText:originalTextSettings.peekText, expandedText:originalTextSettings.expandedText, showCodexData:originalTextSettings.showCodexData})
  await evaluate(page, `Array.from(document.querySelectorAll('.text-modes button')).find(el => el.textContent.trim() === '常驻').click()`)
  await captureElement(page, '.card-gallery', 'material-styles.png')
  await evaluate(page, `Array.from(document.querySelectorAll('.anchor-grid button')).find(button => button.textContent.trim() === '右下').click()`)
  await wait(() => moduleInvoke('getState').then(v => v.settings.anchor === 'bottomRight'))
  for (const [id, value] of [['offset-x', '-48'], ['offset-y', '-32'], ['compact-width', '320'], ['island-scale', '1.2']]) {
    await wait(() => evaluate(page, `!document.querySelector('#${id}').disabled`))
    await evaluate(page, `(() => { const input = document.querySelector('#${id}'); input.value = ${JSON.stringify(value)}; input.dispatchEvent(new Event('input', {bubbles:true})); input.dispatchEvent(new Event('change', {bubbles:true})); return true })()`)
  }
  await wait(() => moduleInvoke('getState').then(v => v.settings.compactWidth === 320 && v.settings.offsetX === -48 && v.settings.offsetY === -32 && v.settings.scale === 1.2))
  await evaluate(page, `Array.from(document.querySelectorAll('.preview-states button')).find(button => button.textContent.trim() === '展开').click()`)
  await wait(() => evaluate(page, 'document.querySelector(".card-preview .stage").dataset.anchor === "bottomRight" && Boolean(document.querySelector(".card-preview .expanded-caption"))'))
  await captureElement(page, '.card-preview', 'position-size-preview.png')
  await captureElement(page, '.card-position', 'position-controls.png')
  await moduleInvoke('setSettings', { anchor:'topCenter', offsetX:0, offsetY:0, compactWidth:232, scale:1 })
  await wait(() => evaluate(page, 'document.querySelector("#compact-width").value === "232"'))
  if (process.argv.includes('--check-codex')) {
    // No connection command: an external Codex process must trigger acquisition.
    assert.equal((await moduleInvoke('getState')).codexProgram.running, true)
    await wait(() => moduleInvoke('getState').then(v => Boolean(v.codexAccount?.limits && v.codexAccount?.updatedAtMs)), 45000)
    await wait(() => evaluate(page, 'document.querySelectorAll(".quota-window").length > 0 && /剩余/.test(document.querySelector(".codex-quota").textContent) && !/数据刷新 —/.test(document.querySelector(".codex-quota").textContent)'))
    await wait(() => moduleInvoke('getState').then(v => v.island.account === null && v.island.accountHeader === null && v.counts.activities === 0))
    await evaluate(page, `Array.from(document.querySelectorAll('.preview-states button')).find(button => button.textContent.trim() === '胶囊').click()`)
    await wait(() => evaluate(page, '!document.querySelector(".card-preview .island-account-header") && !document.querySelector(".card-preview .island-account") && !document.querySelector(".card-preview .island-stack")'))
    await captureElement(page, '.card-preview .stage', 'clock-without-quota-presets.png')
    await captureElement(page, '.provider:has(.codex-quota)', 'codex-quota.png')
    await moduleInvoke('setSettings', { codexDataPosition:'expanded' })
    const ignoredPreset = await moduleInvoke('getState')
    assert.equal(ignoredPreset.island.account, null)
    assert.equal(ignoredPreset.island.accountHeader, null)
    assert.equal('codexDataPosition' in ignoredPreset.settings, false)
    await moduleInvoke('setSettings', { customText:'额度 {codex.remaining|暂无额度}', peekText:'悬停 {codex.remaining|未知}', expandedText:'展开 {codex.remaining|未知}' })
    await wait(() => moduleInvoke('getState').then(v => /^额度 \d+%$/.test(v.island.ambient.text) && v.island.account === null && v.island.accountHeader === null))
    await wait(() => moduleInvoke('getState').then(v => /^悬停 \d+%$/.test(v.island.ambient.peekText) && /^展开 \d+%$/.test(v.island.ambient.expandedText)))
    await captureElement(page, '.card-preview .stage', 'quota-text-only.png')
    await moduleInvoke('setSettings', { showCodexData:false })
    await wait(() => moduleInvoke('getState').then(v => v.codexAccount.limits !== null && v.island.account === null && v.island.ambient.text === '额度 暂无额度' && v.island.ambient.peekText === '悬停 未知' && v.island.ambient.expandedText === '展开 未知' && v.providers.find(p => p.kind === 'codex').health === 'connected'))
    await wait(() => evaluate(page, '!document.querySelector(".card-preview .island-account-header")'))
    await moduleInvoke('setSettings', { customText:'{codex.remaining}', placeholderFallback:'休息中' })
    await wait(() => moduleInvoke('getState').then(v => v.island.ambient.text === '休息中'))
    await wait(() => evaluate(page, 'document.querySelector("#custom-text").value === "{codex.remaining}"'))
    await evaluate(page, `Array.from(document.querySelectorAll('.placeholder-chips button')).find(button => button.textContent.trim() === '最近读取时间').click()`)
    await wait(() => evaluate(page, 'document.querySelector("#custom-text").value.includes("{codex.updated}")'))
    await captureElement(page, '.card-content', 'text-placeholders.png')
    await captureElement(page, '.card-providers', 'automatic-data-controls.png')
  }
  await moduleInvoke('setSettings', {peekText:'', expandedText:''})
  await evaluate(page, `(() => { const input = document.querySelector('#custom-text'); input.value = '<b>专注</b>'; input.dispatchEvent(new Event('input', {bubbles:true})); input.dispatchEvent(new KeyboardEvent('keydown', {key:'Enter',bubbles:true})); return true })()`)
  await wait(() => moduleInvoke('getState').then(v => v.settings.customText === '<b>专注</b>'))
  await wait(() => evaluate(page, 'document.querySelector(".pill-text")?.textContent === "<b>专注</b>" && !document.querySelector(".island b")'))
  await evaluate(page, 'document.querySelector(".clock-options label:nth-child(2) input").click()')
  await wait(() => moduleInvoke('getState').then(v => v.settings.showSeconds && /^\d{2}:\d{2}:\d{2}$/.test(v.island.ambient.clock)))
  for (const label of ['实色', '半透明', '磨砂玻璃', '液态玻璃', '果冻']) {
    await wait(() => evaluate(page, 'document.querySelector("#custom-text")?.disabled === false'))
    await evaluate(page, `Array.from(document.querySelectorAll('.segmented button')).find(button => button.textContent.trim() === ${JSON.stringify(label)}).click()`)
    const expected = { '实色': 'solid', '半透明': 'translucent', '磨砂玻璃': 'frosted', '液态玻璃': 'liquid', '果冻': 'jelly' }[label]
    await wait(() => moduleInvoke('getState').then(v => v.settings.surfaceStyle === expected && v.overlay.visible))
  }
  await wait(() => evaluate(page, 'document.querySelector("#color-r")?.disabled === false'))
  await evaluate(page, `(() => { const input = document.querySelector('#color-r'); input.value = '245'; input.dispatchEvent(new Event('input', {bubbles:true})); input.dispatchEvent(new Event('change', {bubbles:true})); return true })()`)
  await wait(() => moduleInvoke('getState').then(v => v.settings.backgroundColor.r === 245))
  await moduleInvoke('setSettings', { backgroundColor: { r: 240, g: 232, b: 215 }, backgroundOpacity: 0.95 })
  await wait(() => evaluate(page, 'document.querySelector("#color-g")?.value === "232"'))
  await wait(() => evaluate(page, 'document.querySelector("#custom-text")?.disabled === false'))
  await evaluate(page, `Array.from(document.querySelectorAll('.field-heading button')).find(button => button.textContent.trim() === '推荐强度').click()`)
  await wait(() => moduleInvoke('getState').then(v => v.settings.backgroundOpacity === 0.6))
  assert.match(await evaluate(page, 'getComputedStyle(document.querySelector(".island-bar")).color'), /20, 32, 48/)
  await capture(page, 'settings-rgb-light.png')
  await moduleInvoke('setSettings', { backgroundColor: { r: 21, g: 26, b: 37 } })
  await moduleInvoke('setSettings', { showSeconds: false, customText: '专注当下' })
  await wait(() => evaluate(page, 'document.querySelector("#custom-text")?.value === "专注当下" && !document.querySelector(".clock-options label:nth-child(2) input")?.checked'))
  await moduleInvoke('emitMockActivity', { scenario: 'waiting' })
  await wait(() => moduleInvoke('getState').then(v => v.overlay.visible && v.overlay.renderCount > 0))
  await invoke(main, 'update_settings', { update: { themeMode: 'light', appearancePresetId: 'qing-default' } })
  await wait(() => evaluate(page, 'document.documentElement.dataset.theme === "light"'))
  await capture(page, 'settings-light.png')
  for (const appearancePresetId of ['qing-default', 'neon-circuit', 'greenline', 'aurora-flow', 'qing-nova']) {
    await invoke(main, 'update_settings', { update: { themeMode: 'dark', appearancePresetId } })
    await wait(() => evaluate(page, `document.documentElement.dataset.theme === 'dark' && document.documentElement.dataset.appearancePreset === ${JSON.stringify(appearancePresetId)}`))
  }
  await invoke(main, 'update_settings', { update: { themeMode: 'dark', appearancePresetId: 'qing-default' } })
  await wait(() => evaluate(page, 'document.documentElement.dataset.theme === "dark" && document.documentElement.dataset.appearancePreset === "qing-default"'))
  await capture(page, 'settings-dark.png')
  // CDP emulation belongs to its session; keep this connection open through
  // both the assertion and screenshot or the override is silently reset.
  const session = await connect(page)
  try {
    await session.call('Emulation.setDeviceMetricsOverride', { width: 480, height: 780, deviceScaleFactor: 1, mobile: false })
    await pause(300)
    const metrics = await session.call('Runtime.evaluate', { expression: '({width:innerWidth,scroll:document.documentElement.scrollWidth})', returnByValue: true })
    assert.equal(metrics.result.value.width, 480)
    assert.equal(metrics.result.value.scroll <= 480, true)
    const screenshot = await session.call('Page.captureScreenshot', { format: 'png' })
    writeFileSync(resolve(artifacts, 'settings-narrow.png'), Buffer.from(screenshot.data, 'base64'))
    await session.call('Emulation.clearDeviceMetricsOverride', {})
  } finally { session.close() }
  const resident = await invoke(main, 'get_module_runtime', { moduleId: 'qing.liveactivity' })
  await invoke(page, 'hide_module_window')
  assert.equal((await moduleInvoke('getState')).active, true)
  assert.equal((await invoke(main, 'get_module_runtime', { moduleId: 'qing.liveactivity' })).generation, resident.generation)
  await wait(() => moduleInvoke('getState').then(v => v.overlay.visible))
  await invoke(main, 'open_module', { moduleId: 'qing.liveactivity' })
  await invoke(main, 'set_module_active', { moduleId: 'qing.liveactivity', active: false })
  await wait(() => moduleInvoke('getState').then(v => !v.active && !v.overlay.visible))
  const disabled = await invoke(main, 'get_module_runtime', { moduleId: 'qing.liveactivity' })
  assert.equal(disabled.state, 'deactivated')
  assert.equal(disabled.generation, resident.generation)
  assert.ok(disabled.generation > 0)
  await moduleInvoke('previewIsland', { scenario: 'progress' })
  assert.equal((await moduleInvoke('getState')).counts.activities, 0)
  await wait(() => moduleInvoke('getState').then(v => v.overlay.visible))
  await moduleInvoke('dismissPreview')
  await invoke(page, 'hide_module_window')
  const hidden = await invoke(main, 'get_module_runtime', { moduleId: 'qing.liveactivity' })
  assert.equal(hidden.state, 'deactivated')
  assert.equal(hidden.generation, resident.generation)
  assert.ok(hidden.generation > 0)
  await invoke(main, 'set_module_active', { moduleId: 'qing.liveactivity', active: true })
  await invoke(main, 'open_module', { moduleId: 'qing.liveactivity' })
  await moduleInvoke('emitMockActivity', { scenario: 'working' })
  await wait(() => moduleInvoke('getState').then(v => v.overlay.visible))
  await invoke(main, 'stop_module', { moduleId: 'qing.liveactivity' })
  console.log('Live Activity native host UI probe passed: silent polling, uninterrupted slider drag, editable drafts, RGB inputs, clock, 5 materials, position/size settings, lifecycle, preview, 5 skins, light/dark, 480px layout.')
} finally {
  await stop(host)
  await stop(vite)
  // Delete only the exact isolated profile created by this probe.
  const resolvedProfile = realpathSync(profile)
  assert.equal(dirname(resolvedProfile), realpathSync(tmpdir()))
  assert.ok(basename(resolvedProfile).startsWith('qing-liveactivity-window-'))
  try { rmSync(resolvedProfile, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 }) }
  catch { console.warn(`Temporary WebView profile is still locked; left at ${resolvedProfile}`) }
}

async function verifyQuietPolling(page) {
  // Observe the isolated WebView's real DOM. Tauri's invoke entry is read-only;
  // do not weaken it just to insert a test hook.
  await evaluate(page, `(() => {
    const test = window.__quietPolling = { disables:0 }
    test.observer = new MutationObserver(records => { test.disables += records.filter(record => record.attributeName === 'disabled').length })
    test.observer.observe(document.querySelector('.grid'), { subtree:true, attributes:true, attributeFilter:['disabled'] })
    document.activeElement?.blur()
    return true
  })()`)
  const moduleInvoke = (method, payload = {}) => invoke(page, 'invoke_module_window', { method, payload })
  const uptime = () => evaluate(page, 'Number(document.querySelector(".footer").textContent.match(/已运行\\s+(\\d+)/)[1])')
  try {
    const before = await uptime()
    await pause(3500)
    assert.ok(await uptime() >= before + 2, 'Background polling did not refresh the displayed state')
    assert.equal(await evaluate(page, '__quietPolling.disables'), 0, 'Background reads briefly disabled the form')

    await evaluate(page, `(() => { const input = document.querySelector('#background-opacity'); input.scrollIntoView({block:'center'}); const r = input.getBoundingClientRect(); return true })()`)
    const rect = await evaluate(page, `(() => { const r = document.querySelector('#background-opacity').getBoundingClientRect(); return { x:r.x, y:r.y, width:r.width, height:r.height } })()`)
    const session = await connect(page)
    try {
      const y = rect.y + rect.height / 2
      await session.call('Input.dispatchMouseEvent', { type:'mousePressed', x:rect.x + rect.width * 0.25, y, button:'left', clickCount:1, buttons:1 })
      await session.call('Input.dispatchMouseEvent', { type:'mouseMoved', x:rect.x + rect.width * 0.75, y, button:'left', buttons:1 })
      const during = await evaluate(page, 'document.querySelector("#background-opacity").value')
      await pause(1900)
      assert.equal(await evaluate(page, 'document.querySelector("#background-opacity").value'), during, 'Poll interrupted a held slider')
      assert.equal(await evaluate(page, 'document.querySelector("#background-opacity").disabled'), false)
      await session.call('Input.dispatchMouseEvent', { type:'mouseReleased', x:rect.x + rect.width * 0.75, y, button:'left', clickCount:1, buttons:0 })
      await wait(() => moduleInvoke('getState').then(v => Math.round(v.settings.backgroundOpacity * 100) === Number(during)))
    } finally { session.close() }

    await wait(() => evaluate(page, '!document.querySelector("#custom-text").disabled'))
    await evaluate(page, `(() => { const input = document.querySelector('#custom-text'); input.focus(); input.value = '尚未保存的草稿'; input.dispatchEvent(new Event('input', {bubbles:true})); return true })()`)
    await pause(1800)
    assert.deepEqual(await evaluate(page, '({value:document.querySelector("#custom-text").value,focused:document.activeElement.id,disabled:document.querySelector("#custom-text").disabled})'), { value:'尚未保存的草稿', focused:'custom-text', disabled:false })
    await evaluate(page, 'document.activeElement.blur(); true')
    const resumed = await uptime()
    await wait(async () => await uptime() > resumed)
  } finally {
    await evaluate(page, `(() => { window.__quietPolling.observer.disconnect(); document.activeElement?.blur(); return true })()`)
  }
}

async function wait(predicate, ms = 20000) {
  const end = Date.now() + ms
  while (Date.now() < end) { const result = await predicate().catch(() => false); if (result) return result; await pause(100) }
  throw Error('Live Activity window probe timed out')
}
function target(predicate) { return wait(async () => (await fetch(`http://127.0.0.1:${port}/json/list`).then(r => r.json())).find(predicate)) }
async function rpc(target, method, params) {
  const session = await connect(target)
  try { return await session.call(method, params) }
  finally { session.close() }
}
async function connect(target) {
  const socket = new WebSocket(target.webSocketDebuggerUrl)
  await new Promise((done, reject) => { socket.addEventListener('open', done, { once: true }); socket.addEventListener('error', reject, { once: true }) })
  return {
    close: () => socket.close(),
    call: (method, params) => new Promise((done, reject) => {
      const id = ++nextId
      const timer = setTimeout(() => reject(Error(`CDP timed out: ${method}`)), 15000)
      const handler = event => {
        const message = JSON.parse(event.data)
        if (message.id !== id) return
        clearTimeout(timer)
        socket.removeEventListener('message', handler)
        message.error ? reject(Error(message.error.message)) : done(message.result)
      }
      socket.addEventListener('message', handler)
      socket.send(JSON.stringify({ id, method, params }))
    }),
  }
}
async function evaluate(target, expression) {
  const result = await rpc(target, 'Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true })
  if (result.exceptionDetails) throw Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text)
  return result.result?.value
}
function invoke(target, command, args = {}) { return evaluate(target, `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)},${JSON.stringify(args)}).catch(e => { throw Error(JSON.stringify(e)) })`) }
async function capture(target, name) {
  await pause(300)
  const value = await rpc(target, 'Page.captureScreenshot', { format: 'png' })
  writeFileSync(resolve(artifacts, name), Buffer.from(value.data, 'base64'))
}
async function captureElement(target, selector, name) {
  await evaluate(target, `document.querySelector(${JSON.stringify(selector)}).scrollIntoView({block:'center'})`)
  await pause(350)
  const clip = await evaluate(target, `(() => { const r = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect(); return { x:r.x+scrollX, y:r.y+scrollY, width:r.width, height:r.height, scale:1 } })()`)
  const value = await rpc(target, 'Page.captureScreenshot', { format:'png', clip, captureBeyondViewport:true })
  writeFileSync(resolve(artifacts, name), Buffer.from(value.data, 'base64'))
}
async function stop(child) {
  if (!child || child.exitCode !== null) return
  const killer = spawn('taskkill.exe', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true })
  await new Promise(done => killer.once('exit', done))
}
