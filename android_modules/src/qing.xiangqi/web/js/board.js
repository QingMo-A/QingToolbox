/*
 * Board renderer and input.
 *
 * The board owns no game state: it draws whatever position it is handed and reports taps.
 * `pos` is only ever read here, so the caller stays free to replace it on every move.
 *
 * Geometry: 9 files x 10 ranks of intersections. `cell = min(w / 9.24, h / 10.24)` keeps a
 * consistent frame (a piece's radius plus a little air) on any screen, and the board is
 * centred in whatever box it is given.
 *
 * Pieces are pre-rendered into small offscreen canvases: a drag redraws the board at touch
 * rate, and 32 radial gradients per frame is exactly the kind of thing that drops frames on
 * a mid-range phone.
 */
(function (root) {
  'use strict';

  const R = (typeof module === 'object' && module.exports)
    ? require('./rules.js')
    : root.XiangqiRules;

  const FRAME = 1.24; // padding, in cells, split evenly on both sides of each axis
  const PIECE_R = 0.455;

  const COLOR = {
    woodTop: '#F0D8A8',
    woodBottom: '#DFC088',
    woodEdge: '#B7924F',
    woodGrain: 'rgba(150, 112, 58, 0.10)',
    line: '#8A6A3C',
    river: 'rgba(120, 88, 44, 0.74)',
    pieceTop: '#FFF9EC',
    pieceBottom: '#EFDDB8',
    pieceShadow: 'rgba(60, 40, 12, 0.26)',
    red: '#B3543A',
    black: '#2A2E36',
    select: '#2F7FBF',
    selectionFill: 'rgba(47, 127, 191, 0.12)',
    target: 'rgba(47, 127, 191, 0.58)',
    lastMove: 'rgba(120, 96, 56, 0.88)',
    hint: '#C8871F',
    check: '#C8322F'
  };

  const GLYPH = {
    0: { 1: '帅', 2: '仕', 3: '相', 4: '马', 5: '车', 6: '炮', 7: '兵' },
    1: { 1: '将', 2: '士', 3: '象', 4: '马', 5: '车', 6: '炮', 7: '卒' }
  };

  function distance(ax, ay, bx, by) {
    const dx = ax - bx;
    const dy = ay - by;
    return Math.sqrt(dx * dx + dy * dy);
  }

  function create(canvas, handlers) {
    const ctx = canvas.getContext('2d');
    const emit = handlers || {};

    const view = {
      pos: null,
      flip: false,
      cell: 40,
      x0: 0,
      y0: 0,
      width: 0,
      height: 0,
      wood: null
    };

    const ui = {
      selection: -1,
      targets: [],
      lastFrom: -1,
      lastTo: -1,
      hintFrom: -1,
      hintTo: -1,
      checkSquare: -1,
      drag: null,
      anim: null,
      interactive: true,
      ready: false
    };

    const sprites = new Map();
    let dirty = true;
    let rafId = 0;
    const dpr = Math.min(root.devicePixelRatio || 1, 3);

    function markDirty() {
      dirty = true;
      if (!rafId) rafId = root.requestAnimationFrame(frame);
    }

    /**
     * Land the piece and resolve the pending promise.
     *
     * This runs either from the animation loop or from the watchdog timer below. A move's
     * completion must never depend on frames being produced: a backgrounded page or a WebView
     * with no compositor stops requestAnimationFrame entirely, and the game would then wait
     * forever for an animation that cannot finish.
     */
    function finishAnimation() {
      if (!ui.anim) return;
      const done = ui.anim.resolve;
      if (ui.anim.timer) clearTimeout(ui.anim.timer);
      ui.anim = null;
      markDirty();
      if (done) done();
    }

    function frame() {
      rafId = 0;
      if (ui.anim) {
        const t = Math.min(1, (Date.now() - ui.anim.started) / ui.anim.duration);
        const eased = t < 0.5 ? 2 * t * t : 1 - Math.pow(-2 * t + 2, 2) / 2;
        ui.anim.x = ui.anim.fromX + (ui.anim.toX - ui.anim.fromX) * eased;
        ui.anim.y = ui.anim.fromY + (ui.anim.toY - ui.anim.fromY) * eased;
        dirty = true;
        if (t >= 1) {
          // The caller swaps the position in the promise continuation, which runs before the
          // next frame; drawing here would flash the piece back to its origin square.
          finishAnimation();
          return;
        }
      }
      if (dirty) draw();
      if (ui.anim) rafId = root.requestAnimationFrame(frame);
    }

    /* ---------------------------------------------------------------- geometry */

    /**
     * The box the board has to fit into.
     *
     * Measured from the wrapper, not from the canvas: the canvas is sized *from* this number,
     * so measuring the canvas would close a feedback loop. If the wrapper reports nothing —
     * a collapsed column, an ancestor still display:none — fall back to the viewport, because
     * a board drawn slightly too large beats a page that looks broken.
     */
    function hostBox() {
      const host = canvas.parentElement;
      const width = host ? host.clientWidth : 0;
      const height = host ? host.clientHeight : 0;
      if (width >= 40 && height >= 40) return { width, height };

      const viewWidth = root.innerWidth || 0;
      const viewHeight = root.innerHeight || 0;
      if (viewWidth >= 40 && viewHeight >= 40) {
        return { width: viewWidth, height: Math.max(120, viewHeight * 0.62) };
      }
      return { width: 0, height: 0 };
    }

    function layout() {
      const host = canvas.parentElement;
      // Decided before the rescue below, because the rescue is what makes the wrapper measurable.
      const collapsed = !host || host.clientHeight < 40;
      const box = hostBox();
      if (box.width < 40 || box.height < 40) {
        ui.ready = false;
        return false;
      }

      // The wrapper measured nothing, so the box above came from the viewport. Pin a real height
      // on it before drawing: a canvas centred inside a zero-height flex item straddles the line
      // and is clipped by the page, which looks exactly like "the board never appeared".
      // Resizing the wrapper re-enters this function once, then reports a height and stops.
      if (collapsed && host) host.style.minHeight = box.height + 'px';

      const cell = Math.min(box.width / (8 + FRAME), box.height / (9 + FRAME));
      const cssWidth = Math.round((8 + FRAME) * cell);
      const cssHeight = Math.round((9 + FRAME) * cell);

      view.cell = cell;
      view.width = cssWidth;
      view.height = cssHeight;
      view.x0 = (cssWidth - 8 * cell) / 2;
      view.y0 = (cssHeight - 9 * cell) / 2;

      // Explicit pixels: the canvas no longer depends on aspect-ratio or a percentage width.
      const cssW = cssWidth + 'px';
      const cssH = cssHeight + 'px';
      if (canvas.style.width !== cssW) canvas.style.width = cssW;
      if (canvas.style.height !== cssH) canvas.style.height = cssH;

      const backingW = Math.max(1, Math.round(cssWidth * dpr));
      const backingH = Math.max(1, Math.round(cssHeight * dpr));
      if (canvas.width !== backingW) canvas.width = backingW;
      if (canvas.height !== backingH) canvas.height = backingH;

      ui.ready = true;
      view.wood = null;
      sprites.clear();
      // Paint now rather than waiting for a frame: requestAnimationFrame is throttled in a
      // backgrounded WebView, and the board should not appear blank until the page is shown.
      draw();
      return true;
    }

    function pointOf(square) {
      const row = R.rowOf(square);
      const col = R.colOf(square);
      const r = view.flip ? 9 - row : row;
      const c = view.flip ? 8 - col : col;
      return { x: view.x0 + c * view.cell, y: view.y0 + r * view.cell };
    }

    function squareAt(px, py) {
      const cell = view.cell;
      const c = Math.round((px - view.x0) / cell);
      const r = Math.round((py - view.y0) / cell);
      if (c < 0 || c > 8 || r < 0 || r > 9) return -1;
      const cx = view.x0 + c * cell;
      const cy = view.y0 + r * cell;
      if (distance(px, py, cx, cy) > cell * 0.62) return -1;
      const row = view.flip ? 9 - r : r;
      const col = view.flip ? 8 - c : c;
      return R.idx(row, col);
    }

    /* ----------------------------------------------------------------- drawing */

    function roundRect(g, x, y, w, h, r) {
      g.beginPath();
      g.moveTo(x + r, y);
      g.lineTo(x + w - r, y);
      g.quadraticCurveTo(x + w, y, x + w, y + r);
      g.lineTo(x + w, y + h - r);
      g.quadraticCurveTo(x + w, y + h, x + w - r, y + h);
      g.lineTo(x + r, y + h);
      g.quadraticCurveTo(x, y + h, x, y + h - r);
      g.lineTo(x, y + r);
      g.quadraticCurveTo(x, y, x + r, y);
      g.closePath();
    }

    /** The wooden panel hugs the grid, so a wide or tall canvas never stretches it. */
    function frameRect() {
      const cell = view.cell;
      const pad = (FRAME / 2) * cell;
      return {
        x: view.x0 - pad,
        y: view.y0 - pad,
        w: 8 * cell + pad * 2,
        h: 9 * cell + pad * 2
      };
    }

    function buildWood(rect) {
      const radius = Math.max(8, view.cell * 0.22);
      const off = document.createElement('canvas');
      off.width = Math.max(1, Math.round(rect.w * dpr));
      off.height = Math.max(1, Math.round(rect.h * dpr));
      const g = off.getContext('2d');
      g.setTransform(dpr, 0, 0, dpr, 0, 0);

      const w = rect.w;
      const h = rect.h;
      const grad = g.createLinearGradient(0, 0, w * 0.35, h);
      grad.addColorStop(0, COLOR.woodTop);
      grad.addColorStop(1, COLOR.woodBottom);
      roundRect(g, 1, 1, w - 2, h - 2, radius);
      g.fillStyle = grad;
      g.fill();
      g.strokeStyle = COLOR.woodEdge;
      g.lineWidth = 1;
      g.stroke();

      g.save();
      roundRect(g, 2, 2, w - 4, h - 4, radius);
      g.clip();
      g.strokeStyle = COLOR.woodGrain;
      g.lineWidth = 1;
      const step = Math.max(9, view.cell * 0.26);
      for (let y = 4; y < h; y += step) {
        g.beginPath();
        g.moveTo(0, y);
        g.bezierCurveTo(w * 0.3, y + 2.2, w * 0.65, y - 2.2, w, y + 0.8);
        g.stroke();
      }
      g.restore();
      return off;
    }

    function drawWood() {
      const rect = frameRect();
      const key = Math.round(rect.w) + 'x' + Math.round(rect.h);
      if (!view.wood || view.wood.key !== key) {
        view.wood = { key, canvas: buildWood(rect) };
      }
      ctx.drawImage(view.wood.canvas, rect.x, rect.y, rect.w, rect.h);
    }

    function gx(col) {
      return view.x0 + col * view.cell;
    }

    function gy(row) {
      return view.y0 + row * view.cell;
    }

    function drawGrid() {
      const cell = view.cell;
      ctx.strokeStyle = COLOR.line;
      ctx.lineWidth = Math.max(1, cell * 0.024);
      ctx.lineCap = 'round';

      for (let r = 0; r < 10; r++) {
        ctx.beginPath();
        ctx.moveTo(gx(0), gy(r));
        ctx.lineTo(gx(8), gy(r));
        ctx.stroke();
      }

      // Files: the outer two run the full height, the inner seven stop at the river.
      for (let c = 0; c < 9; c++) {
        ctx.beginPath();
        if (c === 0 || c === 8) {
          ctx.moveTo(gx(c), gy(0));
          ctx.lineTo(gx(c), gy(9));
        } else {
          ctx.moveTo(gx(c), gy(0));
          ctx.lineTo(gx(c), gy(4));
          ctx.moveTo(gx(c), gy(5));
          ctx.lineTo(gx(c), gy(9));
        }
        ctx.stroke();
      }

      ctx.beginPath();
      ctx.moveTo(gx(3), gy(0));
      ctx.lineTo(gx(5), gy(2));
      ctx.moveTo(gx(5), gy(0));
      ctx.lineTo(gx(3), gy(2));
      ctx.moveTo(gx(3), gy(7));
      ctx.lineTo(gx(5), gy(9));
      ctx.moveTo(gx(5), gy(7));
      ctx.lineTo(gx(3), gy(9));
      ctx.stroke();

      // Position marks beside the cannon and pawn starting points.
      const marks = [
        [2, 1], [2, 7], [7, 1], [7, 7],
        [3, 0], [3, 2], [3, 4], [3, 6], [3, 8],
        [6, 0], [6, 2], [6, 4], [6, 6], [6, 8]
      ];
      const tick = cell * 0.16;
      const gap = cell * 0.1;
      ctx.lineWidth = Math.max(1, cell * 0.028);
      for (let i = 0; i < marks.length; i++) {
        const r = marks[i][0];
        const c = marks[i][1];
        for (let sx = -1; sx <= 1; sx += 2) {
          for (let sy = -1; sy <= 1; sy += 2) {
            if (c === 0 && sx < 0) continue;
            if (c === 8 && sx > 0) continue;
            const x = gx(c) + sx * gap;
            const y = gy(r) + sy * gap;
            ctx.beginPath();
            ctx.moveTo(x + sx * tick, y);
            ctx.lineTo(x, y);
            ctx.lineTo(x, y + sy * tick);
            ctx.stroke();
          }
        }
      }
    }

    function drawRiverText() {
      const cell = view.cell;
      const y = (gy(4) + gy(5)) / 2;
      ctx.save();
      ctx.fillStyle = COLOR.river;
      ctx.font = `600 ${cell * 0.5}px "Noto Serif SC", "Songti SC", "Noto Sans SC", serif`;
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      ctx.fillText(view.flip ? '汉 界' : '楚 河', gx(2), y);
      ctx.fillText(view.flip ? '楚 河' : '汉 界', gx(6), y);
      ctx.restore();
    }

    function pieceSprite(piece, radius) {
      const size = Math.round(radius);
      const key = piece + ':' + size;
      let sprite = sprites.get(key);
      if (sprite) return sprite;

      const rDev = size * dpr;
      const pad = Math.ceil(rDev * 0.22);
      const side = Math.ceil(rDev * 2 + pad * 2);
      const off = document.createElement('canvas');
      off.width = side;
      off.height = side;
      const g = off.getContext('2d');
      const cx = side / 2;
      const cy = side / 2;

      const red = R.colorOf(piece) === R.RED;
      const ink = red ? COLOR.red : COLOR.black;

      g.beginPath();
      g.arc(cx, cy + rDev * 0.09, rDev, 0, Math.PI * 2);
      g.fillStyle = COLOR.pieceShadow;
      g.fill();

      const grad = g.createRadialGradient(
        cx - rDev * 0.35, cy - rDev * 0.4, rDev * 0.15,
        cx, cy, rDev
      );
      grad.addColorStop(0, COLOR.pieceTop);
      grad.addColorStop(1, COLOR.pieceBottom);
      g.beginPath();
      g.arc(cx, cy, rDev, 0, Math.PI * 2);
      g.fillStyle = grad;
      g.fill();

      g.strokeStyle = ink;
      g.lineWidth = Math.max(1, rDev * 0.075);
      g.beginPath();
      g.arc(cx, cy, rDev * 0.97, 0, Math.PI * 2);
      g.stroke();

      g.globalAlpha = 0.45;
      g.lineWidth = Math.max(1, rDev * 0.045);
      g.beginPath();
      g.arc(cx, cy, rDev * 0.83, 0, Math.PI * 2);
      g.stroke();
      g.globalAlpha = 1;

      g.fillStyle = ink;
      g.font = `600 ${rDev * 1.06}px "Noto Sans SC", "Source Han Sans SC", "PingFang SC", sans-serif`;
      g.textAlign = 'center';
      g.textBaseline = 'middle';
      g.fillText(GLYPH[R.colorOf(piece)][R.typeOf(piece)] || '?', cx, cy + rDev * 0.04);

      sprite = { canvas: off, css: side / dpr };
      if (sprites.size > 96) sprites.clear();
      sprites.set(key, sprite);
      return sprite;
    }

    function drawPiece(piece, x, y, scale, alpha) {
      const radius = view.cell * PIECE_R * (scale || 1);
      if (radius < 2) return;
      const sprite = pieceSprite(piece, radius);
      ctx.save();
      if (alpha !== undefined) ctx.globalAlpha = alpha;
      ctx.drawImage(sprite.canvas, x - sprite.css / 2, y - sprite.css / 2, sprite.css, sprite.css);
      ctx.restore();
    }

    function drawFrame(square, color, inset, weight) {
      const p = pointOf(square);
      const cell = view.cell;
      const s = cell * (PIECE_R + (inset === undefined ? 0.07 : inset));
      ctx.save();
      ctx.strokeStyle = color;
      ctx.lineWidth = weight || Math.max(2, cell * 0.055);
      ctx.lineCap = 'round';
      const arm = s * 0.44;
      const corners = [[-1, -1], [1, -1], [-1, 1], [1, 1]];
      for (let i = 0; i < corners.length; i++) {
        const sx = corners[i][0];
        const sy = corners[i][1];
        ctx.beginPath();
        ctx.moveTo(p.x + sx * s, p.y + sy * (s - arm));
        ctx.lineTo(p.x + sx * s, p.y + sy * s);
        ctx.lineTo(p.x + sx * (s - arm), p.y + sy * s);
        ctx.stroke();
      }
      ctx.restore();
    }

    function drawMarks() {
      const cell = view.cell;
      if (ui.lastFrom >= 0 && ui.lastTo >= 0) {
        const weight = Math.max(1.5, cell * 0.04);
        drawFrame(ui.lastFrom, COLOR.lastMove, 0.1, weight);
        drawFrame(ui.lastTo, COLOR.lastMove, 0.1, weight);
      }
      if (ui.checkSquare >= 0) {
        const p = pointOf(ui.checkSquare);
        ctx.save();
        ctx.strokeStyle = COLOR.check;
        ctx.lineWidth = Math.max(2, cell * 0.06);
        ctx.beginPath();
        ctx.arc(p.x, p.y, cell * (PIECE_R + 0.04), 0, Math.PI * 2);
        ctx.stroke();
        ctx.restore();
      }
      if (ui.hintFrom >= 0 && ui.hintTo >= 0) {
        drawFrame(ui.hintFrom, COLOR.hint);
        const to = pointOf(ui.hintTo);
        ctx.save();
        ctx.strokeStyle = COLOR.hint;
        ctx.lineWidth = Math.max(2, cell * 0.05);
        ctx.setLineDash([cell * 0.16, cell * 0.11]);
        ctx.beginPath();
        ctx.arc(to.x, to.y, cell * (PIECE_R + 0.08), 0, Math.PI * 2);
        ctx.stroke();
        ctx.restore();
      }
      if (ui.selection >= 0) {
        const p = pointOf(ui.selection);
        ctx.save();
        ctx.fillStyle = COLOR.selectionFill;
        ctx.beginPath();
        ctx.arc(p.x, p.y, cell * (PIECE_R + 0.06), 0, Math.PI * 2);
        ctx.fill();
        ctx.restore();
        drawFrame(ui.selection, COLOR.select);
      }
    }

    function drawTargets() {
      const cell = view.cell;
      for (let i = 0; i < ui.targets.length; i++) {
        const square = ui.targets[i];
        const p = pointOf(square);
        ctx.save();
        if (view.pos && view.pos.board[square]) {
          ctx.strokeStyle = COLOR.target;
          ctx.lineWidth = Math.max(2, cell * 0.055);
          ctx.beginPath();
          ctx.arc(p.x, p.y, cell * (PIECE_R + 0.06), 0, Math.PI * 2);
          ctx.stroke();
        } else {
          ctx.fillStyle = COLOR.target;
          ctx.beginPath();
          ctx.arc(p.x, p.y, cell * 0.12, 0, Math.PI * 2);
          ctx.fill();
        }
        ctx.restore();
      }
    }

    function drawPieces() {
      const pos = view.pos;
      if (!pos) return;
      const hidden = ui.anim ? ui.anim.from : -1;
      const dragging = ui.drag && ui.drag.moved ? ui.drag.square : -1;
      for (let i = 0; i < 90; i++) {
        const piece = pos.board[i];
        if (!piece || i === hidden || i === dragging) continue;
        const p = pointOf(i);
        drawPiece(piece, p.x, p.y);
      }
    }

    function drawFloating() {
      if (ui.anim) drawPiece(ui.anim.piece, ui.anim.x, ui.anim.y);
      if (ui.drag && ui.drag.moved && view.pos) {
        const piece = view.pos.board[ui.drag.square];
        if (piece) drawPiece(piece, ui.drag.x, ui.drag.y, 1.08);
      }
    }

    function draw() {
      if (!ui.ready) return;
      dirty = false;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, view.width, view.height);
      drawWood();
      drawGrid();
      drawRiverText();
      drawMarks();
      drawTargets();
      drawPieces();
      drawFloating();
    }

    /* ------------------------------------------------------------------ input */

    function localPoint(event) {
      const rect = canvas.getBoundingClientRect();
      return { x: event.clientX - rect.left, y: event.clientY - rect.top };
    }

    /** Ask the caller about a square; a falsy return means "not mine to pick up". */
    function select(square) {
      if (!emit.onSelect) return true;
      return emit.onSelect(square) !== false;
    }

    function clearSelection() {
      ui.selection = -1;
      ui.targets = [];
      markDirty();
    }

    function onDown(event) {
      if (!ui.interactive || ui.anim) return;
      event.preventDefault();
      const point = localPoint(event);
      const square = squareAt(point.x, point.y);
      if (square < 0) {
        if (ui.selection >= 0) clearSelection();
        return;
      }
      if (ui.selection >= 0 && ui.targets.indexOf(square) >= 0) {
        if (emit.onMove) emit.onMove(ui.selection, square);
        return;
      }
      if (ui.selection === square) {
        clearSelection();
        return;
      }
      if (!select(square)) return;
      ui.drag = {
        square,
        x: point.x,
        y: point.y,
        originX: point.x,
        originY: point.y,
        moved: false
      };
      markDirty();
    }

    function onMove(event) {
      if (!ui.drag) return;
      const point = localPoint(event);
      if (!ui.drag.moved) {
        if (distance(point.x, point.y, ui.drag.originX, ui.drag.originY) < view.cell * 0.18) return;
        ui.drag.moved = true;
      }
      ui.drag.x = point.x;
      ui.drag.y = point.y;
      markDirty();
    }

    function onUp(event) {
      const drag = ui.drag;
      if (!drag) return;
      ui.drag = null;
      if (!drag.moved) {
        markDirty();
        return;
      }
      const point = localPoint(event);
      const target = squareAt(point.x, point.y);
      if (target >= 0 && target !== drag.square && ui.targets.indexOf(target) >= 0) {
        if (emit.onMove) emit.onMove(drag.square, target);
      } else {
        markDirty();
      }
    }

    function onCancel() {
      if (!ui.drag) return;
      ui.drag = null;
      markDirty();
    }

    canvas.addEventListener('pointerdown', onDown);
    canvas.addEventListener('pointermove', onMove);
    canvas.addEventListener('pointerup', onUp);
    canvas.addEventListener('pointercancel', onCancel);

    // Observe the wrapper, never the canvas: layout() writes the canvas size, so watching the
    // canvas would retrigger itself on every fit.
    const host = canvas.parentElement || canvas;
    if (root.ResizeObserver) {
      new root.ResizeObserver(() => layout()).observe(host);
    }
    root.addEventListener('resize', layout);
    root.addEventListener('orientationchange', () => setTimeout(layout, 120));

    const api = {
      layout,
      redraw: markDirty,
      setPosition(pos) {
        view.pos = pos;
        markDirty();
      },
      setFlip(flip) {
        view.flip = !!flip;
        markDirty();
      },
      setInteractive(value) {
        ui.interactive = !!value;
        if (!value) clearSelection();
      },
      setSelection(square, targets) {
        ui.selection = square === undefined ? -1 : square;
        ui.targets = targets || [];
        markDirty();
      },
      setLastMove(from, to) {
        ui.lastFrom = from === undefined ? -1 : from;
        ui.lastTo = to === undefined ? -1 : to;
        markDirty();
      },
      setHint(from, to) {
        ui.hintFrom = from === undefined ? -1 : from;
        ui.hintTo = to === undefined ? -1 : to;
        markDirty();
      },
      setCheck(square) {
        ui.checkSquare = square === undefined ? -1 : square;
        markDirty();
      },
      clearHint() {
        ui.hintFrom = -1;
        ui.hintTo = -1;
        markDirty();
      },
      /** Animate a piece from one square to another; resolves when it lands. */
      playMove(from, to, duration) {
        if (!view.pos) return Promise.resolve();
        const piece = view.pos.board[from];
        if (!piece) return Promise.resolve();
        const a = pointOf(from);
        const b = pointOf(to);
        const span = duration || 130;
        return new Promise((resolve) => {
          if (ui.anim) finishAnimation();
          ui.anim = {
            from,
            to,
            piece,
            fromX: a.x,
            fromY: a.y,
            toX: b.x,
            toY: b.y,
            x: a.x,
            y: a.y,
            started: Date.now(),
            duration: span,
            resolve
          };
          ui.anim.timer = setTimeout(finishAnimation, span + 150);
          markDirty();
        });
      },
      geometry() {
        return { cell: view.cell, width: view.width, height: view.height, flip: view.flip };
      }
    };

    layout();
    // The first measurement can land before the shell has settled its insets, so fit twice more.
    setTimeout(layout, 60);
    setTimeout(layout, 300);
    return api;
  }

  const api = { create };
  if (typeof module === 'object' && module.exports) module.exports = api;
  root.XiangqiBoard = api;
})(typeof self !== 'undefined' ? self : this);
