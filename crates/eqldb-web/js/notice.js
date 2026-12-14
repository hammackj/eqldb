(function () {
  var el = document.getElementById('notice');
  if (!el) return;
  try {
    if (localStorage.getItem('eqldb-closing-2027') === 'read') { el.hidden = true; return; }
  } catch (e) { /* private mode: show it, which is the safe direction */ }
  var b = el.querySelector('button');
  if (b) b.onclick = function () {
    el.hidden = true;
    try { localStorage.setItem('eqldb-closing-2027', 'read'); } catch (e) {}
  };
})();
