(function () {
  document.addEventListener('click', function (e) {
    var el = e.target.closest ? e.target.closest('[data-copy]') : null;
    if (!el || !navigator.clipboard) return;
    navigator.clipboard.writeText(el.getAttribute('data-copy')).then(function () {
      var was = el.getAttribute('data-said') || el.textContent;
      el.setAttribute('data-said', was);
      el.textContent = 'copied';
      setTimeout(function () { el.textContent = was; }, 900);
    }, function () { /* denied: the text is still on the page */ });
  });

  // And the other half of the same gesture: put the text straight into the
  // box rather than onto the clipboard.
  //
  // The review page shows what the spell database says a `Spell: ...` scroll
  // does, beside what the reader made of the pixels. When the reader is
  // wrong, the correction is a whole field, and copy-then-click-then-select-
  // all-then-paste is four actions to replace a sentence somebody is already
  // looking at.
  //
  // `data-into` names the input by its form name; `data-fill` carries the
  // text. Separate from `data-copy` so one button does one thing, and so a
  // page can offer both.
  //
  // The `input` event is dispatched because the form's own listeners --- and
  // anything a browser hangs off a changed field --- do not fire for a value
  // set from script.
  document.addEventListener('click', function (e) {
    var el = e.target.closest ? e.target.closest('[data-into]') : null;
    if (!el) return;
    var box = document.querySelector('[name="' + el.getAttribute('data-into') + '"]');
    // A decided reading draws its boxes disabled. Refusing here rather than
    // writing into one keeps "the verdict is in" true on the page as well as
    // in the handler.
    if (!box || box.disabled) return;
    box.value = el.getAttribute('data-fill') || '';
    box.dispatchEvent(new Event('input', { bubbles: true }));
    var was = el.getAttribute('data-said') || el.textContent;
    el.setAttribute('data-said', was);
    el.textContent = 'filled';
    setTimeout(function () { el.textContent = was; }, 900);
  });
})();
