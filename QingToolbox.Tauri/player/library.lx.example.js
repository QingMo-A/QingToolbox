/**
 * @name 青影 · 我的录音
 * @version 1.0
 * @description 从个人站点播放以曲目 ID 命名的 WAV 文件
 */
const { EVENT_NAMES, on, send } = globalThis.lx
on(EVENT_NAMES.request, async ({ source, action, info }) => {
  if (source !== 'local' || action !== 'musicUrl') throw Error('Unsupported')
  return '/' + encodeURIComponent(info.musicInfo.songId) + '.wav'
})
send(EVENT_NAMES.inited, {
  sources: { local: { type: 'music', actions: ['musicUrl'], qualitys: [] } }
})
