/*
 * Module-local strings. The shell reports its locale through `qing.host()`, so the page can
 * open in either language without shipping two copies of the markup.
 */
(function (root) {
  'use strict';

  const STRINGS = {
    'zh-CN': {
      appTitle: '象棋',
      appSubtitle: '人机对局',
      bootFailed: '模块启动失败',
      boardFailed: '棋盘未能布局',
      turnRed: '轮到红方',
      turnBlack: '黑方思考中',
      thinking: '思考中…',
      checkTag: '将军',
      overCheckmateRed: '红方胜',
      overCheckmateBlack: '黑方胜',
      overStalemate: '无子可动，负',
      overDraw: '六十回合无吃子，和局',
      level: '难度',
      levelEasy: '入门',
      levelNormal: '进阶',
      levelHard: '高手',
      btnNew: '新局',
      btnUndo: '悔棋',
      btnHint: '提示',
      btnAssist: 'AI 代走',
      btnTakeover: 'AI 接手',
      btnLevel: '难度',
      btnCopy: '复制棋谱',
      copied: '棋谱已复制',
      takeoverOn: '接手·开',
      paceSlow: '慢',
      paceNormal: '中',
      paceFast: '快',
      btnPace: '演棋',
      noMoves: '红方先行，点棋子走棋',
      lastMove: '着法',
      assisted: '本局用过 AI 协助，不计入战绩',
      record: '战绩',
      recordValue: '{w}胜 {l}负 {d}和',
      confirmNew: '开始新的一局？当前进度会丢失。',
      hintReady: '推荐走法已标在棋盘上',
      hintNone: '没有可以提示的走法',
      takeoverPaused: 'AI 已停止接手',
      takeoverRunning: 'AI 正在替你下棋',
      waitYourTurn: '等对手走完这一手',
      engineFailed: '引擎没有响应，请再试一次',
      tooLong: '对局过长，AI 已停下',
      undoNothing: '没有可以悔的棋',
      youWin: '你赢了',
      youLose: '你输了',
      draw: '和局'
    },
    'en-US': {
      appTitle: 'Xiangqi',
      appSubtitle: 'Human vs computer',
      bootFailed: 'This module failed to start',
      boardFailed: 'Board could not be laid out',
      turnRed: 'Red to move',
      turnBlack: 'Black is thinking',
      thinking: 'Thinking…',
      checkTag: 'Check',
      overCheckmateRed: 'Red wins',
      overCheckmateBlack: 'Black wins',
      overStalemate: 'No legal moves — loss',
      overDraw: 'Sixty moves without a capture — draw',
      level: 'Level',
      levelEasy: 'Easy',
      levelNormal: 'Normal',
      levelHard: 'Hard',
      btnNew: 'New game',
      btnUndo: 'Undo',
      btnHint: 'Hint',
      btnAssist: 'AI move',
      btnTakeover: 'AI plays',
      btnLevel: 'Level',
      btnCopy: 'Copy record',
      copied: 'Record copied',
      takeoverOn: 'AI·on',
      paceSlow: 'Slow',
      paceNormal: 'Mid',
      paceFast: 'Fast',
      btnPace: 'Pace',
      noMoves: 'Red moves first — tap a piece',
      lastMove: 'Moves',
      assisted: 'AI helped in this game — not counted',
      record: 'Record',
      recordValue: '{w}W {l}L {d}D',
      confirmNew: 'Start a new game? The current one will be lost.',
      hintReady: 'The suggestion is marked on the board',
      hintNone: 'No move to suggest',
      takeoverPaused: 'AI stopped',
      takeoverRunning: 'AI is playing your side',
      waitYourTurn: 'Let the opponent finish this move',
      engineFailed: 'The engine did not answer — try again',
      tooLong: 'Game too long — the AI stopped',
      undoNothing: 'Nothing to undo',
      youWin: 'You win',
      youLose: 'You lose',
      draw: 'Draw'
    }
  };

  let locale = 'zh-CN';

  function normalize(tag) {
    const text = String(tag || '').toLowerCase();
    if (text.indexOf('zh') === 0) return 'zh-CN';
    if (text.indexOf('en') === 0) return 'en-US';
    return 'zh-CN';
  }

  function setLocale(tag) {
    locale = normalize(tag);
    return locale;
  }

  function getLocale() {
    return locale;
  }

  function t(key, vars) {
    const table = STRINGS[locale] || STRINGS['zh-CN'];
    let text = table[key];
    if (text === undefined) text = STRINGS['zh-CN'][key];
    if (text === undefined) return key;
    if (vars) {
      Object.keys(vars).forEach((name) => {
        text = text.split('{' + name + '}').join(String(vars[name]));
      });
    }
    return text;
  }

  /** Apply every `data-i18n` node in the document at once. */
  function apply(root) {
    const scope = root || document;
    const nodes = scope.querySelectorAll('[data-i18n]');
    for (let i = 0; i < nodes.length; i++) {
      const key = nodes[i].getAttribute('data-i18n');
      if (key) nodes[i].textContent = t(key);
    }
    if (scope.documentElement) scope.documentElement.setAttribute('lang', locale);
  }

  const api = { t, setLocale, getLocale, apply, STRINGS };
  if (typeof module === 'object' && module.exports) module.exports = api;
  root.XiangqiI18n = api;
})(typeof self !== 'undefined' ? self : this);
