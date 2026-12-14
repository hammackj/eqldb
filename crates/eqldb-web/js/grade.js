(function () {
  // The grade rules, as the Legends client applies them (read from
  // eqgame.exe of 2026-12-09 by EQL_PARSER, 10 Dec, and checked against the
  // graded readings on file: 1,238 of 1,257 values, where 12 of the misses
  // are one Engineer's Ring reading with every stat blank).
  //
  // The server sends every copy with its base stats; the client adds the
  // bonus from the copy's experience. G = log2(exp), a float, so +N runs
  // from G = N to just under N+1. The slider's pct is 10·G, 0..110. Every
  // result is truncated toward zero.
  //
  // +11 is Exaltation: the item holds a copy of itself, and on top of the
  // grade bonus adds a fifth of the copy's base values (see `exalted`).
  //
  // Pure functions first, so tools/check-grade.js can run them under node.
  var R = {};

  // Grade bonus for an ordinary stat: the seven attributes, the five
  // resists, HP, mana, endurance, AC, and the heroic numbers. At least G,
  // else ten per cent of itself per grade. A penalty shrinks by the same
  // amount and stops at zero -- it never becomes a bonus.
  R.stat = function (v, pct) {
    if (pct === 0 || v === 0) return v;
    var g = pct / 10;
    if (v > 0) return v + Math.trunc(Math.max(g, pct * v / 100));
    return v + Math.trunc(Math.min(-v, Math.max(g, -pct * v / 100)));
  };
  // Regeneration: +G on any that is there at all.
  R.regen = function (v, pct) {
    return v === 0 ? v : v + Math.trunc(pct / 10);
  };
  // Haste: +G when there is some, and +5 more at +11.
  R.haste = function (v, pct) {
    if (v <= 0) return v;
    return v + Math.trunc(pct / 10) + (pct >= 110 ? 5 : 0);
  };
  // SV Void: +G, even from nothing, but only on an item with at least two
  // positive stats, resists, HP, mana, endurance, haste or regens (`q`,
  // counted on the server). +11 adds 2 regardless.
  R.void = function (v, q, pct) {
    return v + (q >= 2 ? Math.trunc(pct / 10) : 0) + (pct >= 110 ? 2 : 0);
  };
  // Weapon damage: ten per cent per grade with no floor, and a fifth of
  // the base, rounded, at +11.
  R.dmg = function (v, pct) {
    return v + Math.trunc(pct * v / 100) + (pct >= 110 ? Math.round(0.2 * v) : 0);
  };
  // Weight: falls by 9% of itself per grade, to the tenth. The reduction
  // is truncated, so the result rounds up; the product is rounded to a
  // millionth first so that 8.0 x 0.1 is 0.8 and not 0.8000000000000002.
  R.weight = function (v, pct) {
    if (pct === 0) return v;
    var tenths = Math.round(v * (100 - 0.9 * pct) / 100 * 10 * 1e6) / 1e6;
    return Math.ceil(tenths) / 10;
  };
  // Exaltation's extra at +11: a fifth of a base value. For resists, HP,
  // mana, endurance and AC it is the stat's own; for a heroic number it is
  // the matching attribute's (heroic STR from STR).
  R.exalted = function (base, pct) {
    return pct >= 110 && base > 0 ? Math.trunc(base / 5) : 0;
  };

  // Backstab damage, attack, heal amount, spell damage, clairvoyance and
  // delay do not move. The client has a backstab rule (+5% per grade), but
  // no reading on file shows it: Shimmering Ruby Stiletto reads 10 at base,
  // +3 and +4, and Crystalline Spear 13 at +2, +3 and +5.

  if (typeof module !== 'undefined') module.exports = R;
  if (typeof document === 'undefined') return;

  var slider = document.getElementById('grade');
  if (!slider) return;
  var out = document.querySelector('.grade-head .n');
  var nums = document.querySelectorAll('.tt-num');

  function label(pct) {
    if (pct === 0) return 'base';
    var tier = Math.floor(pct / 10), into = pct % 10;
    if (pct >= 110) return '+11 Exaltation  (110%)';
    if (into === 0) return '+' + tier + '  (' + pct + '%)';
    return '+' + tier + ' and ' + (into * 10) + '% of the way to +' + (tier + 1) +
           '  (' + pct + '%)';
  }

  function value(el, pct) {
    var kind = el.dataset.kind, base = parseFloat(el.dataset.base);
    var ex = el.dataset.ex ? parseFloat(el.dataset.ex) : 0;
    if (kind === 'stat') return R.stat(base, pct) + R.exalted(ex, pct);
    if (kind === 'heroic') return R.stat(base, pct) + R.exalted(ex, pct);
    if (kind === 'regen') return R.regen(base, pct);
    if (kind === 'flat') return R.haste(base, pct);
    if (kind === 'void') return R.void(base, parseInt(el.dataset.q || '0', 10), pct);
    if (kind === 'dmg') return R.dmg(base, pct);
    if (kind === 'ratio') return (R.dmg(base, pct) / parseFloat(el.dataset.delay)).toFixed(3);
    if (kind === 'weight') {
      var w = R.weight(base, pct);
      return w === base ? el.dataset.base : w.toFixed(1);
    }
    return null;
  }

  function apply() {
    var pct = parseInt(slider.value, 10);
    out.textContent = label(pct);
    nums.forEach(function (el) {
      var v = value(el, pct);
      if (v === null) return;
      el.textContent = v;
      el.classList.toggle('up', pct > 0 && String(v) !== el.dataset.base);
      // A row the base item does not print -- SV Void, a heroic number --
      // shows when the grade gives it a value, and goes again at zero.
      var row = el.closest('[data-grade-row]');
      if (row) {
        var hide = Number(v) === 0;
        document.querySelectorAll('[data-grade-row="' + row.dataset.gradeRow + '"]')
          .forEach(function (r) { r.hidden = hide; });
      }
    });
  }
  slider.addEventListener('input', apply);
})();
