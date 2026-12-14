//! The whole stylesheet, served from memory.
//!
//! One file, no build step, no external requests: the site has to be
//! deployable by copying a binary onto a VM.

/// The variables and the rules a tooltip needs, and nothing else.
///
/// Split out because the embed route was serving all of it. A spell tooltip
/// is about 700 bytes of markup and was arriving with 20 KB of stylesheet
/// behind it — the header, the brand, the version switcher, the search box,
/// the nav, the footer, the zone map — none of which can match anything on
/// that page. Worse, an iframe pays it per instance, so a post with twenty
/// spell links paid it twenty times.
///
/// Nothing is duplicated: [`css`] is this plus the rest, so a rule lives
/// here or there and never in both.
pub const TOOLTIP_CSS: &str = r#"
/* A count that is also a door. Same box as the plain .card, plus the cursor
   and hover that say so. */
a.card { text-decoration: none; color: inherit; display: block; }
a.card:hover, a.card:focus {
  border-color: var(--gold);
  background: var(--panel-2);
}

:root {
  /* hammackj.com's dark palette, so the two sites read as one place.
     Its own tokens are Tailwind's, and these are the values it actually
     paints with: `dark:bg-gray-900` on the page, `dark:text-gray-100` on
     the body, `dark:border-gray-700` on rules, and the cyan `primary`
     ramp on links.

     Named for what they do here rather than for the ramp they came from,
     because eqldb has surfaces hammackj.com has no equivalent of — a
     tooltip card, a map, a zone-elevation ramp — and those have to sit on
     the same ground without borrowing a name that means something else. */

  /* # One family, actually

     eqlparser's stylesheet says its surfaces are "eqldb's own tokens
     verbatim". They were not: the two had drifted to #111827 against
     #14161a, #f3f4f6 against #d8dae0, and so on down the list, with only
     `--link` still matching. Near-identical is the one relationship worse
     than either same or different -- a reader cannot tell whether they are
     looking at a deliberate distinction or a mistake. So the parser's
     values are taken here whole, and its names come with them.

     The names are the parser's (`--bg-2`, `--border`, `--accent`) because
     it is the smaller, newer file and renaming it would have been the
     larger edit; eqldb's older names are kept below as aliases so the
     thousand-odd rules already written against them follow a theme
     without being touched. Aliases rather than a search-and-replace for
     the same reason: a theme has to move every surface at once, and a rule
     that still names a literal is a rule that stays behind. */

  --bg:      #14161a;  /* the page                                */
  --bg-2:    #1b1e24;  /* raised above it                         */
  --bg-3:    #22262e;  /* raised again: a row, a chip             */
  --sunken:  #0e1013;  /* sunk below it: cards, maps              */
  --border:  #2e333d;  /* a rule you are meant to see             */
  --text:    #d8dae0;
  --dim:     #8b93a1;
  --faint:   #6d7482;  /* quieter than dim; the parser has no twin */
  --link:    #22d3ee;  /* the cyan the brand runs on              */
  --link-hover: #67e8f9;

  /* # The roles
     
     What makes the parser's encounter read as the parser's encounter, and
     what eqldb had none of: every actor row was the same grey and "you"
     was a dim word in the name column. Four hues, and they are also the
     site's three states -- amber for the thing to notice, green for the
     thing that is settled or healed, red for the thing that killed you --
     so the two vocabularies are one set of colours rather than two that
     nearly agree. */
  --accent:  #d9a441;
  --you:     #22d3ee;
  --enemy:   #d1666a;
  --pet:     #a389d4;
  --heal:    #7bbf6a;

  /* These are status colours, not a categorical chart palette, and they must
     not be checked as one -- run through a categorical validator the set
     fails the lightness band and the gold-against-green adjacency, and
     "fixing" that would repaint the parser's palette to satisfy a rule it was
     never under. Gold is chrome and green is a table wash; they are never two
     marks a reader has to tell apart. The chart's own series are `.s1`--`.s5`
     further down, and those ARE a categorical set and do pass, on both
     surfaces.
     
     What does apply is text contrast, because two of these are rendered as
     text. On their own grounds: --you 10.02:1 and --enemy 5.02:1 here,
     8.37:1 and 5.30:1 on spellbook -- all past the 4.5:1 body-text
     threshold. And none of them is ever the only carrier of its meaning:
     your row says "(you)", the healing table is headed "What you healed". */

  /* The same colours as channels, so a wash is `rgb(var(--you-rgb) / 0.3)`
     and follows the palette instead of being a literal that quietly keeps
     the old scheme when the theme changes. This is the parser's own hard
     lesson: every tint in that file was spelled out once, and adding a
     theme repainted the solids and left thirty-odd backgrounds behind. */
  --bg-rgb:     20 22 26;
  --text-rgb:   216 218 224;
  --dim-rgb:    139 147 161;
  --accent-rgb: 217 164 65;
  --you-rgb:    34 211 238;
  --enemy-rgb:  209 102 106;
  --pet-rgb:    163 137 212;
  --heal-rgb:   123 191 106;
  /* A neutral wash, for lifting a surface without tinting it. */
  --wash-rgb:   216 218 224;

  /* # The older names
     
     Every one of these is an alias now, not a value. Nothing below this
     line in the file had to change, and a theme block that redefines the
     eight tokens above moves all of them with it. */
  --bg-deep: var(--sunken);
  --panel:   var(--bg-2);
  --panel-2: var(--bg-3);
  --line:    var(--border);
  --line-2:  var(--bg-2);  /* a row separator you are not meant to see */
  --gold:    var(--accent);
  --green:   var(--heal);
  --red:     var(--enemy);
  --violet:  var(--pet);   /* an item's click or worn effect */

  /* The content column. 1100px was set when a page was a paragraph and a
     short table; the servers table is seven columns and the zone lists run
     to sixty names, and both were being squeezed for no reason. One value,
     used by the body, the notice and the footer, so they cannot drift apart.

     Prose does not follow it. Above about 90 characters a line is harder to
     read, not easier, and the notes on these pages are prose -- at this width
     a 14px line would run past 100. So the column is for the tables, and
     `.sub` and `.note` carry their own cap below. Widening the page used to
     mean widening the sentences, which is why 1280 was held for so long. */
  --page: 1600px;
}

/* # Spellbook
   
   eqlparser's second theme, carried over so a reader who picked it there
   meets it here. Deep indigo vellum and gold leaf, with a serif for
   headings: further from the default than a retint, and the one that stops
   reading as a tool and starts reading as a book about a game.
   
   It redefines only the tokens above the alias block, so `--panel`,
   `--gold`, `--red` and the rest follow without being named here. That is
   the whole argument for the aliases: this block is thirty lines instead
   of a second copy of the palette, and a token added to `:root` later is
   themed by default rather than stranded at its light value. */
/* hammackj.com's own palette, which the site painted with until 11 Sep 2026.
   Tailwind's gray-900 family with the cyan `primary` ramp on links, and the
   values are the ones recovered from the file rather than re-picked: this is
   the house palette, not an impression of it.

   It became a theme rather than staying the default because the two sites had
   drifted to near-identical and the parser's greys won that argument. Keeping
   it selectable is the other half of the same decision: same and different
   are both fine, and this is the one that is deliberately different. */
:root[data-theme="hammackj"] {
  --bg:      #111827;  /* gray-900                                */
  --bg-2:    #1f2937;  /* gray-800                                */
  --bg-3:    #374151;  /* gray-700                                */
  --sunken:  #030712;  /* gray-950                                */
  --border:  #374151;  /* gray-700                                */
  --text:    #f3f4f6;  /* gray-100                                */
  --dim:     #9ca3af;  /* gray-400                                */
  --faint:   #6b7280;  /* gray-500                                */

  /* The roles, from the four this palette already had. `--you` is the brand
     cyan: the house palette predates the encounter page and had no word for
     "you", and the link colour is the one hue on it that already meant
     "yours" everywhere else. */
  --accent:  #f59e0b;
  --you:     #22d3ee;
  --enemy:   #ef4444;
  --pet:     #a78bfa;
  --heal:    #10b981;

  --bg-rgb:     17 24 39;
  --text-rgb:   243 244 246;
  --dim-rgb:    156 163 175;
  --accent-rgb: 245 158 11;
  --you-rgb:    34 211 238;
  --enemy-rgb:  239 68 68;
  --pet-rgb:    167 139 250;
  --heal-rgb:   16 185 129;
  --wash-rgb:   243 244 246;

  --link:       #22d3ee;
  --link-hover: #67e8f9;
}

:root[data-theme="spellbook"] {
  --bg:      #14121f;
  --bg-2:    #1c1930;
  --bg-3:    #24203c;
  --sunken:  #0d0b16;
  --border:  #322c52;
  --text:    #e8e2d4;
  --dim:     #918aa8;
  --faint:   #6f6889;
  --accent:  #e0b64a;
  --you:     #79b6d9;
  --enemy:   #d16a72;
  --pet:     #b48ce0;
  --heal:    #86c08a;

  --bg-rgb:     20 18 31;
  --text-rgb:   232 226 212;
  --dim-rgb:    145 138 168;
  --accent-rgb: 224 182 74;
  --you-rgb:    121 182 217;
  --enemy-rgb:  209 106 114;
  --pet-rgb:    180 140 224;
  --heal-rgb:   134 192 138;
  --wash-rgb:   232 226 212;

  /* The link is the theme's own cyan rather than the house one: at #22d3ee
     against this indigo the hue is the only thing on the page that is not
     part of the book, and it reads as a sticker on a page rather than as
     ink. */
  --link:       #79b6d9;
  --link-hover: #a8d4ea;
}

/* The serif is the theme, not decoration: it is what makes the difference
   between a retint and a different object. Headings only -- a serif body at
   14px on a screen is worse to read, and the tables are the reason anybody
   is here. */
:root[data-theme="spellbook"] h1,
:root[data-theme="spellbook"] h2,
:root[data-theme="spellbook"] h3 {
  font-family: Georgia, "Iowan Old Style", "Palatino Linotype", Palatino, serif;
  letter-spacing: 0.01em;
}


* { box-sizing: border-box; }

body {
  margin: 0;
  background: var(--bg);
  color: var(--text);
  font: 15px/1.55 Inter, system-ui, -apple-system, "Segoe UI", Roboto, sans-serif;
}

/* A spell icon is a 40x40 window onto a sheet, not an image of its own. The
   sheets are served whole so a list of fifty spells pulls three or four
   files; sliding the sheet behind the hole is what picks one icon out. */
.icon { display: inline-block; width: 40px; height: 40px; flex: 0 0 40px;
        border: 1px solid var(--line); border-radius: 4px;
        background-repeat: no-repeat; background-color: var(--panel-2); }

.unknown { color: var(--faint); font-style: italic; }

/* The trail out of an editing page.
 *
 * Every other page here is reached from the nav bar, which is always on
 * screen and always says where you are. The editing pages are deliberately
 * not in it --- almost nobody who visits can open them --- so three deep in
 * `/admin/reviews/{id}` the only way back was the browser button.
 *
 * Quiet: it sits above an `h1` and must not compete with it. The page you
 * are on is not a link, so the trail never offers to take you where you
 * already are. */
nav.crumbs {
  font-size: 13px;
  color: var(--dim);
  margin: 0 0 6px;
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: baseline;
}
nav.crumbs a { color: var(--dim); text-decoration: none; }
nav.crumbs a:hover { color: var(--gold); text-decoration: underline; }
nav.crumbs .sep { color: var(--faint); }
nav.crumbs .here { color: var(--text); }

/* The bundle inspector's two jobs: say what an ingest would add, and say what
   it would take away.
 *
 * A reviewer is being asked to agree to a write, and the page was answering
 * with two unsigned counts in adjacent columns and leaving the subtraction to
 * them. Colour does the work a column of digits cannot: green is a row that
 * grows, red is a row that loses something. Red appears on a complete bundle
 * only --- an incomplete one merges, so there is no arithmetic that can make
 * it negative, and a reviewer who sees red on one of those has been told
 * something untrue.
 *
 * Not colour alone: the sign is in the text (`+412`, `-37`) and the red rows
 * are also bold, so the distinction survives a monochrome screen and the
 * ~8% of men who would not separate these two hues. */
.delta      { font-variant-numeric: tabular-nums; }
.delta.add  { color: var(--green); }
.delta.gone { color: var(--red); font-weight: 600; }
.delta.same { color: var(--faint); }

/* A few sample names after a count, inline.
 *
 * This was `span.note`, which is the site's *panel* style --- background,
 * 10px 14px of padding, a left border and a 14px vertical margin. On an
 * inline span the padding and background paint over the lines above and
 * below without moving them apart, so the six item names ran through their
 * own neighbours. `.note` stays what it is; this is the inline one it was
 * being borrowed for. */
.names { color: var(--dim); font-size: 13px; }

/* The item tooltip, in the site's colours rather than the client's.
   Deliberately recognisable as the in-game window — a title bar, the name in
   its rarity colour, two columns of numbers — without pretending to be a
   screenshot of it. */
.tt {
  width: min(460px, 100%);
  background: var(--bg-deep);
  border: 1px solid var(--line);
  border-radius: 5px;
  font-size: 13.5px;
  line-height: 1.5;
  overflow: hidden;
}
.tt-title {
  background: var(--panel-2);
  border-bottom: 1px solid var(--line);
  padding: 5px 10px;
  text-align: center;
  color: var(--dim);
  font-size: 12px;
}
.tt-body { padding: 12px 14px; }
.tt-name { color: var(--gold); font-weight: 600; font-size: 15px; }
.tt-sub { color: var(--dim); }
.tt-rule { border: 0; border-top: 1px solid var(--line); margin: 10px 0; }

/* Two label/value pairs per row, which is how the client lays it out. */
.tt-grid {
  display: grid;
  grid-template-columns: auto 1fr auto 1fr;
  gap: 2px 10px;
  font-variant-numeric: tabular-nums;
}
.tt-grid .l { color: var(--dim); white-space: nowrap; }
.tt-grid .v { text-align: right; }
.tt-eff { color: var(--violet); }

/* A line that is a sentence rather than a label and a number, so it gets the
   whole card. The stat grid beside it is four columns of pairs; an effect
   put in one of those cells wrapped inside half the width with the other
   half empty. */
/* The flags, at the foot of the card. */
.tt-flags { margin: 0; }

.tt-line { margin: 2px 0; }
.tt-line .l { color: var(--dim); }

/* A list inside a tooltip: the whole width, and tight, because the card is
   380px and a quest can want four things. */
ul.tt-list { margin: 2px 0 0; padding-left: 18px; }
ul.tt-list li { margin: 0; }

/* A creature's photograph where an item card puts its icon. Larger than the
   40px icon because a creature is a figure rather than a symbol, and cropped
   to fill rather than letterboxed — the crops are portrait and the box is
   not. */
.tt .portrait {
  display: inline-block;
  width: 54px; height: 72px; flex: 0 0 54px;
  border: 1px solid var(--line); border-radius: 4px;
  background-color: var(--panel-2);
  background-size: cover; background-position: center top;
}
.tt-num.up { color: var(--green); }

/* EverQuest's heroic half of a stat line, dimmer than the base so the pair
   reads as one figure and its modifier rather than as two equal numbers. */
.tt-grid .heroic { color: var(--gold); font-size: .9em; }

/* The spell card. Same frame as an item's, with room for the icon beside the
   name — a spell is recognised by its icon in a way an item is not. */
.tt-spell { max-width: 460px; }
.tt-head { display: flex; gap: 11px; align-items: flex-start; }
.tt-head .icon { flex: 0 0 40px; }
/* The game's own sentence, with its numbers filled in. Left at the body's
   text colour rather than dimmed: it is the spell's actual description, not
   an aside about it. */
.tt-desc { font-size: 13px; line-height: 1.5; }

/* The hover card's container. Absolute rather than fixed so it scrolls with
   the page it belongs to, and transparent to the pointer so moving the mouse
   toward it cannot land on the card, lose the link, and flicker. */
/* The /alt act command. Monospaced because it is something to be typed
   exactly, and clickable because that is the whole point of showing it. */
code.altact {
  display: inline-block;
  background: var(--panel-2);
  border: 1px solid var(--line);
  border-radius: 4px;
  padding: 4px 9px;
  font: 13px/1.4 ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  color: var(--gold);
  cursor: pointer;
  user-select: all;
}
code.altact:hover { border-color: var(--gold); }

.tt-float {
  position: absolute; z-index: 60; pointer-events: none;
  filter: drop-shadow(0 6px 16px rgba(0, 0, 0, .55));
}
.tt-float .tt { width: 380px; }
"#;

/// Everything the pages need that a tooltip does not.
const PAGE_CSS: &str = r#"
a { color: var(--link); text-decoration: none; }
/* The client's own emphasis inside a spell description. It marks
   summoned names with a colour chosen against its own dark chrome;
   the site keeps the emphasis and uses its own accent instead, so it
   survives a light background. */
.lit { color: var(--link); }
a:hover { text-decoration: underline; }

header.top {
  background: var(--panel);
  border-bottom: 1px solid var(--line);
  padding: 10px 20px;
  display: flex;
  gap: 18px;
  align-items: center;
  flex-wrap: wrap;
  position: sticky;
  top: 0;
  z-index: 10;
}
header.top .brand { font-weight: 700; letter-spacing: .5px; color: var(--gold); font-size: 17px; }
header.top nav { display: flex; gap: 14px; flex-wrap: wrap; }
header.top nav a { color: var(--dim); }
header.top nav a:hover { color: var(--text); }
/* The search box, and only it. This said `form` back when search was the
   only form in the header; the server picker is a form too, and inherited a
   margin-left:auto that shoved it to the far right and took the section
   links with it — which reads as everything being centred. */
header.top form:not(.servers) { margin-left: auto; display: flex; gap: 6px; }
header.top input[type=search] {
  background: var(--bg);
  border: 1px solid var(--line);
  color: var(--text);
  border-radius: 4px;
  padding: 6px 10px;
  min-width: 260px;
}
header.top button {
  background: var(--panel-2);
  border: 1px solid var(--line);
  color: var(--text);
  border-radius: 4px;
  padding: 6px 12px;
  cursor: pointer;
}
header.top button:hover { background: var(--line); }

main { max-width: var(--page); margin: 0 auto; padding: 22px 20px 60px; }

h1 { font-size: 25px; margin: 0 0 4px; }
h2 { font-size: 17px; margin: 28px 0 10px; padding-bottom: 6px; border-bottom: 1px solid var(--line); }
/* Capped independently of the page. A subtitle is a sentence and a sentence
   wants about 90 characters, whatever the table beneath it needs. */
.sub { color: var(--dim); font-size: 13px; margin: 0 0 18px; max-width: 90ch; }

/* The run-up under a death. A row that belongs to the one above it, so it
   carries no top rule and sits indented under the victim's name rather than
   reading as a fifth death. */
/* The rank chips on the focus catalogue. Small, because a family with six
   ranks is a row of six of them and they must not out-shout the family name
   they belong to. */
td.ranks a.rank {
    display: inline-block;
    min-width: 22px;
    padding: 1px 6px;
    margin-right: 2px;
    border: 1px solid var(--border);
    border-radius: 4px;
    background: var(--bg-2);
    text-align: center;
    font-size: 12px;
    text-decoration: none;
}
td.ranks a.rank:hover, td.ranks a.rank:focus {
    border-color: var(--link);
    color: var(--link-hover);
}
/* The facts grid on an effect page reuses the spell tooltip's two columns,
   but stands on the page rather than inside a bordered tooltip. */
.focus-facts {
    margin: 12px 0 18px;
    max-width: 46em;
}

ul.spells { list-style: none; padding: 0; margin: 14px 0; }
ul.spells li { display: flex; gap: 12px; padding: 10px 0;
               border-top: 1px solid var(--line); }
ul.spells li:last-child { border-bottom: 1px solid var(--line); }
ul.spells .body { min-width: 0; }
ul.spells .name { font-weight: 600; }
ul.spells .desc { margin: 3px 0; font-size: 13px; }
ul.spells .meta { margin: 3px 0 0; }
.spellhead { display: flex; gap: 14px; align-items: center; margin-bottom: 6px; }
/* The game's own sentence about the spell, with its numbers filled in. */
.lead { font-size: 15px; margin: 10px 0 18px; color: var(--text); }
/* The series a quest belongs to, above its own title. Sits tight against the
   h1 so the two read as one heading rather than as a stray line. */
.sub.series { margin: 0 0 2px; text-transform: uppercase; letter-spacing: .08em;
              font-size: 11px; }

table { width: 100%; border-collapse: collapse; font-size: 14px; }
th {
  text-align: left;
  color: var(--dim);
  font-weight: 600;
  font-size: 12px;
  text-transform: uppercase;
  letter-spacing: .4px;
  padding: 6px 10px;
  border-bottom: 1px solid var(--line);
}
td { padding: 7px 10px; border-bottom: 1px solid var(--line-2); vertical-align: top; }
tr:hover td { background: var(--panel); }
td.num, th.num { text-align: right; font-variant-numeric: tabular-nums; }

/* A sortable column header. Only ever added by script, so a page with none
   running looks exactly as it did and the headers stay inert text. */
thead th[data-sortable] { cursor: pointer; user-select: none; white-space: nowrap; }
thead th[data-sortable]:hover,
thead th[data-sortable]:focus-visible { color: var(--text); }
thead th[data-sortable]::after {
  content: " \2195";        /* up-down arrow: sortable, not yet sorted */
  opacity: .3;
  font-size: 10px;
}
thead th[aria-sort="ascending"]::after  { content: " \25B2"; opacity: 1; font-size: 9px; }
thead th[aria-sort="descending"]::after { content: " \25BC"; opacity: 1; font-size: 9px; }

.wrap { overflow-x: auto; }

/* A cell holding one name, which should not be broken across lines.
   "The Plane of Sky" wrapping to "The Plane of / Sky" reads as two things,
   and a place name split in half is harder to scan than a wider column --
   at 820px the quest list was doing it to every row.
   The table is already inside `.wrap`, so what this costs when the window
   really is too narrow is a horizontal scroll rather than a broken name.
   Not applied to cells holding prose, a list, or an item name, which are
   long by nature and should wrap. */
td.whole { white-space: nowrap; }

/* Text that carries its own line breaks.

   The client writes a paragraph break inside an AA's per-rank description,
   and `tools/aa-from-client.py` keeps it as a newline rather than as the
   `<br>` the game's own tooltip renderer takes --- this site escapes what it
   is given, on purpose, and passing the markup through put thirty-two
   visible `<br>`s on /aa/symphonic_aura. `pre-line` is the half of `pre` that
   is wanted: newlines survive, and the runs of spaces the source is full of
   still collapse. */
p.prose, td.prose { white-space: pre-line; }

/* The operator's quest controls. Deliberately plain and deliberately not
   subtle: they exist only on a dev server, and looking like part of the page
   would be worse than looking bolted on. */
.marks {
  border: 1px dashed var(--line);
  border-radius: 6px;
  padding: 12px 14px;
  margin: 0 0 18px;
  background: var(--panel);
}
.marks .rows { display: flex; gap: 18px; flex-wrap: wrap; align-items: baseline; }
.marks form { margin: 0; display: flex; align-items: baseline; gap: 6px; }
.marks button {
  padding: 5px 12px;
  background: var(--panel-2);
  border: 1px solid var(--line);
  border-radius: 4px;
  color: var(--text);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}
.marks button:hover { border-color: var(--gold); }
.marks .sub { margin: 0; font-size: 12px; }

/* A penalty the grade has paid off. The client stops printing the line; this
   dims it rather than removing it, because the row is the only thing telling
   a reader the item has a penalty at all -- and a removed row is
   indistinguishable from an item that never had that stat, which is the
   ambiguity that makes a missing penalty impossible to read as a zero. */
.tt-grid .spent { opacity: .35; text-decoration: line-through; }

.cards { display: flex; gap: 12px; flex-wrap: wrap; margin: 16px 0 4px; }
.card {
  background: var(--panel);
  border: 1px solid var(--line);
  border-radius: 6px;
  padding: 12px 16px;
  min-width: 130px;
}
.card .n { font-size: 22px; font-weight: 600; font-variant-numeric: tabular-nums; }
.card .l { color: var(--dim); font-size: 12px; text-transform: uppercase; letter-spacing: .4px; }

/* A time that was measured and is not ranked. Struck through rather than
   replaced by a dash: the dash means "nothing can say how long", and these
   rows know exactly how long. The two must not look the same. */
.unranked {
  color: var(--dim);
  text-decoration: line-through;
  text-decoration-thickness: 1px;
  font-variant-numeric: tabular-nums;
}

.floor { color: var(--green); font-variant-numeric: tabular-nums; }

.tag {
  display: inline-block;
  background: var(--panel-2);
  border: 1px solid var(--line);
  border-radius: 3px;
  padding: 1px 6px;
  font-size: 11px;
  color: var(--dim);
  margin-right: 4px;
}
.coin { color: var(--gold); font-variant-numeric: tabular-nums; }

/* A spell, or anything else, that a patch brought into being. */
.tag.new { color: var(--green); border-color: var(--green); font-weight: 600; }
a.tag { text-decoration: none; }
a.tag:hover { background: var(--line); color: var(--text); }
.tag.active { background: var(--link); border-color: var(--link); color: var(--bg); font-weight: 600; }

/* Zone loot: grouped by item, expanding to the creatures behind it.
   The header, the flat rows and the summaries share one grid template so the
   columns line up whether or not a row happens to be expandable. */
.loot-head, .loot-row, details.loot > summary, .loot-source {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 110px 90px minmax(0, 1fr);
  gap: 10px;
  align-items: baseline;
  padding: 7px 10px;
}

.loot-head {
  color: var(--dim);
  font-size: 12px;
  text-transform: uppercase;
  letter-spacing: .4px;
  font-weight: 600;
  border-bottom: 1px solid var(--line);
}

.loot-row, details.loot { border-bottom: 1px solid var(--line-2); font-size: 14px; }
.loot-row:hover, details.loot > summary:hover { background: var(--panel); }

details.loot > summary {
  cursor: pointer;
  font-size: 14px;
  list-style: none;
}
/* The default marker sits outside the grid and knocks the columns askew, so
   it is replaced by one drawn on the first cell. */
details.loot > summary::-webkit-details-marker { display: none; }
details.loot > summary > span:first-child::before {
  content: "▸";
  color: var(--faint);
  display: inline-block;
  width: 1em;
  margin-left: -1em;
}
details.loot[open] > summary > span:first-child::before { content: "▾"; }
details.loot[open] > summary { background: var(--panel); }

details.loot > summary .from { color: var(--dim); }
.loot-sources { background: var(--panel); padding: 2px 0 6px; }
.loot-source { font-size: 13px; padding-left: 26px; }
.loot-source + .loot-source { border-top: 1px solid var(--line-2); }

.num { text-align: right; font-variant-numeric: tabular-nums; }

.grade {
  width: min(460px, 100%);
  margin-top: 12px;
  background: var(--panel);
  border: 1px solid var(--line);
  border-radius: 5px;
  padding: 10px 14px;
}
.grade-head { display: flex; justify-content: space-between; align-items: baseline; gap: 10px; }
.grade-head .n { font-weight: 700; color: var(--gold); font-variant-numeric: tabular-nums; }
.grade input[type=range] { width: 100%; margin: 8px 0 2px; accent-color: var(--gold); }
.grade .why { color: var(--faint); font-size: 12px; }

.note {
  background: var(--panel);
  border-left: 3px solid var(--line);
  padding: 10px 14px;
  color: var(--dim);
  font-size: 13px;
  margin: 14px 0;
  border-radius: 0 4px 4px 0;
}
.note strong { color: var(--text); }
.note p, .note li { max-width: 90ch; }

/* A link out of the page, above the filters rather than among them. Sits
   under the heading, which carries its own bottom margin. */
.sub.wayout { margin: -4px 0 16px; font-size: 15px; }
.sub.wayout a { font-weight: 600; }

/* A deliberate line break in a wrapping row. Without these the filter row
   breaks wherever it runs out of width, which is never where the meaning
   does: the button that runs the search would end up beside a tick box. */
form.filters .break { flex-basis: 100%; height: 0; margin: 0; }

/* The upload page. Three states for the one box that reports on an upload,
   because "compressing", "done" and "refused" are different enough news that
   colour is doing real work rather than decoration. */
.note.ok   { border-left-color: var(--gold); }
.note.bad  { border-left-color: var(--red); }
.note.busy { border-left-color: var(--dim); }

/* A 149 MB upload takes long enough that no feedback reads as a hang, which
   is the whole reason this is XHR rather than fetch. */
.bar {
  height: 6px;
  background: var(--panel);
  border-radius: 3px;
  overflow: hidden;
  margin: 14px 0;
}
.bar .fill {
  height: 100%;
  width: 0;
  background: var(--gold);
  transition: width .2s linear;
}

/* Server-rendered SVG, so it needs no script and scales to the box. The
   stroke takes `currentColor`, which means it follows the theme without the
   chart having to know what the theme is. */
.chart {
  margin: 10px 0 4px;
  color: var(--gold);
}
/* Scrolls sideways below `min-width`, the way a wide table does in `.wrap`.
   Every alternative was worse: a uniform scale down to a phone's width put
   the axis labels at 4px, and a non-uniform one (`preserveAspectRatio="none"`
   with a fixed height) stretched the text instead of the plot. */
.chart { overflow-x: auto; }
.chart svg {
  width: 100%;
  /* The drawing's own units are chosen so that this is about 1:1 at the width
     the page actually has, which is what keeps a 13px label 13px. */
  min-width: 900px;
  height: auto;
  display: block;
}

/* The categorical series colours: slot 1 to slot 5, in that order.
 *
 * `sN` is the slot, not "this chart's Nth line". A chart takes the slots that
 * suit it, and what a slot is worth never depends on how many series happen
 * to be drawn, which is the property that stops a filter repainting the
 * survivors.
 *
 * Not the brand tokens, and that is measured rather than preferred. `--gold`
 * sits at OKLCH L 0.769 and `--link` at 0.797; the readable band is 0.48-0.67,
 * so both read as glare rather than as a line.
 *
 * Nor do these follow the theme, which is deliberate: they are a categorical
 * palette whose whole property is that adjacent slots stay apart, and that
 * survives a change of surface only if it is re-validated against the new
 * one. Both surfaces this site has were checked when spellbook was added --
 * #14161a and #14121f, all five slots, all six checks pass. A third theme
 * means running the validator again, not assuming.
 *
 * The order is the CVD-safety mechanism and not a preference: adjacent slots
 * are the pairs a line chart puts next to each other. Checked with the
 * six-check validator against each surface, all five slots at once:
 * lightness band, chroma floor, CVD separation (worst adjacent pair
 * yellow/aqua dE 8.4 protan), normal-vision floor (19.3), contrast -- all
 * pass. Adding a sixth slot means running it again, not guessing a hue.
 *
 * Identity is never carried by colour alone: every chart here ships a legend,
 * with the swatch beside the series' name rather than in place of it. */
.chart .s1 { color: #3987e5; }  /* blue    */
.chart .s2 { color: #d95926; }  /* orange  */
.chart .s3 { color: #199e70; }  /* aqua    */
.chart .s4 { color: #c98500; }  /* yellow  */
.chart .s5 { color: #d55181; }  /* magenta */
.chart .line { fill: none; stroke: currentColor; stroke-width: 2;
               stroke-linejoin: round; stroke-linecap: round; }
.chart .area { fill: currentColor; opacity: .13; stroke: none; }
/* Recessive, deliberately: the grid is there to be measured against and not
   to be looked at. */
.chart .grid { stroke: var(--line-2); stroke-width: 1; }
.chart .axis { fill: var(--faint); font-size: 13px; }
/* Right-aligned, for the labels whose anchor is their right edge: the value
   axis in its left gutter, and the last tick of the time axis. */
.chart .axis.right { text-anchor: end; }
/* And centred, for a tick that sits under the point it names. */
.chart .axis.mid { text-anchor: middle; }
/* Text wears text tokens, never the series colour -- the swatch beside it
   carries the identity. */
/* A marker at every plotted point, because the tier chart's x axis has five
   positions and a line between two of them says nothing about what happened
   at either end. Ringed in the page's own surface so two builds that tie at a
   tier read as two marks rather than one. */
.chart .dot { fill: currentColor; stroke: var(--bg); stroke-width: 2; }

.legend {
  display: flex; flex-wrap: wrap; gap: 14px;
  margin: 2px 0 10px; color: var(--dim); font-size: 13px;
}
.legend .key { display: inline-flex; align-items: center; gap: 6px; }
.legend .sw { width: 11px; height: 11px; border-radius: 2px;
              background: currentColor; flex: none; }
/* The same five slots, for the swatch beside the name. Stated twice rather
   than hoisted to a shared selector because the legend is not inside `.chart`
   -- it sits above it, so a reader meets the names before the lines. */
.legend .s1 { color: #3987e5; }
.legend .s2 { color: #d95926; }
.legend .s3 { color: #199e70; }
.legend .s4 { color: #c98500; }
.legend .s5 { color: #d55181; }
/* `:not(.sw)` because the swatch is a span too, and `.legend .key span`
   outranks `.legend .sw` -- which painted every swatch the same grey as the
   word beside it, leaving a two-series legend that named two series and
   distinguished neither. */
.legend .key span:not(.sw) { color: var(--dim); }

/* The stat row on a raid kill's page. `.rows` already lays cards out; this
   only sizes the figure inside one. */
.card .stat { font-size: 22px; color: var(--text); line-height: 1.25; }
.card .stat span { display: block; font-size: 12px; color: var(--faint); }

/* The recipe form where it is drawn inline -- the add-new disclosure at the
   top of the review page, and one per row for editing.

   A `<details>`, so it needs no script: the CSP names every inline script by
   hash, and a disclosure triangle is not worth a hash to maintain. */
details.builder > summary {
  cursor: pointer;
  color: var(--gold);
  font-size: 13px;
  padding: 2px 0;
  list-style: none;
}
details.builder > summary::-webkit-details-marker { display: none; }
details.builder > summary::before { content: "+ "; }
details.builder[open] > summary::before { content: "\2212 "; }
details.builder[open] {
  display: block;
  padding: 8px 10px 2px;
  margin: 6px 0;
  background: var(--panel);
  border-radius: 4px;
}

#who, form#up, form#shots { margin: 18px 0 8px; max-width: 34rem; }
#who p, form#up p, form#shots p { margin: 0 0 16px; }
#who label, form#up label, form#shots label {
  display: block;
  margin-bottom: 5px;
  color: var(--text);
  font-size: 13px;
}
#who input[type=password],
#who input[type=text],
form#up input[type=file],
form#shots input[type=file] {
  width: 100%;
  padding: 8px 10px;
  background: var(--panel);
  border: 1px solid var(--line);
  border-radius: 4px;
  color: var(--text);
  font: inherit;
  font-size: 13px;
}
#who input:focus,
form#up input:focus,
form#shots input:focus { border-color: var(--gold); outline: none; }
#who .sub, form#up .sub, form#shots .sub { display: block; margin: 5px 0 0; font-size: 12px; }
form#up button, form#shots button {
  padding: 9px 20px;
  background: var(--panel-2);
  border: 1px solid var(--line);
  border-radius: 4px;
  color: var(--text);
  font: inherit;
  cursor: pointer;
}
form#up button:hover:not(:disabled),
form#shots button:hover:not(:disabled) { border-color: var(--gold); }
form#up button:disabled,
form#shots button:disabled { opacity: .5; cursor: default; }

.empty { color: var(--faint); padding: 14px 0; font-style: italic; }

/* The footer carries the same things eqrng.com's does — what the site is,
   where else to find it, and whose trademark the whole thing rests on —
   written in this site's own CSS rather than lifted as markup, because that
   one is Tailwind and none of its classes exist here. */
footer {
  max-width: var(--page);
  margin: 0 auto;
  padding: 28px 20px 34px;
  /* --dim, not --faint. The footer used to be one throwaway line and now
     carries a trademark notice; --faint is 3.48:1 on this background, under
     the 4.5 a body text needs, and an unreadable disclaimer is worse than
     no disclaimer. --dim measures 5.85:1. Hierarchy here is size, not
     fading text out until it cannot be read. */
  color: var(--dim);
  font-size: 12px;
  border-top: 1px solid var(--line);
}
/* A row of filters. Laid out rather than separated by literal spaces: at a
   narrow width the controls used to run into each other and the button sat
   on top of the search box, because nothing was telling them how to wrap. */
form.filters {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  margin: 14px 0;
}
form.filters input, form.filters select, form.filters button {
  background: var(--bg);
  border: 1px solid var(--line);
  color: var(--text);
  border-radius: 4px;
  padding: 6px 10px;
  font: inherit;
  line-height: 1.3;
}
form.filters button { background: var(--panel-2); cursor: pointer; }
form.filters button:hover { border-color: var(--gold); }
form.filters label { display: inline-flex; align-items: center; gap: 5px; }
form.filters label input { padding: 0; }
form.filters a { align-self: center; }

/* A bank of tick boxes, folded.
   The item filters grew to 56 checkboxes across seven bordered blocks, and
   the form became taller than the results it was filtering -- you scrolled
   past the question to reach the answer. Each bank is a `<details>` now: a
   chip on the filter row that opens a panel beneath it.
   `<details>` and not a script, because the site ships as one binary with a
   CSP that names every inline script by hash, and a disclosure widget is not
   worth a hash. */
details.pick { position: relative; }
details.pick > summary {
  list-style: none;
  cursor: pointer;
  user-select: none;
  background: var(--bg);
  border: 1px solid var(--line);
  border-radius: 4px;
  padding: 6px 10px;
  line-height: 1.3;
  white-space: nowrap;
}
details.pick > summary::-webkit-details-marker { display: none; }
details.pick > summary::after { content: " \25be"; color: var(--dim); }
details.pick[open] > summary,
details.pick > summary:hover { border-color: var(--gold); }
/* What is ticked, shown on the chip. A folded filter that is narrowing the
   list has to say so on its own face. */
details.pick > summary .on { color: var(--gold); }

/* Floating, so opening one does not shove the results down the page --
   the whole point of folding them. */
details.pick > .pickbody {
  position: absolute;
  z-index: 20;
  top: calc(100% + 4px);
  left: 0;
  min-width: 100%;
  max-width: min(46ch, 90vw);
  max-height: 60vh;
  overflow: auto;
  display: flex;
  flex-wrap: wrap;
  gap: 6px 12px;
  background: var(--panel);
  border: 1px solid var(--line);
  border-radius: 4px;
  padding: 10px 12px;
  box-shadow: 0 6px 18px rgba(0, 0, 0, 0.45);
}
/* The number rows stack rather than wrap: three of them side by side would
   be nine controls on one line. */
details.pick > .pickbody .statrow { display: flex; gap: 6px; width: 100%; }

/* On a narrow screen there is nothing to float over, and a panel pinned to a
   chip that has wrapped mid-row lands in the wrong place. Let it sit in the
   flow instead. */
@media (max-width: 640px) {
  details.pick { width: 100%; }
  details.pick > .pickbody { position: static; max-width: none; box-shadow: none; }
}

.foot-top {
  display: flex; flex-wrap: wrap; gap: 12px 20px;
  align-items: center; justify-content: space-between;
  margin-bottom: 14px;
}
.foot-links { display: flex; flex-wrap: wrap; align-items: baseline; gap: 6px 0; }
.foot-links strong { color: var(--text); }
/* Separators drawn by CSS rather than typed between the links, so a link
   that is only sometimes there cannot leave a stray dot behind it. */
.foot-links > * + *::before { content: "·"; margin: 0 9px; color: var(--line); }
.foot-social { display: flex; flex-wrap: wrap; gap: 13px; }
.foot-social a { color: var(--dim); display: inline-flex; }
.foot-social a:hover, .foot-social a:focus { color: var(--link); }
.foot-bar {
  border-top: 1px solid var(--line);
  padding-top: 12px;
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  justify-content: space-between;
  gap: 10px;
}

/* The palette links. Footer furniture, so they sit at the quiet end of the
   type scale and only the one in use is lit -- a row of two links where both
   look active reads as a pair of buttons rather than as a state. */
.themes { display: flex; gap: 12px; font-size: 12px; }
.themes a { color: var(--dim); }
.themes a:hover { color: var(--text); }
.themes .on { color: var(--text); border-bottom: 1px solid var(--accent); }
.foot-legal {
  margin: 8px 0 0; max-width: 80ch; font-size: 11px; line-height: 1.5;
}

/* A list with no bullets, for names that are already links. */
ul.plain { list-style: none; padding: 0; margin: 10px 0; }
ul.plain li { padding: 3px 0; }

/* --- Foldable sections ------------------------------------------------------
   A map is large and not always what the reader came for. `<details>` folds
   it with no script at all, which matters here: the site ships as one binary
   and the panels elsewhere are driven by checked radios for the same reason.

   The summary is styled as the h2 it replaces, so folding a section does not
   change where it sits in the page's hierarchy. */
details.mapfold { margin: 14px 0 6px; }
details.mapfold > summary {
  cursor: pointer;
  font-size: 13px;
  font-weight: 600;
  letter-spacing: 0.02em;
  color: var(--text);
  margin: 0 0 8px;
  list-style: none;
}
details.mapfold > summary::-webkit-details-marker { display: none; }
/* The marker is drawn rather than inherited, so it turns with the state and
   looks the same in every browser. */
details.mapfold > summary::before {
  content: "▸";
  display: inline-block;
  width: 1em;
  color: var(--dim);
  transition: transform 0.12s ease;
}
details.mapfold[open] > summary::before { transform: rotate(90deg); }
details.mapfold > summary:hover::before { color: var(--link); }
details.mapfold > summary .count {
  margin-left: 6px; color: var(--dim); font-weight: 400;
}

/* A drop's per-place lines, under the creature row they belong to. Dimmer
   and indented, because they are a breakdown of the row above rather than
   more rows like it. */
tr.place td { color: var(--dim); font-size: 0.92em; padding-top: 2px;
              padding-bottom: 2px; border-top: none; }
tr.place td .tag { font-size: 0.85em; }

/* --- Creature portraits ---------------------------------------------------
   A screenshot of the thing standing in the world, floated so the numbers
   beside it keep the top of the page. It is capped rather than sized to its
   pixels: these are captured at whatever resolution the client was running
   at, and a page whose layout depends on that is a page that moves when
   somebody changes their window. Narrow screens drop the float and give it
   the full width, since a 200px column of text beside a picture is worse
   than the two stacked. */
figure.portrait {
  float: right;
  margin: 0 0 10px 16px;
  padding: 6px;
  background: var(--bg-deep);
  border: 1px solid var(--line);
  border-radius: 6px;
  max-width: 240px;
}
figure.portrait img { display: block; width: 100%; height: auto; border-radius: 3px; }
figure.portrait figcaption {
  margin-top: 5px; font-size: 10px; line-height: 1.4; color: var(--dim);
}
@media (max-width: 720px) {
  figure.portrait { float: none; margin: 0 0 12px; max-width: 100%; }
}

/* --- Model renders on a patch page -----------------------------------------
   The same pictures the spell pages float, laid out as a grid of tiles on
   the panel colour so a transparent render reads on any palette. Fixed
   tiles rather than the pictures' own size: the renders are all square. */
.models {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(170px, 1fr));
  gap: 12px;
  margin: 8px 0 16px;
}
figure.model {
  margin: 0;
  padding: 6px;
  background: var(--bg-deep);
  border: 1px solid var(--line);
  border-radius: 6px;
}
figure.model img { display: block; width: 100%; height: auto; }
.models.wide { grid-template-columns: repeat(auto-fill, minmax(min(100%, 420px), 1fr)); }
figure.model figcaption { margin-top: 5px; font-size: 12px; line-height: 1.5; }

/* --- Zone maps ------------------------------------------------------------
   The SVG carries no colour of its own: eqmaps classes each contour path l0
   to l5 by elevation and leaves the palette to whoever draws it, which keeps
   the file small and lets the site theme match. Higher ground reads brighter,
   the same depth cue the client's own maps use. */
figure.zonemap {
  position: relative;
  margin: 0 0 6px;
  padding: 10px;
  background: var(--bg-deep);
  border: 1px solid var(--line);
  border-radius: 6px;
  overflow: hidden;
}
figure.zonemap svg { display: block; width: 100%; height: auto; max-height: 70vh; }
figure.zonemap path { fill: none; stroke-width: 1; vector-effect: non-scaling-stroke; }
/* Six stops spread evenly by CONTRAST on the map's black, 4.51 to 11.01,
   measured with eqmaps' own contrast module against its 4.5 line floor.
   Picked by eye first, and four of the six came out below the floor — the
   darkest at 1.68, which is a stroke you cannot see rather than a subtle one.
   Raising them by blending toward white fixed the floor and turned the ramp
   grey, so hue and saturation are held constant (215°, 26%) and only
   lightness moves. That keeps the depth cue, which is the whole reason for a
   ramp: on a 30-layer zone like the Plane of Sky it is what tells one island
   from the one below it. */
/* The elevation ramp: hammackj.com's own `secondary` scale, 600 up to 100.
   It was a hand-mixed blue-grey of the same family, which is the sort of
   thing that drifts the next time either site is touched. Six steps because
   the maps carry six layers, and light-on-dark because a higher floor
   should read as nearer.

   It does not follow the theme, and that is the choice rather than an
   oversight: the six stops are spaced by measured contrast against the map's
   own black, and a ramp restated in another hue is a ramp whose spacing has
   to be measured again. On spellbook it stays blue-grey and reads as a map
   on a page rather than as part of the vellum, which is the lesser of the
   two wrongs. A themed ramp is a second validated scale, not a find and
   replace. */
.zonemap .l0 { stroke: #486581; }
.zonemap .l1 { stroke: #627d98; }
.zonemap .l2 { stroke: #829ab1; }
.zonemap .l3 { stroke: #9fb3c8; }
.zonemap .l4 { stroke: #bcccdc; }
.zonemap .l5 { stroke: #d9e2ec; }

/* Markers. Filled means the site has somewhere to send you; hollow means the
   thing was seen standing there and nothing more is known about it. */
.zonemap .mk circle {
  fill: none;
  stroke-width: 2;
  vector-effect: non-scaling-stroke;
  cursor: default;
}
.zonemap a.mk circle { fill-opacity: .85; cursor: pointer; }
.zonemap .mk-npc   circle { stroke: var(--gold); }
.zonemap a.mk-npc  circle { fill: var(--gold); }
.zonemap .mk-craft circle { stroke: var(--text); }
.zonemap a.mk-craft circle { fill: var(--text); }
.zonemap .mk-zone  circle { stroke: var(--link); }
.zonemap a.mk-zone circle { fill: var(--link); }
/* The marker label. Absolutely placed inside the figure, which is already
   `position: relative` for the zoom controls, and `pointer-events: none` so
   it can never sit between the cursor and the marker it describes -- which
   would make it flicker as the pointer chased it. */
.zonemap .maptip {
  position: absolute; z-index: 5; pointer-events: none;
  max-width: 220px; padding: 5px 8px;
  background: rgba(8,9,12,.94); border: 1px solid var(--line);
  border-radius: 4px; font-size: 12px; line-height: 1.35;
  color: var(--fg); box-shadow: 0 2px 10px rgba(0,0,0,.5);
}
tr.zonegroup th {
  text-align: left; padding: 14px 8px 4px;
  border-bottom: 1px solid var(--line);
  font-size: 13px; letter-spacing: .04em; text-transform: uppercase;
}
tr.zonegroup th span { text-transform: none; letter-spacing: 0; font-weight: 400; }

.zonemap .maptip strong { display: block; }
.zonemap .maptip span { display: block; color: var(--faint); }

.zonemap a.mk:hover circle,
.zonemap a.mk:focus circle { stroke: #fff; stroke-width: 4; }

/* The under-construction notice. Amber rather than red: this is a caveat
   about coverage, not an error, and a page that shouts on every visit stops
   being read. */
.banner {
  display: flex;
  align-items: baseline;
  gap: 14px;
  max-width: var(--page);
  margin: 0 auto;
  padding: 10px 20px;
  font-size: 13px;
  line-height: 1.5;
  color: var(--text);
  /* An amber wash rather than a second pair of hexes to keep in step with
     --gold. color-mix lands it on the page's own ground, so it follows the
     background if that ever moves. */
  background: color-mix(in srgb, var(--gold) 12%, var(--bg));
  border-bottom: 1px solid color-mix(in srgb, var(--gold) 34%, var(--bg));
}
.banner strong { color: var(--gold); }
.banner button {
  margin-left: auto;
  flex: none;
  font: inherit;
  font-size: 18px;
  line-height: 1;
  padding: 2px 8px;
  color: var(--dim);
  background: none;
  border: 1px solid transparent;
  border-radius: 4px;
  cursor: pointer;
}
.banner button:hover { color: var(--text); border-color: var(--line); }
.banner[hidden] { display: none; }

/* The server picker: which ruleset the evidence on the page is being read
   under.
   Inline in the header row, before the section links — which server, then
   where in the site you are. It stays on that one line and only wraps when
   the header itself has to. */
.servers {
  display: flex; align-items: center; gap: 8px; flex-wrap: nowrap;
  margin: 0; font-size: 13px;
}
.servers .label {
  color: var(--faint); font-size: 11px; text-transform: uppercase;
  letter-spacing: .5px; font-weight: 600;
}
.servers select {
  font: inherit;
  font-size: 13px;
  padding: 4px 8px;
  max-width: 210px;
  color: var(--text);
  background: var(--bg);
  border: 1px solid var(--line);
  border-radius: 4px;
}
.servers select:hover { border-color: var(--link); }
.servers select:focus-visible { outline: 2px solid var(--link); }
/* Inside a <noscript>: the only case where a button is needed, because
   changing the dropdown submits on its own everywhere else. */
.servers button.go {
  font: inherit;
  font-size: 13px;
  padding: 4px 10px;
  color: var(--text);
  background: var(--panel-2);
  border: 1px solid var(--line);
  border-radius: 4px;
  cursor: pointer;
}

/* A ⁂ in an option marks a ruleset whose loot tables are shuffled: a drop
   recorded there is evidence about those rules and about nowhere else. An
   option cannot carry its own colour in most browsers, so the mark is the
   character rather than styling. */

figure.zonemap svg { cursor: grab; touch-action: none; }
figure.zonemap.grabbing svg { cursor: grabbing; }

/* Controls. Present in the markup but inert without the script, so the
   zoom bar is written by the page and the elevation list is written by the
   script — a browser running neither still gets the whole static figure. */
.mapctl { display: flex; flex-wrap: wrap; gap: 10px 18px; margin: 8px 0 2px; }
.zoombar { display: flex; align-items: center; gap: 6px; }
.mapctl button {
  font: inherit;
  font-size: 13px;
  min-width: 30px;
  padding: 3px 9px;
  color: var(--text);
  background: var(--panel-2);
  border: 1px solid var(--line);
  border-radius: 4px;
  cursor: pointer;
}
.mapctl button:hover { background: var(--panel); border-color: var(--link); }
.mapctl .hint { color: var(--faint); font-size: 12px; }
.maplayers { display: flex; align-items: center; gap: 9px; flex-wrap: wrap; }
.maplayers[hidden] { display: none; }
.maplayers label {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  font-size: 12px;
  color: var(--dim);
  font-variant-numeric: tabular-nums;
  cursor: pointer;
}
.maplayers input { accent-color: var(--link); margin: 0; }

p.sub.mapkey { display: flex; align-items: center; gap: 5px; flex-wrap: wrap; }
.mapkey .k {
  width: 9px; height: 9px; border-radius: 50%; display: inline-block;
}
.mapkey .k.mk-npc   { background: var(--gold); }
.mapkey .k.mk-craft { background: var(--text); }
.mapkey .k.mk-zone  { background: var(--link); }

/* The ruleset glossary on the servers page. A definition list because that
   is what it is: a term and what it means. */
/* A zone list is names, not rows: three or four columns of them reads far
   faster than a table with one cell per line. */
ul.zonelist {
  list-style: none; padding: 0; margin: 14px 0;
  columns: 4 190px; column-gap: 24px; font-size: 14px;
}
ul.zonelist li { padding: 2px 0; break-inside: avoid; }

dl.rulesets { margin: 14px 0; font-size: 14px; }
dl.rulesets dt {
  color: var(--gold); font-weight: 600; margin-top: 12px;
}
dl.rulesets dd { margin: 3px 0 0; color: var(--dim); }

p.sub.spots { margin: -12px 0 18px; }
.spots .loc { font-variant-numeric: tabular-nums; color: var(--faint); }

/* The zone creature table dropped its two count columns: a kill tally is a
   fact about how much somebody ground, not about the zone, and it pushed the
   thing you actually came to read into a narrow third column. */
.loot-head.zone-creatures, .loot-row.zone-creatures,
details.loot > summary.zone-creatures, .loot-source.zone-creatures {
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
}

/* --- Tabs -----------------------------------------------------------------
   Radio driven, so the panels switch with no script. The inputs keep their
   focusability (opacity, not display:none) — that is what gives arrow-key
   movement between tabs for free. */
.tabs > input { position: absolute; opacity: 0; width: 0; height: 0; }
.tabbar {
  display: flex;
  gap: 2px;
  border-bottom: 1px solid var(--line);
  margin: 22px 0 0;
}
.tabbar label {
  padding: 9px 16px;
  cursor: pointer;
  color: var(--dim);
  font-size: 13px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: .4px;
  border-bottom: 2px solid transparent;
  margin-bottom: -1px;
  user-select: none;
}
.tabbar label:hover { color: var(--text); }
.tabbar .count {
  margin-left: 7px;
  color: var(--faint);
  font-weight: 400;
  font-variant-numeric: tabular-nums;
}
.tabs > .panel { display: none; padding-top: 14px; }
#zt-creatures:checked ~ .tabbar label[for="zt-creatures"],
#zt-loot:checked ~ .tabbar label[for="zt-loot"] {
  color: var(--text);
  border-bottom-color: var(--link);
}
#zt-creatures:focus-visible ~ .tabbar label[for="zt-creatures"],
#zt-loot:focus-visible ~ .tabbar label[for="zt-loot"] { outline: 2px solid var(--link); }
#zt-creatures:checked ~ .panel-creatures,
#zt-loot:checked ~ .panel-loot { display: block; }
"#;

/// The character profile, laid out like the client's Inventory window.
///
/// Deliberately the one page on the site that imitates the game's own UI: it
/// exists to be pointed a camera at, so a viewer who plays should recognise
/// the window before they read a word of it. The palette is the site's --
/// this borrows the shape, not the skin.
///
/// What it cannot borrow is the icons. Every slot in the client is a picture;
/// here a slot is its name and what is in it, which is why the cells are
/// rectangles rather than the client's squares. Squares with no icons in them
/// would be a worse imitation, not a better one.
const INVENTORY_CSS: &str = r#"
.eq-win {
  border: 1px solid var(--line);
  border-radius: 5px;
  background: var(--panel);
  margin-bottom: 20px;
}
.eq-title {
  display: flex; align-items: center; justify-content: center;
  position: relative;
  padding: 5px 10px;
  background: var(--panel-2);
  border-bottom: 1px solid var(--line);
  border-radius: 4px 4px 0 0;
  color: var(--dim);
  font-size: 12px; letter-spacing: .6px; text-transform: uppercase;
}
.eq-title .who {
  position: absolute; right: 10px;
  color: var(--faint); text-transform: none; letter-spacing: 0;
}
/* The client's tabs across the top. Here each one is a class loadout, which
   is what the window's own Loadouts tab is for. They are links, not script:
   a tab that survives being pasted into chat is worth more than one that
   animates. */
.eq-tabs {
  display: flex; flex-wrap: wrap; gap: 2px;
  padding: 6px 8px 0;
  border-bottom: 1px solid var(--line);
}
.eq-tabs a {
  padding: 5px 12px;
  font-size: 13px;
  color: var(--dim);
  border: 1px solid var(--line);
  border-bottom: 0;
  border-radius: 4px 4px 0 0;
  background: var(--bg);
  margin-bottom: -1px;
  font-variant-numeric: tabular-nums;
}
.eq-tabs a:hover { color: var(--text); }
.eq-tabs a[aria-current="page"] {
  color: var(--gold);
  background: var(--panel);
  border-bottom: 1px solid var(--panel);
}
.eq-body {
  display: grid;
  grid-template-columns: minmax(0, 3fr) minmax(210px, 1fr);
  gap: 14px;
  padding: 14px;
}
.eq-doll {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 6px;
  align-content: start;
}
.eq-slot {
  min-height: 62px;
  padding: 5px 7px;
  border: 1px solid var(--line);
  border-radius: 3px;
  background: var(--panel-2);
  display: flex; flex-direction: column; gap: 3px;
}
.eq-slot .lbl {
  color: var(--faint);
  font-size: 10px; letter-spacing: .7px; text-transform: uppercase;
}
.eq-slot .worn { color: var(--gold); font-size: 13px; line-height: 1.25; }
/* The icon keeps its natural 40px. The offsets are computed at that scale, so
   shrinking the box without shrinking the sheet by the same factor slides the
   wrong icon into view — and it slides a *plausible* one in, which is the
   kind of wrong that does not look wrong. The cell grows instead. */
.eq-slot .worn .icon, .eq-storage .icon {
  vertical-align: -13px;
  margin-right: 2px;
}
.eq-slot { min-height: 76px; }
.eq-slot .worn a { color: var(--gold); }
.eq-slot .worn a:hover { text-decoration: underline; }
.eq-slot.empty { background: var(--bg); border-style: dashed; }
.eq-slot.empty .lbl { color: var(--faint); }
/* What is socketed in. The whole reason the profile reads the Location
   column: the site can say which augment drops where, but only the dump can
   say which one this character actually put in. */
.eq-aug {
  color: var(--green);
  font-size: 11.5px; line-height: 1.3;
  padding-left: 9px;
  border-left: 2px solid var(--line);
}
.eq-aug a { color: var(--green); }
.eq-aug .sockets { color: var(--faint); }
.eq-vitals {
  border: 1px solid var(--line);
  border-radius: 3px;
  background: var(--panel-2);
  padding: 10px 12px;
  align-self: start;
}
.eq-vitals h2 { margin: 0; font-size: 20px; color: var(--gold); }
.eq-vitals .build {
  margin: 2px 0 10px;
  color: var(--text);
  font-size: 14px; letter-spacing: .5px;
  font-variant-numeric: tabular-nums;
}
.eq-vitals dl {
  margin: 0;
  display: grid; grid-template-columns: auto 1fr; gap: 3px 10px;
  font-size: 12.5px;
}
.eq-vitals dt { color: var(--dim); }
.eq-vitals dd { margin: 0; text-align: right; font-variant-numeric: tabular-nums; }
.eq-vitals .caveat { margin: 10px 0 0; color: var(--faint); font-size: 11.5px; line-height: 1.45; }
.eq-storage { padding: 0 14px 14px; }
.eq-storage h3 {
  margin: 0 0 8px;
  font-size: 12px; letter-spacing: .6px; text-transform: uppercase;
  color: var(--dim);
  border-top: 1px solid var(--line);
  padding-top: 12px;
}
.eq-storage ul { margin: 0; padding: 0; list-style: none;
  display: grid; grid-template-columns: repeat(auto-fill, minmax(220px, 1fr)); gap: 4px 14px; }
.eq-storage li { font-size: 13px; }
.eq-storage .where { color: var(--faint); font-size: 11px; }
@media (max-width: 760px) {
  .eq-body { grid-template-columns: minmax(0, 1fr); }
  .eq-doll { grid-template-columns: repeat(2, minmax(0, 1fr)); }
}
"#;

/// The item review queue.
///
/// # Why the picture gets half the page
///
/// Because the picture is the evidence and everything else is a claim about
/// it. The reviewer's eye has to move between a value and the pixels it was
/// read off, and a layout that puts the crop above a long table makes that
/// movement a scroll --- which, done four hundred times in an evening, is the
/// difference between checking a reading and confirming it.
///
/// It goes to one column below 1000px rather than at the usual 760: a crop is
/// 640 pixels wide before any zoom and the readout is a four-column table, and
/// the two stop fitting side by side long before a phone.
const REVIEW_CSS: &str = r#"
.reviewgrid {
  display: grid;
  /* Sized by the viewport, never by the picture. `max-content` was tried
     here and broke the page at 3x: a grid track sized to a 1920px image is
     1920px wide whatever `max-width` the item inside it carries, so the
     column pushed the readout off the side and the whole page scrolled
     horizontally. Zoom must not be able to move the layout --- it changes
     what is inside a panel that scrolls, and nothing else.

     Deliberately narrower than the picture wants: the readout is the half
     being read, and a stat list squeezed into what is left over is harder to
     check than a crop that has to be scrolled. The zoom is what the picture
     gets instead of a wide column. */
  grid-template-columns: minmax(300px, clamp(19rem, 34vw, 44rem)) minmax(0, 1fr);
  gap: 22px;
  align-items: start;
  margin: 14px 0 4px;
}
.reviewgrid .shot {
  position: sticky; top: 14px;
  /* Bounded on both axes and scrolling inside, because a 3x crop of a tall
     window is 2600px high and 1920 wide: a sticky panel that cannot scroll
     is one whose bottom half cannot be looked at, and one that grows instead
     of scrolling takes the page with it. */
  min-width: 0;
  max-height: calc(100vh - 28px);
  overflow: auto;
  background: var(--bg-deep);
  border: 1px solid var(--line);
  border-radius: 4px;
  padding: 10px;
}
/* The text in the crop is what is being judged, so it is drawn at its own
   size or a whole multiple of it, and never smoothed --- a browser's default
   interpolation turns the glyph confusions this page exists to catch into a
   blur that reads as either letter. `width: 100%` used to be here, which on
   a 640px crop in a 416px column meant nearest-neighbour *downscaling*: the
   one transform that deletes pixel rows outright. */
.reviewgrid .shot img {
  display: block; width: auto; height: auto; max-width: none;
  image-rendering: pixelated;
}
/* The zoom, as three radios and their labels. No script: this page hashes
   every script it carries into its CSP, and a size control is not worth a
   hash. A browser too old for `zoom` ignores it and shows the crop at its
   own size, which is still larger than what was here before. */
.reviewgrid .shot input.z { position: absolute; opacity: 0; pointer-events: none; }
.reviewgrid .zoom {
  display: flex; gap: 6px; align-items: baseline;
  margin: 0 0 8px;
}
.reviewgrid .zoom label {
  padding: 1px 8px;
  border: 1px solid var(--line);
  border-radius: 3px;
  font-size: 12px;
  cursor: pointer;
}
.reviewgrid .zoom label:hover { border-color: var(--gold); }
#z1:checked ~ .zoom label[for=z1],
#z2:checked ~ .zoom label[for=z2],
#z3:checked ~ .zoom label[for=z3] {
  border-color: var(--gold); color: var(--gold);
}
#z2:checked ~ .shotwrap img { zoom: 2; }
#z3:checked ~ .shotwrap img { zoom: 3; }
.reviewgrid .readout { min-width: 0; }

/* One row per stat, name beside value. The value column is narrow and
   right-aligned on tabular figures, so a column of numbers reads as a column
   of numbers and a wrong digit shows up as a ragged edge. */
form.review .stats {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 6rem;
  gap: 5px 8px;
}
form.review .stats .sval {
  text-align: right;
  font-variant-numeric: tabular-nums;
}

form.review table { font-size: 13.5px; }
form.review input[type=text] {
  width: 100%;
  padding: 4px 7px;
  background: var(--bg-deep);
  color: var(--text);
  border: 1px solid var(--line);
  border-radius: 3px;
  font: inherit;
}
form.review input[type=text]:focus { outline: none; border-color: var(--link); }
form.review input[type=text]:disabled { color: var(--dim); background: var(--bg); }
/* The fields the reader abstained on, which are the reason the page exists.
   A left edge rather than a background, so the row still reads as a row.
   A field is a `tbody` of two rows now, so the edge is drawn on both and the
   mark runs the height of the field rather than half of it. */
form.review tbody.asked td.fname { box-shadow: inset 3px 0 0 var(--red); }
form.review .was { margin: 3px 0 0; font-size: 11.5px; }

/* A field is two rows: the value, and under it what the pixels said.

   The name column is fixed rather than shrink-to-fit so the two rows line up
   with each other and with the field above -- a ragged left edge down a
   stacked table is much harder to scan than down a flat one. The value row's
   cell spans the rest, which is what gives a description an input the width
   of the readout instead of a third of it. */
form.review table.fields { width: 100%; border-collapse: collapse; }
form.review table.fields td.fname {
  width: 9.5rem;
  vertical-align: top;
  padding-top: 7px;
  color: var(--dim);
}
form.review table.fields tr.val td { padding-bottom: 2px; }
/* The pixels row is subordinate to the value above it: no top border, and it
   carries the bottom rule that closes the field. */
form.review table.fields tr.pixels td {
  padding: 0 0 9px;
  border-bottom: 1px solid var(--line-2);
  vertical-align: top;
}
form.review table.fields tr.pixels td.fname { border-bottom-color: transparent; }
form.review table.fields td.num { text-align: right; white-space: nowrap; }
/* Wraps rather than scrolling: the raw text is the thing being read, and a
   90-character description hidden behind a horizontal scrollbar is the
   problem this layout exists to fix. */
form.review table.fields code.raw {
  display: inline;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

/* Copies the reader's text. Small and quiet -- it sits beside every field and
   must not read as the page's action, which is the verdict at the bottom. */
button.copy {
  font: inherit;
  font-size: 11px;
  padding: 1px 6px;
  color: var(--dim);
  background: var(--bg-deep);
  border: 1px solid var(--line-2);
  border-radius: 3px;
  cursor: pointer;
  vertical-align: 1px;
}
button.copy:hover { color: var(--text); border-color: var(--gold); }

/* What the spell database says a `Spell:` or `Song:` scroll does.
 *
 * The client writes a scroll's Description straight off the spell, so for
 * these items there is a known-correct sentence in a table nobody
 * photographed. It sits above the readout as an answer sheet rather than as
 * a field: nothing here is submitted, and it must not read as another box to
 * fill in.
 *
 * The sentence itself is set in the same face and size as the description
 * box below it, because the comparison a reviewer is making is
 * character-by-character and two different renderings of the same words is
 * exactly the wrong help. */
section.scrolltext { margin: 10px 0 14px; }
section.scrolltext h2 { font-size: 15px; margin: 0 0 4px; }
section.scrolltext p.sub { margin: 0 0 6px; }
p.spelltext {
  margin: 0 0 8px;
  padding: 8px 10px;
  background: var(--bg-deep);
  border-left: 3px solid var(--green);
  border-radius: 3px;
  color: var(--text);
  font-size: 13.5px;
  max-width: 90ch;
}
p.fillrow { margin: 0; display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
/* The one that changes a field, so it is not as quiet as its neighbour. */
p.fillrow button.copy[data-into] { color: var(--text); border-color: var(--line); }
p.fillrow button.copy[data-into]:hover { border-color: var(--green); color: var(--green); }

/* The item's tags, above the readout. A tag that is set is drawn in gold and
   keeps its tick, so the row reads as state rather than as three offers. */
form.filters.itemtags { margin: 6px 0 10px; }
form.filters.itemtags button.on { color: var(--gold); border-color: var(--gold); }
.h1icon { vertical-align: middle; margin-right: 8px; }

/* The icon picker, folded away. It is the third control on a page whose
   subject is the readout, and somebody working through the queue mostly does
   not want it -- so it opens on demand and its summary carries the state, to
   answer "does this item have an icon" without opening anything. */
details.picker { margin: 6px 0 12px; }
details.picker > summary { cursor: pointer; color: var(--dim); }
details.picker > summary:hover { color: var(--text); }
form.filters.iconpick { margin: 8px 0; display: flex; align-items: center; gap: 6px;
                        flex-wrap: wrap; }
form.filters.iconpick input[type=number] { width: 6.5rem; }
/* Empty until the script fills it, and it keeps its outline meanwhile: the
   frame is what says a number belongs here, and a preview that vanishes when
   the field is blank reads as the picker having broken. */
.preview { vertical-align: middle; }

/* The matcher's shortlist: a dozen sprites, best first, each its own one-field
   form so a click is a write and needs no script.

   Deliberately in front of the 380-sheet grid and deliberately small. It is
   the answer for about half the windows that reach this page, and the grid
   below it is the fallback for the other half rather than the other way
   round. */
/* The pick-one button, wherever it is drawn.
   These lived under `.shortlist` and the worklist at `/admin/item-icons`
   draws the same form in a table cell, where a bare block-level `<form>` put
   the certainty note on its own line and left the button browser-default. */
form.pickone { display: inline-block; margin: 0; vertical-align: middle; }
form.pickone button { display: inline-flex; flex-direction: column;
                      align-items: center; gap: 2px; padding: 4px;
                      cursor: pointer; background: var(--panel-2);
                      border: 1px solid var(--line-2); border-radius: 4px;
                      font: inherit; color: inherit; }
form.pickone button:hover { border-color: var(--gold); }
a.choose { white-space: nowrap; }
.shortlist { display: flex; flex-wrap: wrap; gap: 6px; margin: 6px 0 10px; }
.shortlist form.pickone { margin: 0; }
.shortlist button { display: flex; flex-direction: column; align-items: center;
                    gap: 2px; padding: 4px; cursor: pointer;
                    background: var(--panel-2); border: 1px solid var(--line-2);
                    border-radius: 4px; font: inherit; color: inherit; }
.shortlist button:hover { border-color: var(--gold); }
/* The score under each one, small enough not to compete with the picture it
   describes -- what decides a click here is the sprite, and the number is
   there to break a tie between two that look alike. */
.shortlist button span.sub { font-size: 0.72rem; font-variant-numeric: tabular-nums; }

/* Every sheet at its own size, wrapped. 380 of them, drawn lazily, so this is
   a scroll rather than a load. `cursor: crosshair` because the click lands on
   a cell and not on the sheet -- the pointer should say the position matters. */
.sheets { display: flex; flex-wrap: wrap; gap: 4px; max-height: 60vh;
          overflow-y: auto; padding: 4px; border: 1px solid var(--line);
          border-radius: 4px; background: var(--panel-2); }
.sheets img.sheet { display: block; cursor: crosshair; border: 1px solid var(--line-2);
                    image-rendering: pixelated; }
.sheets img.sheet:hover { border-color: var(--gold); }

/* A book's page, as the client wrapped it.

   `pre`, not a paragraph: the client wrapped these lines to a fixed panel and
   those breaks are where the breaks are. Re-flowing to this page's width
   would be guessing at a width the book does not have, and on a recipe book
   the wrapping is the list -- each ingredient is its own short line and reads
   as one only because it was broken that way.

   So the block scrolls sideways rather than the body: a page whose longest
   line is wider than the column must not make the whole document scroll. */
.bookpage { margin: 0 0 1.25rem; }
.bookpage h3 { margin: 0 0 0.35rem; font-size: 1rem; }
/* A search hit inside a page: the words around it, the match marked in the
   site's own accent rather than the browser's yellow, which no theme picked. */
ul.pagehits { padding-left: 1.1rem; }
ul.pagehits li { margin: 0 0 .6rem; }
ul.pagehits mark { background: rgb(var(--accent-rgb) / .25); color: inherit; padding: 0 .1em; }
/* The recipe edit page (EQLDB-182): one bordered form per recipe, fields
   wrapping on a phone rather than pushing the page sideways. */
form.recipeform { margin: 0 0 1.5rem; padding: .8rem 1rem; border: 1px solid var(--border); border-radius: 6px; }
form.recipeform .fields { display: flex; flex-wrap: wrap; gap: .6rem 1rem; margin: 0 0 .7rem; }
form.recipeform label { display: flex; flex-direction: column; gap: .2rem; font-size: .9em; }
form.recipeform label.wide { flex: 1 1 24ch; min-width: 0; }
form.recipeform label.wide input, form.recipeform textarea { width: 100%; box-sizing: border-box; }
form.recipeform input[type=number] { width: 7ch; }
form.recipeform table.components { margin: 0 0 .7rem; }
form.recipeform table.components input[type=text] { width: min(40ch, 62vw); }
form.recipeform .actions { display: flex; gap: .8rem; align-items: center; }
pre.booktext {
  margin: 0;
  padding: 0.7rem 0.9rem;
  background: var(--bg-deep);
  border: 1px solid var(--line-2);
  border-radius: 4px;
  overflow-x: auto;
  white-space: pre;
  font-family: inherit;
  line-height: 1.45;
}

code.crop, code.raw {
  background: var(--bg-deep);
  border: 1px solid var(--line-2);
  border-radius: 3px;
  padding: 1px 5px;
  font-size: 12.5px;
}
code.raw { color: var(--gold); }

.ok  { color: var(--green); font-variant-numeric: tabular-nums; }
.mid { color: var(--gold);  font-variant-numeric: tabular-nums; }
.bad { color: var(--red);   font-variant-numeric: tabular-nums; }

.addrow { display: flex; gap: 8px; flex-wrap: wrap; margin: 4px 0 8px; }
.addrow input { flex: 1 1 12rem; }

.verdicts {
  display: flex; gap: 12px; flex-wrap: wrap; align-items: center;
  margin: 16px 0 6px;
}
.verdicts .reject { display: flex; gap: 6px; flex: 1 1 20rem; }
.verdicts .reject input { flex: 1 1 auto; }
.verdicts button {
  padding: 6px 14px;
  background: var(--panel-2);
  color: var(--text);
  border: 1px solid var(--line);
  border-radius: 3px;
  font: inherit; cursor: pointer;
}
.verdicts button:hover { border-color: var(--gold); }
.verdicts button.accept { border-color: var(--green); color: var(--green); }
.verdicts button.accept:hover { background: var(--green); color: var(--bg); }
.verdicts button.decline { border-color: var(--red); color: var(--red); }
.verdicts button.decline:hover { background: var(--red); color: var(--bg); }

p.verdict {
  margin: 10px 0 16px; padding: 8px 12px;
  border-left: 3px solid var(--line);
  background: var(--panel);
  border-radius: 0 3px 3px 0;
}
p.verdict.good { border-left-color: var(--green); }
p.verdict.bad  { border-left-color: var(--red); }

/* The fix-list. Selectable and wrapping: it exists to be copied out, and a
   block that scrolls sideways is a block that gets copied half-way. */
pre.prompt {
  background: var(--bg-deep);
  border: 1px solid var(--line);
  border-radius: 4px;
  padding: 14px 16px;
  font-size: 12.5px; line-height: 1.55;
  white-space: pre-wrap; word-break: break-word;
  max-height: 34rem; overflow-y: auto;
}

@media (max-width: 1000px) {
  .reviewgrid { grid-template-columns: minmax(0, 1fr); }
  .reviewgrid .shot { position: static; max-width: 100%; max-height: none; }
}
"#;

/// The whole sheet, composed once.
/// The upload-token page.
///
/// Small, because the page is a table and two forms and the site's own rules
/// already draw both. What it does need is the panel a freshly issued token
/// lands in: that value exists for one render and is going to be selected with
/// a mouse, so it gets a monospaced block wide enough for 64 hex characters
/// without wrapping, and a border that says "this is the thing you came for".
/// The editor's front page: a list of doors with a count on each.
///
/// A grid rather than a table because the count is the thing being scanned --
/// somebody opens this to find out whether there is anything to do, and the
/// answer is a column of numbers they read down. Zero is dimmed rather than
/// hidden: "nothing waiting" is an answer and an absent row is not.
const ADMIN_CSS: &str = r#"
.adminlist { display: grid; gap: 6px; margin: 10px 0 22px; }
a.adminrow {
  display: grid;
  grid-template-columns: 3.5rem minmax(8rem, 14rem) minmax(0, 1fr);
  gap: 4px 14px;
  align-items: baseline;
  padding: 9px 12px;
  background: var(--panel);
  border: 1px solid var(--line);
  border-radius: 4px;
  color: var(--text);
  text-decoration: none;
}
a.adminrow:hover { border-color: var(--gold); }
a.adminrow .n {
  text-align: right;
  font-variant-numeric: tabular-nums;
  font-size: 17px;
  color: var(--gold);
}
a.adminrow .n .done { color: var(--dim); }
a.adminrow .t { font-weight: 600; }
a.adminrow .b { color: var(--dim); font-size: 12.5px; }
@media (max-width: 620px) {
  a.adminrow { grid-template-columns: 3.5rem minmax(0, 1fr); }
  a.adminrow .b { grid-column: 2; }
}
"#;

const TOKEN_CSS: &str = r#"
.fresh {
  border: 1px solid var(--gold);
  border-radius: 6px;
  padding: 0.9rem 1.1rem;
  margin: 1.2rem 0;
  background: var(--panel);
}
.fresh h2 { margin-top: 0; }
.fresh p.once { color: var(--gold); font-weight: 600; margin: 0 0 0.6rem; }
pre.token {
  margin: 0 0 0.8rem;
  padding: 0.7rem 0.8rem;
  background: var(--bg);
  border: 1px solid var(--line);
  border-radius: 4px;
  /* 64 hex characters on one line where the window allows it, and a scrollbar
     rather than a wrap where it does not: a token broken across two lines is
     one somebody pastes half of. */
  overflow-x: auto;
  white-space: pre;
}
pre.token code { font-size: 0.95rem; letter-spacing: 0.02em; user-select: all; }
p.problem {
  border-left: 3px solid var(--red);
  padding: 0.5rem 0.8rem;
  margin: 1rem 0;
  background: var(--panel);
}
form.tokenform {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 0.5rem 0.7rem;
  margin: 0.8rem 0 0.4rem;
}
form.tokenform input[type="text"] { min-width: 16ch; }
"#;

pub fn css() -> &'static str {
    static ALL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        format!(
            "{TOOLTIP_CSS}\n{PAGE_CSS}\n{INVENTORY_CSS}\n{REVIEW_CSS}\n{ADMIN_CSS}\n{TOKEN_CSS}\n{GUIDE_CSS}"
        )
    })
}

/// A quest guide as a task list (views/guide.rs, js/guide.js).
const GUIDE_CSS: &str = r#"
.groute { margin: 1em 0; padding: .5em .8em; background: var(--panel);
  border: 1px solid var(--line); border-radius: 6px; }
.groute summary { cursor: pointer; font-weight: 600; }
.groute-line { list-style: none; margin: .6em 0 .2em; padding: 0 0 0 1.4em;
  position: relative; }
.groute-line::before { content: ""; position: absolute; left: .45em; top: .6em;
  bottom: .6em; width: 2px; background: var(--line); }
.groute-stop { position: relative; display: flex; flex-wrap: wrap; gap: .2em .8em;
  align-items: baseline; padding: .15em 0; }
.groute-stop::before { content: ""; position: absolute; left: -1.25em; top: .45em;
  width: .7em; height: .7em; border-radius: 50%; background: var(--accent);
  border: 2px solid var(--panel); }
.groute-start::before { background: var(--text); }
.groute-zone { font-weight: 600; }
.groute-steps a { font-variant-numeric: tabular-nums; font-size: .88em; }
.groute-way { position: relative; font-size: .85em; color: var(--dim);
  padding: .05em 0 .05em .2em; border-left: 0; }
.groute-port { font-weight: 600; color: var(--text); }
.gstep:target { outline: 2px solid var(--accent); outline-offset: 2px; }
.greward { font-size: 1.05em; }
.gprogress { position: sticky; top: 0; z-index: 2; display: flex; flex-wrap: wrap;
  align-items: center; gap: .4em 1em; padding: .5em .7em; margin: 1em 0;
  background: var(--panel); border: 1px solid var(--line); border-radius: 6px; }
.gbar { flex: 1 1 12em; height: .55em; background: var(--panel-2);
  border-radius: 99px; overflow: hidden; }
.gbar-fill { height: 100%; width: 0; background: var(--gold); transition: width .2s; }
.gcount { color: var(--dim); font-variant-numeric: tabular-nums; }
.ghide { color: var(--dim); cursor: pointer; }
.greset { font-size: .85em; }
nav.gparts { display: flex; flex-wrap: wrap; gap: .3em .9em; margin: .5em 0 1em;
  font-size: .9em; }
.gpart { margin-top: 1.6em; scroll-margin-top: 4em; }
.gpart-n { color: var(--gold); font-size: .8em; text-transform: uppercase;
  letter-spacing: .05em; margin-right: .3em; }
.gpart-story { color: var(--dim); }
ol.gsteps { list-style: none; padding: 0; margin: .4em 0; }
.gstep { display: flex; gap: .7em; padding: .6em .7em; margin: .35em 0;
  background: var(--panel); border: 1px solid var(--line); border-radius: 6px; }
.gstep.optional { border-style: dashed; }
.gstep.next { border-color: var(--gold); }
.gstep.done { opacity: .55; }
.gstep.done .gstep-do { text-decoration: line-through; text-decoration-color: var(--dim); }
body.ghide-done .gstep.done { display: none; }
.gstep-box input { width: 1.15em; height: 1.15em; margin-top: .15em; cursor: pointer; }
.gstep-body { flex: 1; min-width: 0; }
.gstep-head { display: flex; flex-wrap: wrap; align-items: baseline; gap: .5em;
  font-size: .85em; }
.gstep-n { color: var(--dim); font-variant-numeric: tabular-nums; min-width: 1.6em; }
.gstep-zone { color: var(--dim); }
.gstep-do { margin: .2em 0; }
.gstep-facts { display: flex; flex-wrap: wrap; gap: .2em 1.2em; font-size: .9em; }
.gstep-k { color: var(--dim); margin-right: .35em; }
.gstep-note { margin: .3em 0 0; font-size: .88em; color: var(--dim); }
.gstep-epic { font-weight: 700; font-size: .9em; padding: .05em .55em;
  border-radius: 4px; background: var(--accent); color: var(--bg);
  text-decoration: none; white-space: nowrap; }
.gstep-epic:hover { filter: brightness(1.1); text-decoration: none; }
.gstep-epic-n { font-weight: 400; opacity: .8; font-variant-numeric: tabular-nums; }
.gstep[data-kind=kill] .gstep-kind { border-color: var(--red); color: var(--red); }
.gstep[data-kind=give] .gstep-kind { border-color: var(--gold); color: var(--gold); }
.gstep[data-kind=talk] .gstep-kind { border-color: var(--green); color: var(--green); }
.gdraft { border-color: var(--dim); color: var(--dim); }
ul.gcollect { columns: 2 16em; }
.gsources { margin-top: 2em; }
"#;

/// The URL the page links the sheet at, which moves when the sheet does.
///
/// `/static/*` is served with a day of `max-age` and no revalidation --- set
/// in the proxy, over everything under that path --- which is right for a
/// file that rarely changes and exactly wrong on the day it does. A reader
/// who had the site open before a deploy then gets the new markup and
/// yesterday's rules for it, which looks like the deploy not having happened
/// and is worse than either half alone: the review page's stat rows arrive as
/// bare stacked boxes and its zoom control as three loose radio buttons.
///
/// A query is part of a cache key, so this needs no new route and no change
/// to the proxy. The hash is of the sheet itself rather than of the build, so
/// a deploy that does not touch the CSS does not throw away everyone's copy
/// of it.
pub fn css_url() -> &'static str {
    static URL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    URL.get_or_init(|| {
        use sha2::{Digest, Sha256};
        format!(
            "/static/app.css?v={}",
            &eqldb_core::hex(&Sha256::digest(css().as_bytes()))[..8]
        )
    })
}
