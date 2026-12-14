// The item page's grade rules (crates/eqldb-web/js/grade.js), run under node
// against readings that pin them down. Nothing in cargo can execute the
// script, and a slider that drifts from the game is silent: it just shows a
// plausible number.
//
//   node tools/check-grade.js
'use strict';
const R = require('../crates/eqldb-web/js/grade.js');

let failed = 0;
function is(what, got, want) {
  if (got !== want) {
    failed++;
    console.error(`    grade: ${what}: got ${got}, the game shows ${want}`);
  }
}

// +11, the one tooltip on hand: Belt of the Four Winds, experience 2048
// (EQL_PARSER, 10 Dec 2026, from the user's screenshot). Base STR 12, STA 12,
// AGI 6, DEX 6, AC 5, MR 5, haste 41, weight 2.0, no SV Void, no heroics.
const X = 110;
is('Belt +11 STR', R.stat(12, X), 25);
is('Belt +11 heroic STR', R.stat(0, X) + R.exalted(12, X), 2);
is('Belt +11 STA', R.stat(12, X), 25);
is('Belt +11 AGI', R.stat(6, X), 17);
is('Belt +11 heroic AGI', R.stat(0, X) + R.exalted(6, X), 1);
is('Belt +11 DEX', R.stat(6, X), 17);
is('Belt +11 AC', R.stat(5, X) + R.exalted(5, X), 17);
is('Belt +11 SV Magic', R.stat(5, X) + R.exalted(5, X), 17);
is('Belt +11 haste', R.haste(41, X), 57);
is('Belt +11 SV Void', R.void(0, 6, X), 13);
is('Belt +11 weight', R.weight(2.0, X), 0.1);

// Below +11 there is no Exaltation.
is('no exaltation at +10', R.exalted(12, 100), 0);
is('haste at +10', R.haste(41, 100), 51);

// Haste is +1 a grade, not ten per cent: Monsoon, Sword of the Swiftwind.
is('Monsoon +3 haste', R.haste(36, 30), 39);
is('Monsoon +4 haste', R.haste(36, 40), 40);
// A small penalty shrinks by one a grade: Cudgel of the Fool INT.
is('Cudgel +1 INT', R.stat(-10, 10), -9);
is('Cudgel +2 INT', R.stat(-10, 20), -8);
// A large one by ten per cent of itself, and never past zero.
is('INT -20 at +2', R.stat(-20, 20), -16);
is('a penalty stops at zero', R.stat(-3, 100), 0);
// A big stat takes its ten per cent: Dagas HP.
is('HP 100 at +3 and a half', R.stat(100, 35), 135);
// SV Void grows only on an item with two positive stats.
is('SV Void, one qualifier', R.void(0, 1, 50), 0);
is('SV Void, two qualifiers', R.void(0, 2, 50), 5);
// Regens: +1 a grade, and none from nothing.
is('HP Regen 3 at +4', R.regen(3, 40), 7);
is('no regen from nothing', R.regen(0, 40), 0);
// Damage: ten per cent, no floor; Exaltation adds a fifth, rounded.
is('damage 7 at +1', R.dmg(7, 10), 7);
is('damage 58 at +11', R.dmg(58, X), 58 + 63 + 12);
// Weight: Fangol 8.0 reads 0.8 at +10.
is('Fangol +10 weight', R.weight(8.0, 100), 0.8);

if (failed) {
  console.error(`    grade: ${failed} rule(s) disagree with the game`);
  process.exit(1);
}
console.log('    grade: the slider agrees with every reading it is checked against');
