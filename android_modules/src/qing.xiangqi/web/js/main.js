/*
 * App shell: owns the game state, drives the engine, and keeps the board in sync.
 *
 * Two AI modes share one scheduler:
 *   - the opponent always answers for black;
 *   - "AI 接手" additionally lets the engine play red, so the two sides play each other.
 *
 * Every AI step is gated by `app.generation`. Bumping it means "whatever is in flight is
 * stale" — that is how 悔棋, 新局, 停止接手 and a backgrounded page cancel work without any
 * privileged interruption of the search itself.
 */
(function () {
  'use strict';

  const R = window.XiangqiRules;
  const E = window.XiangqiEngine;
  const N = window.XiangqiNotation;
  const I = window.XiangqiI18n;
  const S = window.XiangqiStore;

  const LEVELS = ['easy', 'normal', 'hard'];
  const LEVEL_KEYS = { easy: 'levelEasy', normal: 'levelNormal', hard: 'levelHard' };
  const PACE_MS = { slow: 1200, normal: 700, fast: 300 };
  const PACE_ORDER = ['slow', 'normal', 'fast'];
  const MOVE_ANIM_MS = 130;
  const MAX_PLIES = 300;

  const saved = S.load();

  const app = {
    pos: R.initialPosition(),
    history: [],
    level: LEVELS.indexOf(saved.settings.level) >= 0 ? saved.settings.level : 'normal',
    pace: PACE_ORDER.indexOf(saved.settings.pace) >= 0 ? saved.settings.pace : 'normal',
    records: saved.records,
    assisted: false,
    over: false,
    winner: -1,
    reason: '',
    recorded: false,
    selection: -1,
    busy: false,
    animating: false,
    aiTakeover: false,
    aiTurnSide: -1,
    aiRunning: false,
    paused: false,
    generation: 0
  };

  let board = null;

  /* ------------------------------------------------------------------ helpers */

  function locale() {
    return I.getLocale();
  }

  function sleep(ms) {
    return new Promise((resolve) => setTimeout(resolve, ms));
  }

  function el(id) {
    return document.getElementById(id);
  }

  function legalMoveSet(pos) {
    const set = new Set();
    const moves = R.legalMoves(pos);
    for (let i = 0; i < moves.length; i++) set.add(moves[i]);
    return set;
  }

  function targetsFrom(square) {
    const out = [];
    const moves = R.legalMoves(app.pos);
    for (let i = 0; i < moves.length; i++) {
      if ((moves[i] & 127) === square) out.push(moves[i] >> 7);
    }
    return out;
  }

  function inCheck() {
    if (app.over) return false;
    return R.isInCheck(app.pos, app.pos.side);
  }

  function checkSquare() {
    if (!inCheck()) return -1;
    return app.pos.kings[app.pos.side];
  }

  function levelOptions() {
    const base = E.LEVELS[app.level] || E.LEVELS.normal;
    const options = { timeMs: base.timeMs, maxDepth: base.maxDepth };
    if (base.noise) options.noise = base.noise;
    if (base.blunder) options.blunder = base.blunder;
    // While the AI plays both sides the search budget is capped: the point of that mode is to
    // watch the game, so a long think would only make it feel stalled.
    if (app.aiTakeover) options.timeMs = Math.min(options.timeMs, 600);
    return options;
  }

  /* ------------------------------------------------------------------- engine */

  const engine = (function () {
    let worker = null;
    let broken = false;
    let seq = 0;
    const pending = new Map();

    function settle(job, value) {
      const finish = pending.get(job);
      if (!finish) return;
      pending.delete(job);
      finish(value);
    }

    function ensure() {
      if (worker || broken) return worker;
      try {
        worker = new Worker('js/engine-worker.js');
        worker.onmessage = (event) => {
          const data = event.data || {};
          if (data.type !== 'result') return;
          settle(data.job, data.ok ? data.result : null);
        };
        worker.onerror = () => {
          broken = true;
          worker = null;
        };
      } catch (error) {
        broken = true;
        worker = null;
      }
      return worker;
    }

    function inline(fen, options) {
      // No worker (an old WebView, or a blocked blob): search on the page thread instead. The
      // setTimeout lets the pending paint happen before the main thread goes away for a moment.
      return new Promise((resolve) => {
        setTimeout(() => {
          try {
            resolve(E.search(R.fromFen(fen), options));
          } catch (error) {
            resolve(null);
          }
        }, 20);
      });
    }

    function request(fen, options) {
      const active = ensure();
      if (!active) return inline(fen, options);
      const job = ++seq;
      const guard = Math.max(1500, (options.timeMs || 650) * 6 + 2500);
      const answered = new Promise((resolve) => {
        const timer = setTimeout(() => settle(job, null), guard);
        pending.set(job, (value) => {
          clearTimeout(timer);
          resolve(value);
        });
        try {
          active.postMessage({ type: 'search', job, fen, options });
        } catch (error) {
          settle(job, null);
        }
      });
      return answered.then((value) => {
        if (value) return value;
        // The worker answered nothing at all — a blocked subresource, a killed thread. Stop
        // trusting it and answer on this thread instead, so one bad worker does not leave the
        // game permanently unable to move.
        broken = true;
        worker = null;
        return inline(fen, options);
      });
    }

    return { request };
  })();

  function search() {
    return engine.request(R.toFen(app.pos), levelOptions());
  }

  /* ------------------------------------------------------------------ render */

  function toast(text) {
    if (!text) return;
    if (window.qing && typeof window.qing.toast === 'function') {
      try {
        window.qing.toast(text);
        return;
      } catch (error) {
        // The bridge is optional here: fall through to the in-page bubble.
      }
    }
    const node = el('toast');
    if (!node) return;
    node.textContent = text;
    node.classList.add('show');
    clearTimeout(toast.timer);
    toast.timer = setTimeout(() => node.classList.remove('show'), 1600);
  }

  function levelName() {
    return I.t(LEVEL_KEYS[app.level] || 'levelNormal');
  }

  function resultText() {
    if (app.reason === 'sixty') return I.t('overDraw');
    if (app.reason === 'stalemate') return I.t('overStalemate');
    return app.winner === R.RED ? I.t('overCheckmateRed') : I.t('overCheckmateBlack');
  }

  function escape(text) {
    return String(text).replace(/[&<>"]/g, (ch) => (
      ch === '&' ? '&amp;' : ch === '<' ? '&lt;' : ch === '>' ? '&gt;' : '&quot;'
    ));
  }

  /** The move list is rebuilt on every ply: it is a few dozen rows of plain text. */
  function renderMoves() {
    const list = el('moves');
    if (!list) return;
    const count = app.history.length;
    if (count === 0) {
      list.innerHTML = '<li class="empty">' + escape(I.t('noMoves')) + '</li>';
      return;
    }
    let html = '';
    const lastIndex = count - 1;
    for (let i = 0; i < count; i += 2) {
      const red = app.history[i];
      const black = app.history[i + 1];
      html += '<li><span class="n">' + (i / 2 + 1) + '.</span>' +
        '<span class="r' + (i === lastIndex ? ' cur' : '') + '">' + escape(red.text) + '</span>' +
        '<span class="b' + (i + 1 === lastIndex ? ' cur' : '') + '">' +
        (black ? escape(black.text) : '') + '</span></li>';
    }
    list.innerHTML = html;
    list.scrollTop = list.scrollHeight;
  }

  function statusText() {
    if (app.over) return resultText();
    if (app.pos.side === R.RED) {
      if (app.busy || app.aiTurnSide === R.RED) return I.t('thinking');
      return I.t('turnRed');
    }
    return I.t('turnBlack');
  }

  function canHumanMove() {
    return !app.over && !app.busy && !app.animating && !app.aiTakeover && app.pos.side === R.RED;
  }

  function syncStatus() {
    const dot = el('dot');
    const text = el('status');
    const tag = el('tag');
    if (text) text.textContent = statusText();
    if (dot) {
      dot.classList.toggle('black', app.pos.side === R.BLACK);
      dot.classList.toggle('busy', !app.over && (app.busy || app.aiTurnSide >= 0));
    }
    if (tag) tag.textContent = inCheck() ? I.t('checkTag') : '';
  }

  function syncButtons() {
    const undoButton = el('btn-undo');
    const hint = el('btn-hint');
    const assist = el('btn-assist');
    const takeover = el('btn-takeover');
    const level = el('btn-level');

    const idle = !app.animating;
    if (undoButton) {
      // Once the game is over the undo slot would be dead, so it becomes the one thing that is
      // still useful then: a copy of the finished record, FEN included. Undo stays disabled at
      // that point, because the result is already on the record.
      if (app.over) {
        undoButton.textContent = I.t('btnCopy');
        undoButton.disabled = false;
      } else {
        undoButton.textContent = I.t('btnUndo');
        undoButton.disabled = !(app.history.length > 0 && !app.aiTakeover && idle);
      }
    }
    if (hint) hint.disabled = !(canHumanMove());
    if (assist) assist.disabled = !(canHumanMove());
    if (takeover) {
      takeover.disabled = app.over;
      takeover.classList.toggle('on', app.aiTakeover);
      takeover.textContent = app.aiTakeover ? I.t('takeoverOn') : I.t('btnTakeover');
    }
    if (level) level.textContent = I.t('btnLevel') + '·' + levelName();

    const record = el('record');
    const bucket = app.records[app.level] || { win: 0, loss: 0, draw: 0 };
    if (record) {
      record.textContent = I.t('recordValue', { w: bucket.win, l: bucket.loss, d: bucket.draw });
    }

    const strip = el('strip');
    const stripText = el('strip-text');
    const paces = el('paces');
    if (strip) strip.classList.toggle('show', app.aiTakeover);
    if (stripText) stripText.textContent = app.aiTakeover ? I.t('takeoverRunning') : '';
    if (paces) {
      const buttons = paces.getElementsByTagName('button');
      for (let i = 0; i < buttons.length; i++) {
        buttons[i].setAttribute('aria-pressed', buttons[i].getAttribute('data-pace') === app.pace ? 'true' : 'false');
      }
    }
  }

  function syncAll() {
    board.setInteractive(canHumanMove());
    syncStatus();
    syncButtons();
    renderMoves();
  }

  /* -------------------------------------------------------------------- moves */

  function updateOutcome() {
    const status = R.gameStatus(app.pos);
    app.over = status.over;
    app.winner = status.winner;
    app.reason = status.reason;
    if (!app.over || app.recorded) return;

    app.recorded = true;
    if (!app.assisted) {
      const outcome = status.reason === 'sixty'
        ? 'draw'
        : (status.winner === R.RED ? 'win' : 'loss');
      app.records = S.record(app.level, outcome);
    }
    S.clearGame();
    if (app.assisted) toast(I.t('assisted'));
  }

  function persist() {
    if (app.over) return;
    S.saveGame(
      app.history.map((entry) => entry.ucci),
      app.level,
      app.assisted
    );
  }

  async function pushMove(from, to) {
    const move = from | (to << 7);
    const before = { board: Int8Array.from(app.pos.board) };
    const text = N.format(app.pos, move, locale());
    const side = app.pos.side;
    const undo = R.makeMove(app.pos, move);

    app.history.push({ move, ucci: R.moveToUcci(move), text, side, undo });
    app.selection = -1;
    app.animating = true;

    board.setSelection(-1, []);
    board.clearHint();
    board.setPosition(before);
    board.setLastMove(from, to);
    board.setInteractive(false);
    syncStatus();
    syncButtons();

    await board.playMove(from, to, MOVE_ANIM_MS);

    app.animating = false;
    board.setPosition(app.pos);
    updateOutcome();
    board.setCheck(checkSquare());
    persist();
    syncAll();

    if (!app.over) driveAi();
  }

  function onSelect(square) {
    if (square < 0) {
      app.selection = -1;
      return true;
    }
    if (!canHumanMove()) return false;
    const piece = app.pos.board[square];
    if (!piece || R.colorOf(piece) !== R.RED) {
      // A tap that cannot start a move still means "forget the piece I had selected".
      board.setSelection(-1, []);
      app.selection = -1;
      return false;
    }
    app.selection = square;
    board.setSelection(square, targetsFrom(square));
    board.clearHint();
    return true;
  }

  function onMove(from, to) {
    if (!canHumanMove()) return;
    const legal = legalMoveSet(app.pos);
    if (!legal.has(from | (to << 7))) return;
    pushMove(from, to);
  }

  /* ---------------------------------------------------------------- AI driver */

  function shouldAiMove() {
    if (app.over) return false;
    if (app.pos.side === R.BLACK) return true;
    return app.aiTakeover;
  }

  function cancelAi() {
    app.generation++;
    app.busy = false;
    app.aiTurnSide = -1;
    syncAll();
  }

  async function driveAi(attempt) {
    if (app.aiRunning || app.paused) return;
    app.aiRunning = true;
    try {
      while (shouldAiMove()) {
        if (app.history.length >= MAX_PLIES) {
          toast(I.t('tooLong'));
          break;
        }
        const gen = app.generation;
        const side = app.pos.side;
        app.aiTurnSide = side;
        app.busy = true;
        board.setInteractive(false);
        syncAll();

        // The opponent gets a short beat so its reply does not appear instantly; in takeover
        // mode both sides follow the pace setting, which is the point of that mode.
        const wait = app.aiTakeover ? PACE_MS[app.pace] : (side === R.BLACK ? 240 : PACE_MS[app.pace]);
        await sleep(wait);
        if (gen !== app.generation) return;

        const result = await search();
        if (gen !== app.generation) return;

        app.busy = false;
        app.aiTurnSide = -1;
        if (!result || !result.move) {
          // One silent retry: the engine has already fallen back to this thread by now, so a
          // second failure is real and the game should say so instead of looking frozen.
          if (!attempt) {
            syncAll();
            setTimeout(() => driveAi(1), 600);
            return;
          }
          toast(I.t('engineFailed'));
          syncAll();
          return;
        }
        const move = R.ucciToMove(result.move);
        if (!move || !legalMoveSet(app.pos).has(move)) {
          syncAll();
          return;
        }
        await pushMove(move & 127, move >> 7);
      }
    } finally {
      app.aiRunning = false;
      app.aiTurnSide = -1;
      app.busy = false;
      syncAll();
    }
  }

  /* ----------------------------------------------------------------- controls */

  function newGame() {
    cancelAi();
    app.pos = R.initialPosition();
    app.history = [];
    app.assisted = false;
    app.over = false;
    app.winner = -1;
    app.reason = '';
    app.recorded = false;
    app.selection = -1;
    app.aiTakeover = false;
    board.setSelection(-1, []);
    board.clearHint();
    board.setLastMove(-1, -1);
    board.setCheck(-1);
    board.setPosition(app.pos);
    S.clearGame();
    syncAll();
  }

  function undo() {
    if (app.aiTakeover) return;
    if (!app.history.length) {
      toast(I.t('undoNothing'));
      return;
    }
    cancelAi();
    // One ply if the opponent has not replied yet, otherwise your move plus its answer.
    const steps = app.pos.side === R.RED ? 2 : 1;
    for (let i = 0; i < steps && app.history.length > 0; i++) {
      const entry = app.history.pop();
      R.unmakeMove(app.pos, entry.undo);
    }
    app.over = false;
    app.winner = -1;
    app.reason = '';
    app.selection = -1;
    const last = app.history[app.history.length - 1];
    board.setSelection(-1, []);
    board.clearHint();
    board.setLastMove(last ? (last.move & 127) : -1, last ? (last.move >> 7) : -1);
    board.setPosition(app.pos);
    board.setCheck(checkSquare());
    persist();
    syncAll();
  }

  async function hint() {
    if (!canHumanMove()) return;
    app.busy = true;
    syncAll();
    const gen = app.generation;
    const base = E.LEVELS.hint;
    const result = await engine.request(R.toFen(app.pos), { timeMs: base.timeMs, maxDepth: base.maxDepth });
    app.busy = false;
    if (gen !== app.generation) return;
    syncAll();
    if (!result || !result.move) {
      toast(I.t('hintNone'));
      return;
    }
    const move = R.ucciToMove(result.move);
    if (!move || !legalMoveSet(app.pos).has(move)) {
      toast(I.t('hintNone'));
      return;
    }
    board.setHint(move & 127, move >> 7);
    toast(I.t('hintReady'));
  }

  async function assist() {
    if (!canHumanMove()) return;
    app.busy = true;
    syncAll();
    const gen = app.generation;
    const base = E.LEVELS[app.level] || E.LEVELS.normal;
    const result = await engine.request(R.toFen(app.pos), {
      timeMs: Math.min(base.timeMs, 700),
      maxDepth: base.maxDepth
    });
    app.busy = false;
    if (gen !== app.generation) return;
    if (!result || !result.move) {
      syncAll();
      return;
    }
    const move = R.ucciToMove(result.move);
    if (!move || !legalMoveSet(app.pos).has(move)) {
      syncAll();
      return;
    }
    // Only a move that actually reached the board makes this game an assisted one.
    app.assisted = true;
    await pushMove(move & 127, move >> 7);
  }

  function copyRecord() {
    const lines = [];
    lines.push(I.t('appTitle') + ' · ' + levelName() + (app.over ? ' · ' + resultText() : ''));
    for (let i = 0; i < app.history.length; i += 2) {
      const red = app.history[i] ? app.history[i].text : '';
      const black = app.history[i + 1] ? app.history[i + 1].text : '';
      lines.push((i / 2 + 1) + '. ' + red + (black ? '  ' + black : ''));
    }
    lines.push('FEN: ' + R.toFen(app.pos));
    const text = lines.join('\n');

    let copied = false;
    if (window.qing && typeof window.qing.copy === 'function') {
      try {
        window.qing.copy(text);
        copied = true;
      } catch (error) {
        copied = false;
      }
    }
    if (!copied && navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).catch(() => {});
    }
    toast(I.t('copied'));
  }

  function toggleTakeover() {
    if (app.over) return;
    app.aiTakeover = !app.aiTakeover;
    if (!app.aiTakeover) {
      // Stopping rules, in order of what the AI is holding at this instant:
      //   1. red is thinking or waiting  -> drop it now, the board is already yours again;
      //   2. black is thinking           -> let that move land, then stop (checked by the loop);
      //   3. a move is animating         -> the animation finishes, then the loop stops.
      if (app.aiTurnSide === R.RED) {
        app.generation++;
        app.busy = false;
        app.aiTurnSide = -1;
      }
      toast(I.t('takeoverPaused'));
      syncAll();
      return;
    }
    app.selection = -1;
    board.setSelection(-1, []);
    board.clearHint();
    toast(I.t('takeoverRunning'));
    syncAll();
    if (app.pos.side === R.RED && !app.busy) driveAi();
  }

  function cycleLevel() {
    const at = LEVELS.indexOf(app.level);
    app.level = LEVELS[(at + 1) % LEVELS.length];
    S.saveSettings({ level: app.level, pace: app.pace });
    syncButtons();
  }

  function setPace(pace) {
    if (PACE_ORDER.indexOf(pace) < 0) return;
    app.pace = pace;
    S.saveSettings({ level: app.level, pace: app.pace });
    syncButtons();
  }

  /* ----------------------------------------------------------------- start-up */

  function bind() {
    el('btn-new').addEventListener('click', newGame);
    el('btn-undo').addEventListener('click', () => { if (app.over) copyRecord(); else undo(); });
    el('btn-hint').addEventListener('click', hint);
    el('btn-assist').addEventListener('click', assist);
    el('btn-takeover').addEventListener('click', toggleTakeover);
    el('btn-level').addEventListener('click', cycleLevel);

    const paces = el('paces');
    if (paces) {
      paces.addEventListener('click', (event) => {
        const button = event.target.closest('button[data-pace]');
        if (button) setPace(button.getAttribute('data-pace'));
      });
    }

    document.addEventListener('visibilitychange', () => {
      if (document.hidden) {
        app.paused = true;
        cancelAi();
      } else {
        app.paused = false;
        driveAi();
      }
    });
  }

  function restoreGame() {
    const game = saved.game;
    if (!game || !game.moves || !game.moves.length) return false;
    const pos = R.initialPosition();
    const history = [];
    for (let i = 0; i < game.moves.length; i++) {
      const move = R.ucciToMove(game.moves[i]);
      if (!move) return false;
      if (R.legalMoves(pos).indexOf(move) < 0) return false;
      const text = N.format(pos, move, locale());
      const side = pos.side;
      const undo = R.makeMove(pos, move);
      history.push({ move, ucci: game.moves[i], text, side, undo });
    }
    if (R.gameStatus(pos).over) return false;

    app.pos = pos;
    app.history = history;
    app.assisted = game.assisted === true;
    if (LEVELS.indexOf(game.level) >= 0) app.level = game.level;

    const last = history[history.length - 1];
    board.setLastMove(last.move & 127, last.move >> 7);
    board.setPosition(app.pos);
    board.setCheck(checkSquare());
    return true;
  }

  function start() {
    // The bridge is only used for the locale and for toast/copy. qing.host() throws when the
    // shell's interface is not wired up yet, and letting that escape would abort the whole
    // boot — the page would show its static markup with no board at all.
    let host = null;
    try {
      host = window.qing && typeof window.qing.host === 'function' ? window.qing.host() : null;
    } catch (error) {
      host = null;
    }
    I.setLocale(host && host.locale ? host.locale : (navigator.language || 'zh-CN'));
    I.apply(document);

    const paces = el('paces');
    if (paces) {
      const labels = { slow: 'paceSlow', normal: 'paceNormal', fast: 'paceFast' };
      const buttons = paces.getElementsByTagName('button');
      for (let i = 0; i < buttons.length; i++) {
        const key = labels[buttons[i].getAttribute('data-pace')];
        if (key) buttons[i].textContent = I.t(key);
      }
    }

    board = window.XiangqiBoard.create(el('board'), { onSelect, onMove });
    board.setPosition(app.pos);
    bind();

    restoreGame();
    syncAll();

    if (app.history.length === 0) {
      // A fresh game: the human opens, so nothing to drive.
      driveAi();
    } else if (shouldAiMove()) {
      driveAi();
    }

    // A board that never got a size would otherwise be an unexplained empty box. Say so, with
    // the numbers, rather than leaving the page looking blank.
    let warned = false;
    const checkBoard = () => {
      const geometry = board ? board.geometry() : null;
      const broken = !geometry || geometry.width < 60;
      if (!broken) {
        // Late sizing happens: the shell lays the page out again after it becomes visible.
        // Take the warning back rather than leaving a stale failure on screen.
        if (warned) {
          warned = false;
          syncAll();
        }
        return;
      }
      warned = true;
      const status = el('status');
      if (status) {
        status.textContent = I.t('boardFailed') + ' ' + geometry.width + 'x' + geometry.height;
      }
    };
    setTimeout(checkBoard, 900);
    setTimeout(checkBoard, 2500);
  }

  /** Boot failures are shown instead of leaving an empty board with no explanation. */
  function boot() {
    try {
      start();
      // Read by the inline watchdog in index.html, which only speaks up when this never happens.
      window.__xqBooted = true;
    } catch (error) {
      const message = (error && error.message) || String(error);
      const status = el('status');
      if (status) status.textContent = I.t('bootFailed');
      const moves = el('moves');
      if (moves) moves.textContent = message;
    }
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', boot);
  } else {
    boot();
  }
})();
