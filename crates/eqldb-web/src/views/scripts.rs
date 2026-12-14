//! The inline scripts the policy names, and the upload page that carries one.
//! Moved out of views.rs by EQLDB-204.

use super::*;

/// Hide the notice once somebody has read it, and remember that.
///
/// `localStorage` rather than a cookie: nothing here needs to reach the
/// server, and a dismissal is a fact about this browser rather than about the
/// data. Placed immediately after the banner so it runs before the rest of
/// the page paints, which keeps a dismissed notice from flashing on every
/// navigation.
///
/// With no script the notice simply stays. That is the right way for this one
/// to fail: it is a warning about the data being partial, and a warning that
/// quietly disappears when something breaks is worse than one that overstays.
/// Every script this site inlines, so the CSP can name them.
///
/// A page carries no `<script src=>` and no `onclick=`: all six of these are
/// `include_str!` of a file in `js/`, fixed at build time. That is what makes
/// a hash-based policy possible rather than `'unsafe-inline'`, which would
/// permit any script an injection managed to place and so permit the thing
/// the policy exists to stop.
///
/// The cost is that this list has to stay complete. A seventh script added to
/// a page and not added here does not fail to compile — it is simply blocked
/// by the browser, and only on that one page. `every_inline_script_is_named`
/// is what makes that a test failure instead of a bug report.
pub const INLINE_SCRIPTS: &[&str] = &[
    NOTICE_JS,
    HOVER_JS,
    COPY_JS,
    SORT_JS,
    MAP_JS,
    GRADE_SCRIPT,
    UPLOAD_JS,
    PICK_JS,
    GUIDE_JS,
];

pub(crate) const NOTICE_JS: &str = include_str!("../../js/notice.js");

pub(crate) const UPLOAD_JS: &str = include_str!("../../js/upload.js");

/// Send screenshots without a terminal.
///
/// `POST /api/shots` wants a bearer token and the picture as the raw body,
/// which is a shape a plain HTML form cannot produce: a form sends multipart
/// or url-encoded and cannot set a header. The page speaks the contract that
/// already exists instead of teaching the endpoint a second one. It sent logs
/// too, until `POST /api/logs` was removed on 12 Nov 2026.
///
/// So this page does not work without JavaScript, which is the only thing
/// here that does not. Everything else on the site is a document and renders
/// as one; this is a machine for moving 149 MB, and there is no server-side
/// fallback that is not a second endpoint.
///
/// # What it says out loud
///
/// The limits, because they are the questions somebody is about to ask, and
/// they come from the server's own constants rather than being typed in
/// twice. And what happens to the log after it lands -- that it is stored and
/// not published, that it is read on a machine that is not this one -- since
/// somebody is being asked to hand over a file with their conversations in
/// it and should be told before they do, not after.
pub fn upload(shot_limit: u64, shots_per_hour: usize) -> Markup {
    html! {
        h1 { "Contribute" }
        p.sub { "Screenshots of item tooltips. Nothing is published from them that is not a fact about the game." }

        // A div and not a form: a text input inside a form submits it when
        // somebody presses Enter, and there is nothing here to submit.
        #who {
            p {
                label for="whoami" { "Your name" }
                // Remembered in the browser, unlike the key. One key is
                // handed to a whole channel, so without this every upload
                // from everybody arrives as the same contributor and there is
                // no way to thank anybody or to take one person's work back
                // out.
                input #whoami type="text" autocomplete="nickname" maxlength="60"
                      placeholder="whatever you would like to be credited as";
                span.sub { "Optional, and remembered on this device. It labels what you send; it does not decide whose facts are whose." }
            }
            p {
                label for="token" { "Upload key" }
                // A password field so it is not left on screen in a room, or
                // in a screenshot of this page. It is not stored anywhere:
                // reload and it is gone, which is the right default for a
                // credential somebody was handed in a chat channel.
                input #token type="password" autocomplete="off" spellcheck="false"
                      placeholder="the key you were given" required;
                span.sub { "Not remembered. Reload the page and it is gone." }
            }
        }

        h2 { "Screenshots" }
        p {
            "Every item stat on this site was read off a picture of the \
             client's own tooltip. If you have items nobody here has \
             photographed, this is the most useful thing you can send."
        }
        form #shots {
            p {
                label for="pics" { "Pictures" }
                // Many at once, because photographing items is done in
                // passes: somebody works through a zone's loot and comes away
                // with fifty windows.
                input #pics type="file" accept="image/*,.jpg,.jpeg,.png,.gif,.bmp,.webp" multiple required;
                span.sub {
                    "The client writes " code { "EQ000098.jpg" } " into its own \
                     folder. Send them under those names: a stat here cites \
                     the picture it was read from by exactly that."
                }
            }
            p { button #shotgo type="submit" { "Send them" } }
        }
        #shotout.note hidden {}

        // The script that makes the form work.
        //
        // It was missing when this page first shipped, and everything that was
        // supposed to catch that passed: `INLINE_SCRIPTS` named it, so the CSP
        // allowed it; the id test read the `.js` file and found the elements it
        // reaches for. Neither asks whether the page carries the script, which
        // is the only question that mattered.
        //
        // Without it a browser submits the form natively -- `GET /upload?` --
        // and the sender sees the page reload with nothing sent and no error.
        script { (PreEscaped(UPLOAD_JS)) }

        p.sub {
            "Up to " (shot_limit / 1024 / 1024) " MB each and "
            (shots_per_hour) " an hour. Sent one at a time, so a large batch \
             takes a moment. Sending the same picture twice is recognised and \
             not stored again."
        }

        h2 { "What makes a useful screenshot" }
        ul {
            li { "The whole tooltip window, with nothing overlapping it." }
            li {
                "The item's own window rather than a hover: the hover card \
                 leaves lines out."
            }
            li {
                "Ungraded if you have it that way. A base reading is what \
                 everything else is worked out from, and a "
                code { "+3" }
                " on its own cannot be worked backwards."
            }
            li { "One item per picture. Two windows in one shot cannot be filed." }
        }

        h2 { "What happens to it" }
        ul {
            li {
                strong { "It is stored, not published." }
                " The picture is kept as you sent it, and a person reads it \
                 before anything from it reaches an item page."
            }
            li {
                strong { "It can be taken back." }
                " Ask, and the picture and what was read from it come out."
            }
        }
    }
}

/// Click a column heading to sort the table under it.
///
/// Progressive enhancement in the strict sense: the server still renders every
/// table in the order it means to, and this only ever reorders what is already
/// on the page. With no script the headings are the plain text they always
/// were — nothing is hidden behind a click and no row arrives later.
///
/// Four things it has to get right, all of them learned from the tables here:
///
/// **Which columns are numbers is not guessed.** The stylesheet already marks
/// them `th.num`, because they were already right-aligned. Sniffing the cells
/// instead would read "Guk 2" as a number and sort the zone list by accident.
///
/// **A dash is missing, not zero.** The tables write `—` where there is
/// nothing on file, and the site is careful everywhere else not to confuse
/// that with a measured zero. So blanks sort to the bottom in *both*
/// directions rather than flipping to the top when the order reverses: the
/// question "which zone has the most kills" and "which has the fewest" are
/// both asked about zones that have some.
///
/// **The zone list has group rows in its tbody.** Continents are `th
/// colspan` rows between the zones they hold, and sorting the rows as one
/// list would shuffle Befallen into Odus. Rows are sorted within each group
/// and the group headings stay where they are.
///
/// **A third click puts it back.** The default order of several of these
/// tables is a fact rather than a convenience — the achievements are in the
/// game's window order, and the zone list leads with the most-played. Sorting
/// away from that should be undoable without a reload, so the cycle is
/// ascending, descending, original.
pub(crate) const SORT_JS: &str = include_str!("../../js/sort.js");

/// Pan, zoom and layer toggles for a zone map.
///
/// The only script on the site, and it earns that by doing something the
/// page genuinely cannot: a static figure of the Plane of Sky is seven
/// islands at 4200 units across, where the thing you came to find is a
/// 12-unit dot. Inline rather than a file, so the "copy one binary onto a VM"
/// deployment still holds and there is still no external request.
///
/// Zooming rewrites the `viewBox` rather than applying a CSS transform. The
/// map is vector, so this stays crisp at any depth, and — the part that
/// matters here — marker radii are in map units, so they scale with the
/// terrain instead of ballooning into blobs the way a transform would leave
/// them.
///
/// Everything degrades: with no script the map is exactly the static figure
/// it was, markers and links included.
/// Hover a spell link, see the spell.
///
/// The thing that makes a database feel like a reference rather than a set
/// of pages: you never have to leave the one you are reading. The card is
/// built from /api/spell/{id} and given the same classes the server
/// renders, so there is one stylesheet and one look, not two that drift.
///
/// Deliberately narrow about when it runs. Only where the device actually
/// hovers — a phone reports every tap as a hover and would fire this on the
/// way to following the link. Only after a moment, so crossing a list of
/// sixty links does not fetch sixty spells. Each id is fetched once. With no
/// script the links are links, which is what they were before this existed.
pub(crate) const HOVER_JS: &str = include_str!("../../js/hover.js");

/// Click the command, get the command.
///
/// Somebody reading an AA page wants that text in a hotkey, and selecting a
/// short string with a mouse is fiddly enough that most people mistype it
/// instead. Falls back to doing nothing where the clipboard is unavailable —
/// the text is on the page either way and can still be selected by hand.
pub(crate) const COPY_JS: &str = include_str!("../../js/copy.js");

/// The icon picker on the review page. See `views::review::icon_picker`.
pub(crate) const PICK_JS: &str = include_str!("../../js/pick.js");

pub(crate) const MAP_JS: &str = include_str!("../../js/map.js");
