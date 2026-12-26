(function (root) {
  'use strict';

  const R = (typeof module === 'object' && module.exports)
    ? require('./rules.js')
    : root.XiangqiRules;

  const MATE = 100000;
  const INF = 1000000;
  const VAL = [0, 10000, 200, 200, 400, 900, 450, 100];

  const LEVELS = {
    easy: { timeMs: 220, maxDepth: 3, noise: 70, blunder: 0.18 },
    normal: { timeMs: 650, maxDepth: 6, noise: 0, blunder: 0 },
    hard: { timeMs: 1800, maxDepth: 12, noise: 0, blunder: 0 },
    hint: { timeMs: 350, maxDepth: 6, noise: 0, blunder: 0 }
  };

  function evaluate(pos, noise) {
    const board = pos.board;
    let score = 0;
    let redAdvisors = 0;
    let redElephants = 0;
    let blackAdvisors = 0;
    let blackElephants = 0;

    for (let i = 0; i < 90; i++) {
      const piece = board[i];
      if (!piece) continue;
      const color = piece >> 4;
      const type = piece & 15;
      let value = VAL[type];
      const row = (i / 9) | 0;
      const col = i % 9;

      if (type === R.P) {
        const advanced = color === R.RED ? 9 - row : row;
        value += advanced * 5;
        value += (4 - Math.abs(col - 4)) * 2;
        if (color === R.RED ? row <= 4 : row >= 5) value += 40;
      } else if (type === R.H) {
        value += (4 - Math.abs(col - 4)) * 6;
        value += (color === R.RED ? 9 - row : row) * 2;
      } else if (type === R.C) {
        value += (4 - Math.abs(col - 4)) * 5;
      } else if (type === R.R) {
        value += (color === R.RED ? 9 - row : row) * 2;
      } else if (type === R.A) {
        if (color === R.RED) redAdvisors++;
        else blackAdvisors++;
      } else if (type === R.E) {
        if (color === R.RED) redElephants++;
        else blackElephants++;
      }

      score += color === R.RED ? value : -value;
    }

    score += (2 - redAdvisors) * 18 + (2 - redElephants) * 12;
    score -= (2 - blackAdvisors) * 18 + (2 - blackElephants) * 12;

    if (noise) score += ((Math.random() * 2 - 1) * noise) | 0;
    return score;
  }

  function createContext(deadline, noise) {
    return {
      nodes: 0,
      aborted: false,
      deadline,
      noise,
      tt: new Map(),
      killers: [],
      history: new Int32Array(16384)
    };
  }

  function storeTT(ctx, key, zhi, depth, score, flag, move) {
    if (ctx.tt.size > 180000) ctx.tt.clear();
    ctx.tt.set(key, { zhi, depth, score, flag, move });
  }

  function orderedMoves(pos, ttMove, ply, ctx, capturesOnly) {
    const moves = R.generateMoves(pos, !!capturesOnly);
    const count = moves.length;
    if (count <= 1) return moves;

    const board = pos.board;
    const scores = new Int32Array(count);
    for (let i = 0; i < count; i++) {
      const move = moves[i];
      const from = move & 127;
      const to = move >> 7;
      const target = board[to];
      let score = 0;
      if (move === ttMove) {
        score = 10000000;
      } else if (target) {
        score = 1000000 + VAL[R.typeOf(target)] * 10 - VAL[R.typeOf(board[from])];
      } else if (ply < ctx.killers.length && ctx.killers[ply] && move === ctx.killers[ply][0]) {
        score = 900000;
      } else if (ply < ctx.killers.length && ctx.killers[ply] && move === ctx.killers[ply][1]) {
        score = 800000;
      } else {
        score = ctx.history[move] || 0;
      }
      scores[i] = score;
    }

    for (let i = 1; i < count; i++) {
      const move = moves[i];
      const score = scores[i];
      let j = i - 1;
      while (j >= 0 && scores[j] < score) {
        moves[j + 1] = moves[j];
        scores[j + 1] = scores[j];
        j--;
      }
      moves[j + 1] = move;
      scores[j + 1] = score;
    }
    return moves;
  }

  function quiesce(pos, alpha, beta, depth, ctx) {
    ctx.nodes++;
    if ((ctx.nodes & 1023) === 0 && Date.now() > ctx.deadline) {
      ctx.aborted = true;
      return 0;
    }

    const side = pos.side;
    const stand = (side === R.RED ? 1 : -1) * evaluate(pos, ctx.noise);
    if (stand >= beta) return beta;
    if (stand > alpha) alpha = stand;
    if (depth <= 0) return alpha;

    const moves = orderedMoves(pos, 0, 0, ctx, true);
    for (let i = 0; i < moves.length; i++) {
      const move = moves[i];
      const undo = R.makeMove(pos, move);
      if (R.isAttacked(pos.board, pos.kings[side], side ^ 1)) {
        R.unmakeMove(pos, undo);
        continue;
      }
      const score = -quiesce(pos, -beta, -alpha, depth - 1, ctx);
      R.unmakeMove(pos, undo);
      if (ctx.aborted) return 0;
      if (score >= beta) return beta;
      if (score > alpha) alpha = score;
    }
    return alpha;
  }

  function alphaBeta(pos, depth, alpha, beta, ply, ctx) {
    ctx.nodes++;
    if ((ctx.nodes & 1023) === 0 && Date.now() > ctx.deadline) {
      ctx.aborted = true;
      return 0;
    }
    if (pos.halfmove >= 120) return 0;

    const side = pos.side;
    const key = pos.zlo;
    let ttMove = 0;
    const entry = ctx.tt.get(key);
    if (entry && entry.zhi === pos.zhi) {
      ttMove = entry.move;
      if (entry.depth >= depth) {
        if (entry.flag === 0) return entry.score;
        if (entry.flag === 1 && entry.score <= alpha) return entry.score;
        if (entry.flag === 2 && entry.score >= beta) return entry.score;
      }
    }

    if (depth <= 0) return quiesce(pos, alpha, beta, 4, ctx);
    if (depth < 6 && R.isInCheck(pos, side)) depth++;

    const moves = orderedMoves(pos, ttMove, ply, ctx, false);
    let bestScore = -INF;
    let bestMove = 0;
    let legal = 0;
    let raisedAlpha = alpha;

    for (let i = 0; i < moves.length; i++) {
      const move = moves[i];
      const from = move & 127;
      const to = move >> 7;
      const isCapture = pos.board[to] !== 0;
      const undo = R.makeMove(pos, move);
      if (R.isAttacked(pos.board, pos.kings[side], side ^ 1)) {
        R.unmakeMove(pos, undo);
        continue;
      }
      legal++;
      const score = -alphaBeta(pos, depth - 1, -beta, -raisedAlpha, ply + 1, ctx);
      R.unmakeMove(pos, undo);
      if (ctx.aborted) return 0;

      if (score > bestScore) {
        bestScore = score;
        bestMove = move;
      }
      if (score > raisedAlpha) raisedAlpha = score;

      if (raisedAlpha >= beta) {
        if (!isCapture) {
          if (ply < 64) {
            if (!ctx.killers[ply]) ctx.killers[ply] = [0, 0];
            if (ctx.killers[ply][0] !== move) {
              ctx.killers[ply][1] = ctx.killers[ply][0];
              ctx.killers[ply][0] = move;
            }
            ctx.history[move] = Math.min(100000, (ctx.history[move] || 0) + depth * depth);
          }
        }
        storeTT(ctx, key, pos.zhi, depth, bestScore, 2, bestMove);
        return bestScore;
      }
    }

    if (legal === 0) return -MATE + ply;

    const flag = bestScore <= alpha ? 1 : 0;
    storeTT(ctx, key, pos.zhi, depth, bestScore, flag, bestMove);
    return bestScore;
  }

  function rootSearch(pos, depth, ctx, previousBest) {
    const side = pos.side;
    const moves = orderedMoves(pos, previousBest, 0, ctx, false);
    const ranked = [];

    for (let i = 0; i < moves.length; i++) {
      const move = moves[i];
      const undo = R.makeMove(pos, move);
      if (R.isAttacked(pos.board, pos.kings[side], side ^ 1)) {
        R.unmakeMove(pos, undo);
        continue;
      }
      // Full window at the root: a narrowed window returns bounds, and a fail-low
      // bound looks exactly like a mate score when compared across root moves.
      const score = -alphaBeta(pos, depth - 1, -INF, INF, 1, ctx);
      R.unmakeMove(pos, undo);
      if (ctx.aborted) break;
      ranked.push({ move, score });
    }

    ranked.sort((a, b) => b.score - a.score);
    return ranked;
  }

  function search(pos, options) {
    const opts = options || {};
    const timeMs = opts.timeMs || 650;
    const maxDepth = opts.maxDepth || 6;
    const started = Date.now();
    const ctx = createContext(started + timeMs, opts.noise || 0);

    const rootMoves = R.legalMoves(pos);
    if (rootMoves.length === 0) {
      return { move: null, score: 0, depth: 0, nodes: 0, timeMs: 0 };
    }

    let ranked = null;
    let completed = 0;
    let best = rootMoves[0];

    for (let depth = 1; depth <= maxDepth; depth++) {
      const result = rootSearch(pos, depth, ctx, best);
      if (ctx.aborted || result.length === 0) break;
      ranked = result;
      completed = depth;
      best = result[0].move;
      if (Math.abs(result[0].score) > MATE - 1000) break;
      if (Date.now() >= ctx.deadline) break;
    }

    if (!ranked) {
      ranked = rootMoves.map((move) => ({ move, score: 0 }));
    }

    let chosen = ranked[0];
    if ((opts.blunder || 0) > 0 && Math.random() < opts.blunder) {
      chosen = { move: rootMoves[(Math.random() * rootMoves.length) | 0], score: 0 };
    } else {
      const near = ranked.filter((item) => ranked[0].score - item.score <= 12);
      if (near.length > 1) chosen = near[(Math.random() * near.length) | 0];
    }

    return {
      move: R.moveToUcci(chosen.move),
      score: ranked[0].score,
      depth: completed,
      nodes: ctx.nodes,
      timeMs: Date.now() - started
    };
  }

  const api = { search, evaluate, LEVELS, MATE };
  if (typeof module === 'object' && module.exports) module.exports = api;
  root.XiangqiEngine = api;
})(typeof self !== 'undefined' ? self : this);
