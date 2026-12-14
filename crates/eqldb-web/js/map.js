(function () {
  var fig = document.querySelector('.zonemap');
  if (!fig) return;
  var svg = fig.querySelector('svg');
  if (!svg || !svg.getAttribute('viewBox')) return;

  var home = svg.getAttribute('viewBox').trim().split(/\s+/).map(Number);
  var vb = home.slice();
  var apply = function () { svg.setAttribute('viewBox', vb.join(' ')); };

  // Screen point -> map point, using the viewBox in force right now.
  var at = function (e) {
    var r = svg.getBoundingClientRect();
    return [vb[0] + (e.clientX - r.left) / r.width * vb[2],
            vb[1] + (e.clientY - r.top) / r.height * vb[3]];
  };

  // Scale about a fixed map point, so the thing under the cursor stays under
  // it. Bounded: 4x out is enough to see a zone's neighbours in the padding,
  // and 200x in is past the point where the source geometry has any more to
  // give -- coordinates were rounded to whole map units on export.
  var zoom = function (f, cx, cy) {
    var w = vb[2] * f;
    if (w > home[2] * 4 || w < home[2] / 200) return;
    vb[0] = cx - (cx - vb[0]) * f;
    vb[1] = cy - (cy - vb[1]) * f;
    vb[2] = w;
    vb[3] = vb[3] * f;
    apply();
  };

  svg.addEventListener('wheel', function (e) {
    e.preventDefault();
    var p = at(e);
    zoom(e.deltaY > 0 ? 1.2 : 1 / 1.2, p[0], p[1]);
  }, { passive: false });

  // Drag to pan. `moved` exists so that a drag which happens to start on a
  // marker does not also follow its link on release -- otherwise panning
  // across a crowded city navigates away mid-gesture.
  var from = null, moved = 0;
  svg.addEventListener('pointerdown', function (e) {
    if (e.button !== 0) return;
    from = at(e); moved = 0;
    svg.setPointerCapture(e.pointerId);
    fig.classList.add('grabbing');
  });
  svg.addEventListener('pointermove', function (e) {
    if (!from) return;
    var p = at(e);
    moved += Math.abs(p[0] - from[0]) + Math.abs(p[1] - from[1]);
    vb[0] -= p[0] - from[0];
    vb[1] -= p[1] - from[1];
    apply();
  });
  var release = function (e) {
    if (!from) return;
    from = null;
    fig.classList.remove('grabbing');
    if (moved > vb[2] / 100) {
      svg.addEventListener('click', function once(c) {
        c.preventDefault(); c.stopPropagation();
        svg.removeEventListener('click', once, true);
      }, true);
    }
  };
  svg.addEventListener('pointerup', release);
  svg.addEventListener('pointercancel', release);

  // The marker label. Drawn here rather than left to the SVG <title>,
  // which takes about half a second to appear, cannot be styled, and shows
  // one line -- a map point wants to say what a thing is as well as who it
  // is. The <title> stays underneath as the accessible name.
  var tip = fig.querySelector('.maptip');
  if (tip) {
    var showTip = function (e) {
      var mk = e.target.closest && e.target.closest('.mk');
      if (!mk) return;
      var name = mk.getAttribute('data-name') || '';
      var role = mk.getAttribute('data-role') || '';
      var kind = mk.getAttribute('data-kind') || '';
      // The role is what somebody wrote down; the kind is what it is. Only
      // one of them is worth a second line, and the role wins when it is
      // there because "Banker" says more than "npc".
      // A quest marker's *name* is the objective's own text, which is the
      // whole label -- so the second line says only that it is one, rather
      // than repeating the sentence above it.
      var sub = role || (kind === 'zone' ? 'zone line'
                       : kind === 'craft' ? 'crafting station'
                       : kind === 'quest' ? 'quest objective' : '');
      tip.textContent = '';
      var b = document.createElement('strong');
      b.textContent = name;
      tip.appendChild(b);
      if (sub) {
        var d = document.createElement('span');
        d.textContent = sub;
        tip.appendChild(d);
      }
      tip.hidden = false;
      var r = fig.getBoundingClientRect();
      var x = e.clientX - r.left, y = e.clientY - r.top;
      // Flip before the edge rather than after, so a marker on the right of
      // a wide map does not push the label out of the figure.
      tip.style.left = (x > r.width - 180 ? x - tip.offsetWidth - 14 : x + 14) + 'px';
      tip.style.top  = (y > r.height - 60 ? y - tip.offsetHeight - 10 : y + 12) + 'px';
    };
    svg.addEventListener('pointermove', function (e) {
      if (from) { tip.hidden = true; return; }   // panning, not pointing
      var mk = e.target.closest && e.target.closest('.mk');
      if (mk) showTip(e); else tip.hidden = true;
    });
    svg.addEventListener('pointerleave', function () { tip.hidden = true; });
  }

  var bar = fig.parentNode.querySelector('.mapctl');
  if (!bar) return;
  bar.querySelector('[data-in]').onclick = function () {
    zoom(1 / 1.5, vb[0] + vb[2] / 2, vb[1] + vb[3] / 2);
  };
  bar.querySelector('[data-out]').onclick = function () {
    zoom(1.5, vb[0] + vb[2] / 2, vb[1] + vb[3] / 2);
  };
  bar.querySelector('[data-reset]').onclick = function () {
    vb = home.slice(); apply();
  };

  // One checkbox per elevation the exporter kept. Built from the SVG rather
  // than passed in, so a zone with 30 layers and one with 3 need no different
  // handling anywhere.
  var paths = svg.querySelectorAll('path[data-layer]');
  if (paths.length < 2) return;
  var box = bar.querySelector('.maplayers');
  var seen = {};
  paths.forEach(function (p) { seen[p.getAttribute('data-layer')] = p; });
  var keys = Object.keys(seen).sort(function (a, b) { return a - b; });
  keys.forEach(function (k) {
    var lab = document.createElement('label');
    var cb = document.createElement('input');
    cb.type = 'checkbox'; cb.checked = true;
    cb.onchange = function () {
      seen[k].style.display = cb.checked ? '' : 'none';
    };
    lab.appendChild(cb);
    lab.appendChild(document.createTextNode(seen[k].getAttribute('data-z')));
    box.appendChild(lab);
  });
  box.hidden = false;
})();
