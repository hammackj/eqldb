// The upload page: screenshots of item tooltips, one request each.
//
// `POST /api/shots` takes a bearer token and the picture as the raw body,
// which a plain HTML form cannot send -- a form sends multipart or
// url-encoded and cannot set a header. Rather than teach the endpoint a second
// body format, the page does the request.
//
// It also took logs, over `POST /api/logs`, until 12 Nov 2026. That endpoint
// was removed whole rather than fixed (EQLDB-259 to 265). How somebody else's
// log reaches the site again is undecided.
(function () {
  var shotForm = document.getElementById('shots');
  var shotFiles = document.getElementById('pics');
  var shotGo = document.getElementById('shotgo');
  var shotOut = document.getElementById('shotout');
  var token = document.getElementById('token');
  var whoami = document.getElementById('whoami');
  if (!shotForm) return;

  // The name is remembered and the key is not, and the difference is the
  // point: a name is a label somebody types once and would resent typing
  // fifty times, and it is not a credential. The key is, so it lives only in
  // the field until the page is closed.
  try {
    var saved = localStorage.getItem('eqldb.who');
    if (saved && whoami) whoami.value = saved;
    if (whoami) whoami.addEventListener('change', function () {
      try { localStorage.setItem('eqldb.who', whoami.value.trim()); } catch (_) {}
    });
  } catch (_) { /* private browsing; the field still works */ }

  // A filename is the sender's text, not markup. Everything that reaches a
  // note from a file goes through this first (EQLDB-306); the rest of each
  // note is this script's own literals.
  function esc(s) {
    return String(s).replace(/[&<>"']/g, function (c) {
      return { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c];
    });
  }

  function note(box, kind, html) {
    box.className = 'note ' + kind;
    box.innerHTML = html;
    box.hidden = false;
  }
  function mb(n) { return (n / 1024 / 1024).toFixed(1) + ' MB'; }

  // A header value has to be Latin-1, and setRequestHeader throws on a name
  // with anything else in it -- which would fail the upload over a character
  // in a filename. The server treats this as a label and not as a path, but
  // it does reach a file name in the worker, so what is sent is reduced here
  // too rather than relying on that.
  function headerSafe(name) {
    var s = name.replace(/[^\x20-\x7e]/g, '_').replace(/[\\/:*?"<>|]/g, '_');
    return s.slice(0, 200) || 'shot.png';
  }

  // Screenshots, one request each.
  //
  // Sequentially rather than all at once: fifty parallel uploads is fifty
  // sockets and fifty temporary files for no gain on one connection, and it
  // would trip the rate limiter as a burst rather than as a pass of work. The
  // counter is the whole progress display, because each picture is small
  // enough that a per-file bar would only flicker.
  function sendShots(files, i, tally) {
    if (i >= files.length) {
      shotGo.disabled = false;
      // Said as a sentence, not as a tally.
      //
      // This printed "1 new" and stopped -- a count with no verb, which reads
      // as a status line rather than as "it worked", and left somebody who
      // had just sent their first picture unsure whether anything happened.
      //
      // Only the outcomes that occurred are mentioned. Trailing "0 already
      // held, 0 refused" is noise on the ordinary case, and a zero next to a
      // word like "refused" reads as a warning at a glance.
      var head, kind = 'ok', rest = [];
      if (tally.added) {
        head = '<strong>Thank you — ' + tally.added +
               (tally.added === 1 ? ' new picture stored.' : ' new pictures stored.') +
               '</strong>';
      } else if (tally.dup && !tally.bad.length) {
        head = '<strong>Already had ' +
               (tally.dup === 1 ? 'that one' : 'all ' + tally.dup) +
               ', byte for byte.</strong> Nothing was stored again.';
      } else {
        head = '<strong>Nothing was stored.</strong>';
        kind = 'bad';
      }
      if (tally.added && tally.dup) {
        rest.push(tally.dup + (tally.dup === 1 ? ' was' : ' were') + ' already held.');
      }
      if (tally.bad.length) {
        kind = 'bad';
        rest.push(tally.bad.length +
          (tally.bad.length === 1 ? ' was refused: ' : ' were refused: ') +
          tally.bad.slice(0, 6).map(esc).join(', ') +
          (tally.bad.length > 6 ? ', and others' : ''));
      }
      note(shotOut, kind, head + (rest.length ? '<br>' + rest.join(' ') : ''));
      return;
    }
    var f = files[i];
    note(shotOut, 'busy', 'Sending ' + (i + 1) + ' of ' + files.length + ': ' + esc(f.name));
    var xhr = new XMLHttpRequest();
    xhr.open('POST', '/api/shots');
    xhr.setRequestHeader('Authorization', 'Bearer ' + token.value.trim());
    xhr.setRequestHeader('X-Shot-Name', headerSafe(f.name));
    if (whoami && whoami.value.trim())
      xhr.setRequestHeader('X-Contributor', headerSafe(whoami.value.trim()));
    xhr.onload = function () {
      var body; try { body = JSON.parse(xhr.responseText); } catch (_) { body = null; }
      if (xhr.status === 200 && body) {
        if (body.status === 'duplicate') tally.dup++; else tally.added++;
      } else if (xhr.status === 401) {
        // No point sending the other forty-nine.
        shotGo.disabled = false;
        note(shotOut, 'bad', 'That token was not accepted. Nothing further was sent.');
        return;
      } else if (xhr.status === 429) {
        shotGo.disabled = false;
        note(shotOut, 'bad', 'That is enough for one hour. ' + tally.added +
          ' went in before the limit; the rest were not sent.');
        return;
      } else {
        tally.bad.push(f.name);
      }
      sendShots(files, i + 1, tally);
    };
    xhr.onerror = function () { tally.bad.push(f.name); sendShots(files, i + 1, tally); };
    xhr.send(f);
  }

  {
    shotForm.addEventListener('submit', function (e) {
      e.preventDefault();
      var files = shotFiles.files;
      if (!files || !files.length) { note(shotOut, 'bad', 'Pick some screenshots first.'); return; }
      if (!token.value.trim()) { note(shotOut, 'bad', 'Paste your upload key first.'); return; }
      shotGo.disabled = true;
      sendShots(Array.prototype.slice.call(files), 0, { added: 0, dup: 0, bad: [] });
    });
    shotFiles.addEventListener('change', function () {
      var n = shotFiles.files ? shotFiles.files.length : 0;
      if (!n) { shotOut.hidden = true; return; }
      var total = 0;
      for (var i = 0; i < n; i++) total += shotFiles.files[i].size;
      note(shotOut, 'busy', n + (n === 1 ? ' picture' : ' pictures') + ', ' + mb(total) + '.');
    });
  }

})();
