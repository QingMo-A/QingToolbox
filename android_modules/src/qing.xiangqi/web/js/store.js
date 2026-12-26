/*
 * Persistence. localStorage is scoped to the module origin (module.qing.local), so this data
 * belongs to this module alone and disappears with it.
 *
 * The saved game is stored as a list of UCCI moves rather than a board snapshot: replaying it
 * through the rules kernel keeps the resume path identical to the play path, so a resumed game
 * can never be in a state the engine does not understand.
 */
(function (root) {
  'use strict';

  const KEY = 'qing.xiangqi.v1';
  const LEVELS = ['easy', 'normal', 'hard'];
  const PACES = ['slow', 'normal', 'fast'];
  const DEFAULT_SETTINGS = { level: 'normal', pace: 'normal' };

  function emptyRecords() {
    return {
      easy: { win: 0, loss: 0, draw: 0 },
      normal: { win: 0, loss: 0, draw: 0 },
      hard: { win: 0, loss: 0, draw: 0 }
    };
  }

  function blank() {
    return { settings: Object.assign({}, DEFAULT_SETTINGS), records: emptyRecords(), game: null };
  }

  function read() {
    let raw = null;
    try {
      raw = root.localStorage.getItem(KEY);
    } catch (error) {
      return blank();
    }
    if (!raw) return blank();
    let parsed;
    try {
      parsed = JSON.parse(raw);
    } catch (error) {
      return blank();
    }
    if (!parsed || typeof parsed !== 'object') return blank();

    const data = blank();
    const settings = parsed.settings;
    if (settings && typeof settings === 'object') {
      if (LEVELS.indexOf(settings.level) >= 0) data.settings.level = settings.level;
      if (PACES.indexOf(settings.pace) >= 0) data.settings.pace = settings.pace;
    }
    const records = parsed.records;
    if (records && typeof records === 'object') {
      Object.keys(data.records).forEach((level) => {
        const bucket = records[level];
        if (!bucket || typeof bucket !== 'object') return;
        ['win', 'loss', 'draw'].forEach((name) => {
          const value = bucket[name];
          if (typeof value === 'number' && isFinite(value) && value >= 0) {
            data.records[level][name] = Math.floor(value);
          }
        });
      });
    }
    const game = parsed.game;
    if (game && typeof game === 'object' && Array.isArray(game.moves)) {
      const moves = game.moves.filter((move) => typeof move === 'string' && move.length === 4);
      if (moves.length > 0 && moves.length === game.moves.length) {
        data.game = {
          moves,
          level: typeof game.level === 'string' ? game.level : data.settings.level,
          assisted: game.assisted === true
        };
      }
    }
    return data;
  }

  function write(data) {
    try {
      root.localStorage.setItem(KEY, JSON.stringify(data));
      return true;
    } catch (error) {
      // Private mode or a full quota: the module keeps working, it just forgets.
      return false;
    }
  }

  function load() {
    return read();
  }

  function saveSettings(settings) {
    const data = read();
    data.settings = Object.assign({}, data.settings, settings);
    write(data);
  }

  function saveGame(moves, level, assisted) {
    const data = read();
    data.game = moves.length > 0 ? { moves: moves.slice(), level, assisted: !!assisted } : null;
    write(data);
  }

  function clearGame() {
    const data = read();
    data.game = null;
    write(data);
  }

  function record(level, outcome) {
    const data = read();
    const bucket = data.records[level];
    if (!bucket) return data.records;
    if (outcome === 'win' || outcome === 'loss' || outcome === 'draw') bucket[outcome] += 1;
    write(data);
    return data.records;
  }

  const api = { load, saveSettings, saveGame, clearGame, record, emptyRecords, KEY };
  if (typeof module === 'object' && module.exports) module.exports = api;
  root.XiangqiStore = api;
})(typeof self !== 'undefined' ? self : this);
