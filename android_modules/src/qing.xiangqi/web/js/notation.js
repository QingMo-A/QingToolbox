/*
 * Chinese move notation.
 *
 * The canonical form is 兵种 + 纵线 + 进/退/平 + 数字, with 前/中/后 replacing the file
 * number whenever several identical pieces share one file. Files are numbered from each
 * side's own right: red counts 9..1 left to right, black counts 1..9.
 */
(function (root, factory) {
  'use strict';
  const R = (typeof module === 'object' && module.exports)
    ? require('./rules.js')
    : root.XiangqiRules;
  const api = factory(R);
  if (typeof module === 'object' && module.exports) module.exports = api;
  root.XiangqiNotation = api;
})(typeof self !== 'undefined' ? self : this, function (R) {
  'use strict';

  const CN_DIGITS = ['', '一', '二', '三', '四', '五', '六', '七', '八', '九'];

  const NAMES = {
    0: { 1: '帅', 2: '仕', 3: '相', 4: '马', 5: '车', 6: '炮', 7: '兵' },
    1: { 1: '将', 2: '士', 3: '象', 4: '马', 5: '车', 6: '炮', 7: '卒' }
  };

  /** File number as the given side reads it: 1..9 from that side's right. */
  function fileNumber(color, col) {
    return color === R.RED ? 9 - col : col + 1;
  }

  function digit(color, value) {
    return color === R.RED ? CN_DIGITS[value] : String(value);
  }

  /** Order identical pieces on one file from that side's front to back. */
  function frontOrder(color, list) {
    return list.slice().sort((a, b) => {
      const ra = R.rowOf(a);
      const rb = R.rowOf(b);
      return color === R.RED ? ra - rb : rb - ra;
    });
  }

  function prefixFor(color, piece, square) {
    const board = piece.board;
    const sameFile = [];
    const file = R.colOf(square);
    for (let i = 0; i < 90; i++) {
      const p = board[i];
      if (p === piece.value && R.colOf(i) === file) sameFile.push(i);
    }
    if (sameFile.length <= 1) return null;

    const ordered = frontOrder(color, sameFile);
    const at = ordered.indexOf(square);
    if (at < 0) return null;
    if (ordered.length === 2) return at === 0 ? '前' : '后';
    if (ordered.length === 3) return at === 0 ? '前' : at === 1 ? '中' : '后';
    if (at === 0) return '前';
    if (at === ordered.length - 1) return '后';
    return CN_DIGITS[at + 1];
  }

  /**
   * Render one move in Chinese notation.
   * `pos` must be the position *before* the move is played.
   */
  function describe(pos, move) {
    const from = move & 127;
    const to = move >> 7;
    const piece = pos.board[from];
    if (!piece) return '';

    const color = R.colorOf(piece);
    const type = R.typeOf(piece);
    const name = NAMES[color][type];
    if (!name) return '';

    const cell = { value: piece, board: pos.board };
    const prefix = prefixFor(color, cell, from);
    // 前/中/后 stands in front of the piece name; a plain file number follows it.
    const head = prefix === null ? name + digit(color, fileNumber(color, R.colOf(from))) : prefix + name;

    const fr = R.rowOf(from);
    const tr = R.rowOf(to);
    const tc = R.colOf(to);

    if (fr === tr) return head + '平' + digit(color, fileNumber(color, tc));

    const forward = color === R.RED ? tr < fr : tr > fr;
    // A horse, elephant or advisor move is named by the file it lands on; everything
    // else by how many ranks it travels.
    const leaps = type === R.H || type === R.E || type === R.A;
    const amount = leaps ? fileNumber(color, tc) : Math.abs(tr - fr);
    return head + (forward ? '进' : '退') + digit(color, amount);
  }

  /** Fallback for non-Chinese locales: UCCI is unambiguous and needs no disambiguation. */
  function describeUcci(move) {
    return R.moveToUcci(move);
  }

  function format(pos, move, locale) {
    const lang = String(locale || 'zh-CN').toLowerCase();
    return lang.indexOf('zh') === 0 ? describe(pos, move) : describeUcci(move);
  }

  /** Full move number for a ply index (0-based), as printed beside the move. */
  function moveNumber(ply) {
    return Math.floor(ply / 2) + 1;
  }

  return { describe, describeUcci, format, fileNumber, digit, moveNumber };
});
