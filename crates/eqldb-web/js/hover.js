// The hover card: fetch, cache, position, show, hide.
//
// It used to build the cards too — four builders, 286 of this file's 405
// lines, reading a JSON shape by hand and concatenating strings. That was a
// second renderer for markup the server already knew how to produce, and the
// two had drifted in four separate ways before anybody looked. See
// `views/card.rs`, which is where the layout lives now.
//
// What is left is the part that genuinely belongs in a browser: deciding when
// a card is wanted, not deciding what it says. `/api/card/{kind}/{key}`
// answers with the fragment.
(function () {
  if (!window.matchMedia || !matchMedia('(hover: hover)').matches) return;
  if (!window.fetch) return;

  // The four kinds that have a card, keyed by the shape of their own page's
  // address. The captured group is the key `/api/card` takes, which is the
  // page's own slug — already encoded in the href, so it is passed through as
  // it stands rather than encoded twice. Encoding it again turned an
  // apostrophe into %2527 and fetched nothing.
  var KINDS = [
    ['spell', /^\/spell\/(\d+)$/],
    ['item',  /^\/item\/(.+)$/],
    ['quest', /^\/quest\/(.+)$/],
    ['npc',   /^\/npc\/(.+)$/]
  ];

  var cache = new Map();
  var box = null, timer = null, token = 0, anchor = null;

  function hide() {
    clearTimeout(timer);
    token++;
    anchor = null;
    if (box) { box.hidden = true; box.innerHTML = ''; }
  }

  function place(a) {
    var r = a.getBoundingClientRect();
    var sx = window.pageXOffset, sy = window.pageYOffset;
    box.hidden = false;
    var w = box.offsetWidth, h = box.offsetHeight;
    // Below and left-aligned by default; flipped when that would run off.
    var x = r.left + sx;
    var y = r.bottom + sy + 6;
    if (x + w > sx + document.documentElement.clientWidth - 8) {
      x = sx + document.documentElement.clientWidth - w - 8;
    }
    if (r.bottom + h + 12 > document.documentElement.clientHeight) {
      y = r.top + sy - h - 6;
    }
    box.style.left = Math.max(sx + 4, x) + 'px';
    box.style.top = Math.max(sy + 4, y) + 'px';
  }

  function show(a, url, key) {
    var mine = ++token;
    function draw(html) {
      if (mine !== token || anchor !== a) return;
      // An empty fragment is a card with nothing to say — a 404, or an item
      // nobody has photographed. Drawing an empty box would read as "still
      // loading", so nothing is drawn at all.
      if (!html) return;
      if (!box) {
        box = document.createElement('div');
        box.className = 'tt-float';
        box.hidden = true;
        document.body.appendChild(box);
      }
      // The server's own markup, from the same maud that renders the page.
      box.innerHTML = html;
      place(a);
    }
    if (cache.has(key)) { draw(cache.get(key)); return; }
    fetch(url)
      .then(function (r) { return r.ok ? r.text() : ''; })
      .then(function (html) {
        // A miss is cached too. Hovering back and forth across a link the
        // site has no card for should ask once, not once per pass.
        cache.set(key, html);
        draw(html);
      })
      .catch(function () { /* a tooltip that cannot load is not an error */ });
  }

  function enter(e) {
    var a = e.target.closest ? e.target.closest('a[href]') : null;
    if (!a) return;
    var href = a.getAttribute('href') || '';
    var url = null, key = null;
    for (var i = 0; i < KINDS.length; i++) {
      var m = KINDS[i][1].exec(href);
      if (m) {
        key = KINDS[i][0] + ':' + m[1];
        url = '/api/card/' + KINDS[i][0] + '/' + m[1];
        break;
      }
    }
    if (!url) return;
    anchor = a;
    clearTimeout(timer);
    timer = setTimeout(function () { show(a, url, key); }, 120);
  }

  document.addEventListener('mouseover', enter);
  document.addEventListener('focusin', enter);
  document.addEventListener('mouseout', function (e) {
    var a = e.target.closest ? e.target.closest('a[href]') : null;
    if (a && a === anchor) hide();
  });
  document.addEventListener('focusout', hide);
  document.addEventListener('keydown', function (e) { if (e.key === 'Escape') hide(); });
  window.addEventListener('scroll', hide, { passive: true });
})();
