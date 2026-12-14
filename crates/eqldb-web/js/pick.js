(function () {
  // The sheet geometry, which is the client's and is stated in three places:
  // `eqldb_core::items::IconSlot`, `ocr/icons.py`'s CFG, and here. Read off
  // the page rather than repeated -- the grid's own container carries them,
  // so a change to the constant moves this too.
  var grid = document.querySelector('[data-sheets]');
  var box = document.querySelector('[data-icon-input]');
  if (!box) return;
  var first = +box.getAttribute('data-first');
  var px = +box.getAttribute('data-px');
  var percol = +box.getAttribute('data-percol');
  var per = +box.getAttribute('data-per');

  function show(n) {
    var cell = document.querySelector('[data-preview]');
    if (!cell) return;
    var off = n - first;
    if (off < 0 || isNaN(off)) { cell.removeAttribute('style'); cell.title = ''; return; }
    var sheet = Math.floor(off / per) + 1, slot = off % per;
    var col = Math.floor(slot / percol), row = slot % percol;
    cell.style.backgroundImage = 'url(/static/items/' + String(sheet).padStart(3, '0') + '.png)';
    cell.style.backgroundPosition = (-col * px) + 'px ' + (-row * px) + 'px';
    cell.title = 'icon ' + n;
  }

  box.addEventListener('input', function () { show(+box.value); });
  show(+box.value);

  // A click anywhere on a sheet is a click on one of its 36 cells. Working
  // the number out from where the pointer landed is what makes this a picker
  // rather than 13,680 elements: one image per sheet, and the arithmetic the
  // client already uses to lay them out, run backwards.
  if (!grid) return;
  grid.addEventListener('click', function (e) {
    var img = e.target.closest ? e.target.closest('[data-sheet]') : null;
    if (!img) return;
    var r = img.getBoundingClientRect();
    var col = Math.floor((e.clientX - r.left) / px);
    var row = Math.floor((e.clientY - r.top) / px);
    if (col < 0 || row < 0 || row >= percol || col * percol + row >= per) return;
    var n = first + (+img.getAttribute('data-sheet') - 1) * per + col * percol + row;
    box.value = n;
    show(n);
    box.scrollIntoView({ block: 'center' });
  });
})();
