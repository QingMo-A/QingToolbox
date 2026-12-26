const path = require('path');
const R = require(path.join(__dirname, '..', 'web', 'js', 'rules.js'));

const pos = R.initialPosition();
const expected = [1, 44, 1920, 79666, 3290240];
const maxDepth = Number(process.argv[2] || 3);
let failed = false;

for (let depth = 1; depth <= maxDepth; depth++) {
  const started = Date.now();
  const count = R.perft(pos, depth);
  const elapsed = Date.now() - started;
  const ok = count === expected[depth];
  if (!ok) failed = true;
  console.log(`perft(${depth}) = ${count}  expected ${expected[depth]}  ${ok ? 'OK' : 'FAIL'}  ${elapsed}ms`);
}

const fen = R.toFen(pos);
console.log('FEN:', fen);
const roundTrip = R.toFen(R.fromFen(fen));
console.log('FEN round-trip:', roundTrip === fen ? 'OK' : 'FAIL');
if (roundTrip !== fen) failed = true;

const key = R.positionKey(pos);
console.log('key:', key);

process.exit(failed ? 1 : 0);
