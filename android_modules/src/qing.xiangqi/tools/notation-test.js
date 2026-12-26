const path = require('path');
const R = require(path.join(__dirname, '..', 'web', 'js', 'rules.js'));
const N = require(path.join(__dirname, '..', 'web', 'js', 'notation.js'));

let failures = 0;
function check(label, actual, expected) {
  const ok = actual === expected;
  if (!ok) failures++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${label} -> ${actual}${ok ? '' : ' (expected ' + expected + ')'}`);
}

function play(fen, from, to) {
  const pos = R.fromFen(fen);
  const move = R.ucciToMove(from + to);
  if (!move) throw new Error('bad move ' + from + to);
  const text = N.describe(pos, move);
  R.makeMove(pos, move);
  return { text, pos };
}

// Opening moves from the initial array.
const start = R.toFen(R.initialPosition());
const seq = [
  ['h2e2', '炮二平五'],
  ['h9g7', '马8进7'],
  ['h0g2', '马二进三'],
  ['i9h9', '车9平8'],
  ['b0c2', '马八进七'],
  ['b9c7', '马2进3'],
  ['g3g4', '兵三进一'],
  ['g6g5', '卒7进1'],
  ['c3c4', '兵七进一'],
  ['c6c5', '卒3进1']
];

let pos = R.initialPosition();
for (const [ucci, expected] of seq) {
  const move = R.ucciToMove(ucci);
  check(ucci, N.describe(pos, move), expected);
  R.makeMove(pos, move);
}
console.log('after opening sequence FEN:', R.toFen(pos));

// Disambiguation: two rooks on the same file -> 前/后.
check(
  'two rooks same file, front',
  N.describe(R.fromFen('4k4/9/9/9/9/9/9/9/R8/R8 w - - 0 1'), R.ucciToMove('a1a5')),
  '前车进四'
);
check(
  'two rooks same file, back',
  N.describe(R.fromFen('4k4/9/9/9/9/9/9/9/R8/R8 w - - 0 1'), R.ucciToMove('a0a5')),
  '后车进五'
);
check(
  'two cannons different files keep the file number',
  N.describe(R.fromFen('4k4/9/9/9/9/9/9/9/1C7/8C w - - 0 1'), R.ucciToMove('i0f0')),
  '炮一平四'
);
check(
  'black pawn uses arabic digits',
  N.describe(R.fromFen('4k4/9/9/9/4p4/9/9/9/9/3K5 b - - 0 1'), R.ucciToMove('e5e4')),
  '卒5进1'
);
check(
  'advisor named by destination file',
  N.describe(R.fromFen('4k4/9/9/9/9/9/9/9/9/3AK4 w - - 0 1'), R.ucciToMove('d0e1')),
  '仕六进五'
);
check(
  'king step uses rank distance',
  N.describe(R.fromFen('4k4/9/9/9/9/9/9/9/9/4K4 w - - 0 1'), R.ucciToMove('e0e1')),
  '帅五进一'
);

console.log(failures === 0 ? 'ALL OK' : `${failures} FAILED`);
process.exitCode = failures === 0 ? 0 : 1;
