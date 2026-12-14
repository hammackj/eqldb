(function () {
  var MISSING = /^[—–-]$/;

  function kids(el, sel) {
    return el ? Array.prototype.slice.call(el.querySelectorAll(sel)) : [];
  }
  function cellsOf(row) { return kids(row, ':scope > td, :scope > th'); }

  function keyOf(cell, numeric) {
    // A cell may state what it sorts by, which is the only way a column of
    // "1s", "3m" and "20m" can order correctly: the text is what a reader
    // wants and the seconds behind it are what a comparison wants, and
    // taking the first number out of the text puts 20m before 3m.
    //
    // Empty string is a value, not an absence, so a cell can also say "sort
    // me last" without printing a dash.
    var said = cell ? cell.getAttribute('data-sort') : null;
    if (said !== null) {
      if (said === '') return null;
      if (!numeric) return said.toLowerCase();
      var n = parseFloat(said);
      return isNaN(n) ? null : n;
    }
    var t = (cell ? cell.textContent : '').trim();
    if (!t || MISSING.test(t)) return null;
    if (!numeric) return t.toLowerCase();
    var m = t.replace(/,/g, '').match(/-?[0-9]+(?:\.[0-9]+)?/);
    return m ? parseFloat(m[0]) : null;
  }

  // The tbody as a list of blocks: an array of ordinary rows, or a single
  // group heading row that must not move.
  function blocks(body) {
    var out = [], run = [];
    kids(body, ':scope > tr').forEach(function (r) {
      if (r.querySelector(':scope > th')) {
        if (run.length) { out.push(run); run = []; }
        out.push(r);
      } else {
        run.push(r);
      }
    });
    if (run.length) out.push(run);
    return out;
  }

  function sortable(table) {
    var head = table.querySelector(':scope > thead');
    // A table the server has already ordered is left alone. It is paginated,
    // so reordering the rows on the page would answer a question about the
    // page rather than about the list, which is the whole reason the server
    // took the job over.
    if (head && head.getAttribute('data-sorted') === 'server') return;
    var body = table.querySelector(':scope > tbody');
    if (!head || !body) return;
    var headRows = kids(head, ':scope > tr');
    if (!headRows.length) return;
    var ths = cellsOf(headRows[headRows.length - 1]);

    var rows = kids(body, ':scope > tr').filter(function (r) {
      return !r.querySelector(':scope > th');
    });
    if (rows.length < 2) return;
    rows.forEach(function (r, i) { r.setAttribute('data-row', i); });
    var at = function (r) { return parseInt(r.getAttribute('data-row'), 10); };

    ths.forEach(function (th, col) {
      if (th.colSpan > 1) return;
      th.setAttribute('data-sortable', '');
      th.setAttribute('tabindex', '0');
      th.setAttribute('role', 'button');

      function go() {
        var was = th.getAttribute('aria-sort');
        var dir = was === 'ascending' ? 'descending'
                : was === 'descending' ? null : 'ascending';
        ths.forEach(function (o) { o.removeAttribute('aria-sort'); });
        if (dir) th.setAttribute('aria-sort', dir);

        var numeric = th.className.indexOf('num') >= 0;
        var sign = dir === 'descending' ? -1 : 1;

        blocks(body).forEach(function (b) {
          if (!Array.isArray(b)) return;
          // Fixed before anything moves. Recomputing it per row reads the
          // nextSibling of a row that has itself just been relocated, which
          // walks the block out of its own group.
          var anchor = b[b.length - 1].nextSibling;
          b.slice().sort(function (x, y) {
            if (!dir) return at(x) - at(y);
            var a = keyOf(cellsOf(x)[col], numeric);
            var c = keyOf(cellsOf(y)[col], numeric);
            // Nothing on file goes last whichever way the rest points.
            if (a === null && c === null) return at(x) - at(y);
            if (a === null) return 1;
            if (c === null) return -1;
            if (a < c) return -sign;
            if (a > c) return sign;
            return at(x) - at(y);
          }).forEach(function (r) { body.insertBefore(r, anchor); });
        });
      }

      th.addEventListener('click', go);
      th.addEventListener('keydown', function (e) {
        if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); go(); }
      });
    });
  }

  // The scripts are emitted at the top of the body, above everything they
  // act on, so at the moment this runs there is not a table in the document
  // yet. `NOTICE_JS` gets away with it because the banner is written above
  // it, and the other two attach to the document rather than to elements.
  //
  // This was tested against the rendered markup and passed, because the test
  // parsed the whole page and then ran the script — an order the browser
  // never uses. The fix is a line; the lesson is that a DOM test has to run
  // the script where the page runs it.
  function start() {
    Array.prototype.forEach.call(document.querySelectorAll('table'), sortable);
  }
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', start);
  } else {
    start();
  }
})();
