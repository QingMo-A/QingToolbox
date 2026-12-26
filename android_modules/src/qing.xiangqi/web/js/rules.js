(function (root, factory) {
  'use strict';
  const api = factory();
  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  }
  root.XiangqiRules = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  const RED = 0;
  const BLACK = 1;

  const K = 1;
  const A = 2;
  const E = 3;
  const H = 4;
  const R = 5;
  const C = 6;
  const P = 7;

  const idx = (r, c) => r * 9 + c;
  const rowOf = (i) => (i / 9) | 0;
  const colOf = (i) => i % 9;
  const colorOf = (p) => p >> 4;
  const typeOf = (p) => p & 15;
  const makePiece = (color, type) => (color << 4) | type;

  const INITIAL_ROWS = [
    'rheakaehr',
    '9',
    '1c5c1',
    'p1p1p1p1p',
    '9',
    '9',
    'P1P1P1P1P',
    '1C5C1',
    '9',
    'RHEAKAEHR'
  ];

  const LETTERS = {
    k: makePiece(BLACK, K),
    a: makePiece(BLACK, A),
    e: makePiece(BLACK, E),
    h: makePiece(BLACK, H),
    r: makePiece(BLACK, R),
    c: makePiece(BLACK, C),
    p: makePiece(BLACK, P),
    K: makePiece(RED, K),
    A: makePiece(RED, A),
    E: makePiece(RED, E),
    H: makePiece(RED, H),
    R: makePiece(RED, R),
    C: makePiece(RED, C),
    P: makePiece(RED, P)
  };

  const LETTER_OF = new Array(32).fill('');
  LETTER_OF[makePiece(RED, K)] = 'K';
  LETTER_OF[makePiece(RED, A)] = 'A';
  LETTER_OF[makePiece(RED, E)] = 'E';
  LETTER_OF[makePiece(RED, H)] = 'H';
  LETTER_OF[makePiece(RED, R)] = 'R';
  LETTER_OF[makePiece(RED, C)] = 'C';
  LETTER_OF[makePiece(RED, P)] = 'P';
  LETTER_OF[makePiece(BLACK, K)] = 'k';
  LETTER_OF[makePiece(BLACK, A)] = 'a';
  LETTER_OF[makePiece(BLACK, E)] = 'e';
  LETTER_OF[makePiece(BLACK, H)] = 'h';
  LETTER_OF[makePiece(BLACK, R)] = 'r';
  LETTER_OF[makePiece(BLACK, C)] = 'c';
  LETTER_OF[makePiece(BLACK, P)] = 'p';

  const ORTHO = [[-1, 0], [1, 0], [0, -1], [0, 1]];
  const DIAG = [[-1, -1], [-1, 1], [1, -1], [1, 1]];
  const DIAG2 = [[-2, -2], [-2, 2], [2, -2], [2, 2]];
  const HORSE = [
    [-2, -1], [-2, 1], [-1, -2], [-1, 2],
    [1, -2], [1, 2], [2, -1], [2, 1]
  ];

  const inBoard = (r, c) => r >= 0 && r < 10 && c >= 0 && c < 9;

  function inPalace(color, r, c) {
    if (c < 3 || c > 5) return false;
    return color === RED ? r >= 7 && r <= 9 : r >= 0 && r <= 2;
  }

  function onOwnSide(color, r) {
    return color === RED ? r >= 5 : r <= 4;
  }

  function crossedRiver(color, r) {
    return color === RED ? r <= 4 : r >= 5;
  }

  let seed = 0x9e3779b9;
  function rnd32() {
    seed ^= seed << 13;
    seed >>>= 0;
    seed ^= seed >>> 17;
    seed ^= seed << 5;
    seed >>>= 0;
    return seed;
  }

  const ZLO = new Uint32Array(32 * 90);
  const ZHI = new Uint32Array(32 * 90);
  for (let i = 0; i < ZLO.length; i++) {
    ZLO[i] = rnd32();
    ZHI[i] = rnd32();
  }
  const SIDE_LO = rnd32();
  const SIDE_HI = rnd32();

  function createPosition() {
    return {
      board: new Int8Array(90),
      side: RED,
      halfmove: 0,
      kings: new Int8Array([-1, -1]),
      zlo: 0,
      zhi: 0
    };
  }

  function hashPosition(pos) {
    let lo = 0;
    let hi = 0;
    const board = pos.board;
    for (let i = 0; i < 90; i++) {
      const p = board[i];
      if (!p) continue;
      const at = p * 90 + i;
      lo ^= ZLO[at];
      hi ^= ZHI[at];
    }
    if (pos.side === BLACK) {
      lo ^= SIDE_LO;
      hi ^= SIDE_HI;
    }
    pos.zlo = lo >>> 0;
    pos.zhi = hi >>> 0;
  }

  function initialPosition() {
    return fromFen(INITIAL_ROWS.join('/') + ' w - - 0 1');
  }

  function fromFen(fen) {
    const text = String(fen || '').trim();
    const parts = text.split(/\s+/);
    const rows = (parts[0] || '').split('/');
    if (rows.length !== 10) throw new Error('invalid xiangqi FEN: expected 10 ranks');
    const pos = createPosition();
    for (let r = 0; r < 10; r++) {
      let c = 0;
      for (const ch of rows[r]) {
        if (ch >= '1' && ch <= '9') {
          c += ch.charCodeAt(0) - 48;
          continue;
        }
        const p = LETTERS[ch];
        if (p === undefined || c > 8) throw new Error('invalid xiangqi FEN: bad rank');
        pos.board[idx(r, c)] = p;
        if (typeOf(p) === K) pos.kings[colorOf(p)] = idx(r, c);
        c++;
      }
      if (c !== 9) throw new Error('invalid xiangqi FEN: rank width');
    }
    pos.side = parts[1] === 'b' ? BLACK : RED;
    pos.halfmove = Math.max(0, parseInt(parts[4], 10) || 0);
    hashPosition(pos);
    return pos;
  }

  function toFen(pos) {
    const rows = [];
    for (let r = 0; r < 10; r++) {
      let row = '';
      let empty = 0;
      for (let c = 0; c < 9; c++) {
        const p = pos.board[idx(r, c)];
        if (!p) {
          empty++;
          continue;
        }
        if (empty) {
          row += String(empty);
          empty = 0;
        }
        row += LETTER_OF[p];
      }
      if (empty) row += String(empty);
      rows.push(row);
    }
    return rows.join('/') + ' ' + (pos.side === RED ? 'w' : 'b') + ' - - ' + pos.halfmove + ' 1';
  }

  function positionKey(pos) {
    return toFen(pos).split(' ').slice(0, 2).join(' ');
  }

  function squareName(square) {
    return 'abcdefghi'[colOf(square)] + (9 - rowOf(square));
  }

  function parseSquare(name) {
    if (!/^[a-i][0-9]$/.test(name)) return -1;
    return idx(9 - Number(name[1]), name.charCodeAt(0) - 97);
  }

  function moveToUcci(move) {
    return squareName(move & 127) + squareName(move >> 7);
  }

  function ucciToMove(text) {
    const match = /^([a-i][0-9])([a-i][0-9])$/.exec(String(text || '').trim());
    if (!match) return 0;
    const from = parseSquare(match[1]);
    const to = parseSquare(match[2]);
    if (from < 0 || to < 0 || from === to) return 0;
    return from | (to << 7);
  }

  function addMove(out, board, side, from, nr, nc, capturesOnly) {
    if (!inBoard(nr, nc)) return;
    const to = idx(nr, nc);
    const target = board[to];
    if (target && colorOf(target) === side) return;
    if (capturesOnly && !target) return;
    out.push(from | (to << 7));
  }

  function generateMoves(pos, capturesOnly) {
    const board = pos.board;
    const side = pos.side;
    const out = [];
    const forward = side === RED ? -1 : 1;

    for (let from = 0; from < 90; from++) {
      const piece = board[from];
      if (!piece || colorOf(piece) !== side) continue;
      const type = typeOf(piece);
      const r = rowOf(from);
      const c = colOf(from);

      if (type === K) {
        for (const d of ORTHO) {
          const nr = r + d[0];
          const nc = c + d[1];
          if (inPalace(side, nr, nc)) addMove(out, board, side, from, nr, nc, capturesOnly);
        }
      } else if (type === A) {
        for (const d of DIAG) {
          const nr = r + d[0];
          const nc = c + d[1];
          if (inPalace(side, nr, nc)) addMove(out, board, side, from, nr, nc, capturesOnly);
        }
      } else if (type === E) {
        for (const d of DIAG2) {
          const nr = r + d[0];
          const nc = c + d[1];
          if (!inBoard(nr, nc) || !onOwnSide(side, nr)) continue;
          if (board[idx(r + d[0] / 2, c + d[1] / 2)]) continue;
          addMove(out, board, side, from, nr, nc, capturesOnly);
        }
      } else if (type === H) {
        for (const d of HORSE) {
          const nr = r + d[0];
          const nc = c + d[1];
          if (!inBoard(nr, nc)) continue;
          const legR = r + (Math.abs(d[0]) === 2 ? d[0] / 2 : 0);
          const legC = c + (Math.abs(d[1]) === 2 ? d[1] / 2 : 0);
          if (board[idx(legR, legC)]) continue;
          addMove(out, board, side, from, nr, nc, capturesOnly);
        }
      } else if (type === R) {
        for (const d of ORTHO) {
          let nr = r + d[0];
          let nc = c + d[1];
          while (inBoard(nr, nc)) {
            const target = board[idx(nr, nc)];
            if (!target) {
              if (!capturesOnly) out.push(from | (idx(nr, nc) << 7));
            } else {
              if (colorOf(target) !== side) out.push(from | (idx(nr, nc) << 7));
              break;
            }
            nr += d[0];
            nc += d[1];
          }
        }
      } else if (type === C) {
        for (const d of ORTHO) {
          let nr = r + d[0];
          let nc = c + d[1];
          let screen = false;
          while (inBoard(nr, nc)) {
            const target = board[idx(nr, nc)];
            if (!screen) {
              if (!target) {
                if (!capturesOnly) out.push(from | (idx(nr, nc) << 7));
              } else {
                screen = true;
              }
            } else if (target) {
              if (colorOf(target) !== side) out.push(from | (idx(nr, nc) << 7));
              break;
            }
            nr += d[0];
            nc += d[1];
          }
        }
      } else if (type === P) {
        addMove(out, board, side, from, r + forward, c, capturesOnly);
        if (crossedRiver(side, r)) {
          addMove(out, board, side, from, r, c - 1, capturesOnly);
          addMove(out, board, side, from, r, c + 1, capturesOnly);
        }
      }
    }
    return out;
  }

  function isAttacked(board, square, by) {
    const r = rowOf(square);
    const c = colOf(square);

    const pawnRow = r + (by === RED ? 1 : -1);
    if (pawnRow >= 0 && pawnRow < 10 && board[idx(pawnRow, c)] === makePiece(by, P)) return true;
    if (by === RED ? r <= 4 : r >= 5) {
      if (c > 0 && board[idx(r, c - 1)] === makePiece(by, P)) return true;
      if (c < 8 && board[idx(r, c + 1)] === makePiece(by, P)) return true;
    }

    for (const d of HORSE) {
      const hr = r + d[0];
      const hc = c + d[1];
      if (!inBoard(hr, hc)) continue;
      if (board[idx(hr, hc)] !== makePiece(by, H)) continue;
      const legR = hr + (Math.abs(d[0]) === 2 ? -d[0] / 2 : 0);
      const legC = hc + (Math.abs(d[1]) === 2 ? -d[1] / 2 : 0);
      if (!board[idx(legR, legC)]) return true;
    }

    for (const d of ORTHO) {
      let nr = r + d[0];
      let nc = c + d[1];
      let first = 0;
      let firstDistance = 0;
      while (inBoard(nr, nc)) {
        const p = board[idx(nr, nc)];
        if (p) {
          first = p;
          firstDistance = Math.abs(nr - r) + Math.abs(nc - c);
          break;
        }
        nr += d[0];
        nc += d[1];
      }
      if (!first) continue;
      if (first === makePiece(by, R)) return true;
      if (first === makePiece(by, K)) {
        if (firstDistance === 1) return true;
        if (d[0] !== 0) return true;
      }
      nr += d[0];
      nc += d[1];
      while (inBoard(nr, nc)) {
        const p = board[idx(nr, nc)];
        if (p) {
          if (p === makePiece(by, C)) return true;
          break;
        }
        nr += d[0];
        nc += d[1];
      }
    }

    return false;
  }

  function isInCheck(pos, color) {
    return isAttacked(pos.board, pos.kings[color], color ^ 1);
  }

  function makeMove(pos, move) {
    const from = move & 127;
    const to = move >> 7;
    const board = pos.board;
    const moving = board[from];
    const captured = board[to];
    const undo = {
      move,
      captured,
      halfmove: pos.halfmove,
      zlo: pos.zlo,
      zhi: pos.zhi
    };

    let lo = pos.zlo;
    let hi = pos.zhi;
    lo ^= ZLO[moving * 90 + from];
    hi ^= ZHI[moving * 90 + from];
    if (captured) {
      lo ^= ZLO[captured * 90 + to];
      hi ^= ZHI[captured * 90 + to];
    }
    lo ^= ZLO[moving * 90 + to];
    hi ^= ZHI[moving * 90 + to];
    lo ^= SIDE_LO;
    hi ^= SIDE_HI;
    pos.zlo = lo >>> 0;
    pos.zhi = hi >>> 0;

    board[to] = moving;
    board[from] = 0;
    if (typeOf(moving) === K) pos.kings[colorOf(moving)] = to;
    pos.halfmove = captured ? 0 : pos.halfmove + 1;
    pos.side ^= 1;
    return undo;
  }

  function unmakeMove(pos, undo) {
    const move = undo.move;
    const from = move & 127;
    const to = move >> 7;
    const board = pos.board;
    const moving = board[to];
    board[from] = moving;
    board[to] = undo.captured;
    if (typeOf(moving) === K) pos.kings[colorOf(moving)] = from;
    pos.side ^= 1;
    pos.halfmove = undo.halfmove;
    pos.zlo = undo.zlo;
    pos.zhi = undo.zhi;
  }

  function legalMoves(pos) {
    const side = pos.side;
    const out = [];
    const candidates = generateMoves(pos, false);
    for (let k = 0; k < candidates.length; k++) {
      const move = candidates[k];
      const undo = makeMove(pos, move);
      if (!isAttacked(pos.board, pos.kings[side], side ^ 1)) out.push(move);
      unmakeMove(pos, undo);
    }
    return out;
  }

  function isLegalMove(pos, move) {
    const side = pos.side;
    const undo = makeMove(pos, move);
    const legal = !isAttacked(pos.board, pos.kings[side], side ^ 1);
    unmakeMove(pos, undo);
    return legal;
  }

  function gameStatus(pos) {
    const moves = legalMoves(pos);
    if (moves.length === 0) {
      return {
        over: true,
        winner: pos.side ^ 1,
        reason: isInCheck(pos, pos.side) ? 'checkmate' : 'stalemate'
      };
    }
    if (pos.halfmove >= 120) {
      return { over: true, winner: -1, reason: 'sixty' };
    }
    return { over: false, winner: -1, reason: '' };
  }

  function perft(pos, depth) {
    if (depth === 0) return 1;
    const side = pos.side;
    let total = 0;
    const moves = generateMoves(pos, false);
    for (let k = 0; k < moves.length; k++) {
      const undo = makeMove(pos, moves[k]);
      if (!isAttacked(pos.board, pos.kings[side], side ^ 1)) {
        total += perft(pos, depth - 1);
      }
      unmakeMove(pos, undo);
    }
    return total;
  }

  return {
    RED,
    BLACK,
    K,
    A,
    E,
    H,
    R,
    C,
    P,
    idx,
    rowOf,
    colOf,
    colorOf,
    typeOf,
    makePiece,
    initialPosition,
    fromFen,
    toFen,
    positionKey,
    squareName,
    parseSquare,
    moveToUcci,
    ucciToMove,
    generateMoves,
    legalMoves,
    isLegalMove,
    isAttacked,
    isInCheck,
    makeMove,
    unmakeMove,
    gameStatus,
    perft
  };
});
