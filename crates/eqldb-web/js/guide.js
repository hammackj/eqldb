// A quest guide's tick boxes, kept in this browser.
//
// Where somebody is in a quest is theirs and needs no account, so the ticks
// go to localStorage under the guide's file name. A box with data-store is a
// step copied from another guide (All The Epics At Once), and its tick is
// kept in that guide's store, under that guide's step id. With no script the
// boxes do nothing and the page is still the whole walkthrough.
(function () {
  var bar = document.querySelector(".gprogress[data-guide]");
  if (!bar) return;
  var own = bar.getAttribute("data-guide");
  var total = +bar.getAttribute("data-total") || 0;
  var stores = {};
  function store(slug) {
    if (!stores[slug]) {
      var got = {};
      try { got = JSON.parse(localStorage.getItem("eqldb.guide." + slug) || "{}") || {}; } catch (e) { got = {}; }
      stores[slug] = got;
    }
    return stores[slug];
  }
  function where(b) { return b.getAttribute("data-store") || own; }
  var done = store(own);
  var boxes = document.querySelectorAll(".gstep input[type=checkbox][data-step]");
  var hide = bar.querySelector("input[data-hide-done]");
  var fill = bar.querySelector(".gbar-fill");
  var count = bar.querySelector(".gcount");

  function save() {
    for (var slug in stores) {
      try { localStorage.setItem("eqldb.guide." + slug, JSON.stringify(stores[slug])); } catch (e) {}
    }
  }
  function paint() {
    var n = 0;
    for (var i = 0; i < boxes.length; i++) {
      var b = boxes[i], id = b.getAttribute("data-step"), on = !!store(where(b))[id];
      b.checked = on;
      b.closest(".gstep").classList.toggle("done", on);
      if (on) n++;
    }
    fill.style.width = (total ? (100 * n / total) : 0) + "%";
    count.textContent = n + " of " + total + " steps done";
    document.body.classList.toggle("ghide-done", !!(hide && hide.checked));
    // The first step not yet done, so a returning reader lands on it.
    var next = document.querySelector(".gstep.next");
    if (next) next.classList.remove("next");
    for (var j = 0; j < boxes.length; j++) {
      if (!boxes[j].checked) { boxes[j].closest(".gstep").classList.add("next"); break; }
    }
  }
  for (var i = 0; i < boxes.length; i++) {
    boxes[i].addEventListener("change", function (ev) {
      var id = ev.target.getAttribute("data-step"), d = store(where(ev.target));
      if (ev.target.checked) d[id] = 1; else delete d[id];
      save();
      paint();
    });
  }
  if (hide) {
    hide.checked = !!done["#hide"];
    hide.addEventListener("change", function () {
      if (hide.checked) done["#hide"] = 1; else delete done["#hide"];
      save();
      paint();
    });
  }
  var reset = bar.querySelector(".greset");
  if (reset) reset.addEventListener("click", function () {
    if (!confirm("Clear every tick on this guide?")) return;
    for (var k = 0; k < boxes.length; k++) delete store(where(boxes[k]))[boxes[k].getAttribute("data-step")];
    for (var id in done) delete done[id];
    save();
    paint();
  });
  paint();
})();
