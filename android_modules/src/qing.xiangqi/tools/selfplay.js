const path = require('path');
const R = require(path.join(__dirname, '..', 'web', 'js', 'rules.js'));
const E = require(path.join(__dirname, '..', 'web', 'js', 'engine.js'));

function assert(condition, message) {
  if (!condition) {
    console.error('FAIL: ' + message);
    process.exitCode = 1;
    return false;
  }
  return true;
}

// There is more than one mate in this position, so the assertion checks the
// consequence (black has no legal reply) instead of a hard-coded move.
function matesInOne(fen) {
  const pos = R.fromFen(fen);
  const moves = R.legalMoves(pos).filter((move) => {
    const undo = R.makeMove(pos, move);
    const status = R.gameStatus(pos);
    R.unmakeMove(pos, undo);
    return status.over && status.winner === R.RED;
  });
  return moves.map(R.moveToUcci);
}

function mateInOne() {
  const fen = '4k4/R8/R8/9/9/9/9/9/9/3K5 w - - 0 1';
  const expected = matesInOne(fen);
  const pos = R.fromFen(fen);
  const result = E.search(pos, { timeMs: 800, maxDepth: 4 });
  console.log('mate-in-1 available:', expected.join(' '));
  console.log('mate-in-1 engine:', result);
  assert(expected.length > 0, 'test position should have a mate in one');
  assert(
    expected.indexOf(result.move) >= 0,
    `engine should pick one of the mating moves ${expected.join('/')}, got ${result.move}`
  );
  assert(result.score > E.MATE - 100, `mate score expected, got ${result.score}`);
}

function selfPlay(level, plies) {
  const pos = R.initialPosition();
  const budget = E.LEVELS[level].timeMs;
  let totalNodes = 0;
  let totalTime = 0;
  let slowest = 0;
  const started = Date.now();
  for (let ply = 0; ply < plies; ply++) {
    const status = R.gameStatus(pos);
    if (status.over) {
      console.log(`[${level}] game over at ply ${ply}:`, status);
      break;
    }
    const legal = R.legalMoves(pos);
    const legalUcci = new Set(legal.map(R.moveToUcci));
    const result = E.search(pos, Object.assign({}, E.LEVELS[level]));
    totalNodes += result.nodes;
    totalTime += result.timeMs;
    slowest = Math.max(slowest, result.timeMs);
    if (!result.move || !legalUcci.has(result.move)) {
      console.error(`illegal engine move at ply ${ply}:`, result.move, 'legal:', [...legalUcci].join(' '));
      process.exitCode = 1;
      return;
    }
    const move = R.ucciToMove(result.move);
    R.makeMove(pos, move);
    process.stdout.write(`${result.move}(d${result.depth}/${result.timeMs}ms) `);
  }
  const elapsed = Date.now() - started;
  console.log(
    `\n[${level}] ${plies} plies, ${elapsed}ms wall, ${totalNodes} nodes, ` +
      `${totalTime}ms thinking (budget ${budget}ms/ply, slowest ${slowest}ms)`
  );
  // Time control is the only guarantee the UI can rely on, so assert it here:
  // a single search may not blow far past its budget.
  assert(slowest <= budget * 1.6 + 120, `[${level}] slowest search ${slowest}ms exceeded budget ${budget}ms`);
}

mateInOne();
selfPlay('easy', 12);
selfPlay('normal', 20);
