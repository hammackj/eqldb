//! The frame every page sits in: sections, chrome, link previews, the header and footer.
//! Moved out of views.rs by EQLDB-204.

use super::*;

/// The sections the bar offers, in the order they appear in it.
///
/// Not every gated section is here — `patches` is a list at the foot of the
/// game's own page and `characters` is not released at all — so this is the
/// bar's list rather than the list of sections.
pub(crate) const SECTIONS: &[(&str, &str)] = &[
    ("servers", "Servers"),
    ("expansions", "Expansions"),
    ("items", "Items"),
    // Beside Items, because a raid is a place to get gear and its every link
    // is an item link. Gated on released raids as well as on the items lock:
    // six are stated and none of them belongs in the bar until somebody has
    // said so.
    ("raids", "Raids"),
    // Between Items and Zones because that is where a reader looks for it:
    // the three things the game is made of. Not a gated section of its own —
    // `Sections::has` answers this one from the creature count and the zones
    // lock, since a creature page is a zone page's neighbour.
    ("npcs", "Creatures"),
    ("zones", "Zones"),
    ("tradeskills", "Tradeskills"),
    ("quests", "Quests"),
    ("spells", "Spells"),
    ("aa", "AAs"),
    ("achievements", "Achievements"),
    ("factions", "Factions"),
    ("skills", "Skills"),
    // Beside Skills, which is what gates it and what a reader would look
    // under. Two lists of what a character can do: the skills the client
    // numbers, and the Actions window's own rows.
    ("abilities", "Abilities"),
    // No "patches" here, though `/patches` exists now. What the game changed
    // is not a section beside what it contains, and there is one row a patch
    // day — so it stays out of the bar and is reached from the front page's
    // card and its footer list, and a patch keeps its own page, which is what
    // a spell's history links to.
    // Last, and not part of the game data: a profile is one player's loadout,
    // not something the site knows about EverQuest Legends.
    ("characters", "Characters"),
];

/// Everything the chrome needs: which section you are in, and which sections
/// have anything in them.
///
/// It used to carry the game too, and a list of every game's navigation, so a
/// version switcher could offer the same question of the other one. There is
/// no other one here — eqldb serves EverQuest Legends and eqdb serves
/// EverQuest, as two sites — so the switcher offered a choice of one and the
/// game in every URL named the only game there was.
pub struct Chrome<'a> {
    /// URL segment of the section being viewed, `""` for the front page and
    /// for pages that belong to no section.
    pub section: &'a str,
    /// Which sections have anything to show. A link to an empty page is worse
    /// than no link: it reads as "nothing drops here" rather than as "nobody
    /// has been here yet".
    pub sections: &'a Present,
}

/// What a chat client shows when somebody pastes a link to this page.
///
/// Discord, Slack and the rest fetch the page, read the `og:` tags and show
/// nothing else -- they do not run the stylesheet or the scripts, so a page
/// that says nothing here arrives in a channel as a bare blue URL. That is
/// how every eqldb link has looked so far.
///
/// Deliberately not the same text as the page. A preview has room for one
/// line, so this is the tooltip's own summary -- what the thing is, where it
/// comes from, what the site actually knows about it -- rather than the first
/// paragraph of the page, which is usually a caveat.
#[derive(Default)]
pub struct Preview {
    /// The thing's own name, without the site suffix the `<title>` carries.
    pub title: String,
    /// One line. Kept under about 300 characters, which is where Discord
    /// stops drawing.
    pub description: String,
    /// An absolute URL to a picture, or empty. Relative will not do: the
    /// unfurler resolves this against nothing.
    pub image: String,
}

/// Where this site answers from, for the absolute URLs a preview needs.
///
/// A process-wide value set once at startup rather than threaded through
/// fifty `page()` calls, because that is what it is: one deployment answers
/// at one hostname, and a render function has no other way to learn it.
/// Empty on a local run, and then the picture is simply left out -- an
/// unfurler cannot fetch `/og/item/...` from a host it was never told.
pub(crate) static BASE_URL: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn set_base_url(url: &str) {
    let _ = BASE_URL.set(url.trim_end_matches('/').to_string());
}

pub fn base_url() -> &'static str {
    BASE_URL.get().map(String::as_str).unwrap_or("")
}

/// An absolute URL for a site path, or empty where the base is not set.
pub fn absolute(path: &str) -> String {
    let base = base_url();
    if base.is_empty() {
        String::new()
    } else {
        format!("{base}{path}")
    }
}

/// What a pasted link to a creature shows.
pub fn creature_preview(p: &CreaturePage) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(c) = &p.considered {
        let lo = c.levels.iter().map(|l| l.level).min();
        let hi = c.levels.iter().map(|l| l.level).max();
        if let (Some(a), Some(b)) = (lo, hi) {
            parts.push(if a == b {
                format!("level {a}")
            } else {
                format!("level {a}–{b}")
            });
        }
        if c.raid {
            parts.push("raid target".to_string());
        } else if c.rare {
            parts.push("rare".to_string());
        }
    }
    // One line per place it stands, folded to the zone: a creature listed at
    // four difficulties of one dungeon is in one dungeon.
    let zones: Vec<&str> = {
        let mut seen: Vec<&str> = Vec::new();
        for pl in &p.places {
            if !seen.contains(&pl.zone.as_str()) {
                seen.push(pl.zone.as_str());
            }
        }
        seen
    };
    if !zones.is_empty() {
        parts.push(match zones.len() {
            1 => zones[0].to_string(),
            n => format!("{} and {} other zones", zones[0], n - 1),
        });
    }
    if p.kills > 0 {
        parts.push(format!("{} killed on file", fmt::count(p.kills)));
    }
    if !p.drops.is_empty() {
        parts.push(format!(
            "drops {}",
            match p.drops.len() {
                1 => "1 item".to_string(),
                n => format!("{n} items"),
            }
        ));
    }
    parts.retain(|s| !s.is_empty());
    if parts.is_empty() {
        format!("{} — seen, and nothing recorded about it yet.", p.name)
    } else {
        parts.join(" · ")
    }
}

/// What a pasted link to a zone shows.
pub fn zone_preview(p: &ZonePage, levels: Option<(u32, u32)>) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some((lo, hi)) = levels {
        parts.push(if hi > lo {
            format!("levels {lo}–{hi}")
        } else {
            format!("level {lo}")
        });
    }
    if !p.creatures.is_empty() {
        parts.push(format!(
            "{} creatures",
            fmt::count(p.creatures.len() as u64)
        ));
    }
    if !p.drops.is_empty() {
        parts.push(format!("{} items", fmt::count(p.drops.len() as u64)));
    }
    if !p.quests.is_empty() {
        parts.push(match p.quests.len() {
            1 => "1 quest".to_string(),
            n => format!("{n} quests"),
        });
    }
    if parts.is_empty() {
        format!("{} — a zone nobody has filed anything in yet.", p.name)
    } else {
        parts.join(" · ")
    }
}

/// What a pasted link to a quest shows.
pub fn quest_preview(q: &QuestView) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !q.giver.is_empty() {
        parts.push(match q.zone.is_empty() {
            true => q.giver.clone(),
            false => format!("{} in {}", q.giver, q.zone),
        });
    } else if !q.zone.is_empty() {
        parts.push(q.zone.clone());
    }
    if !q.items.is_empty() {
        parts.push(format!(
            "wants {}",
            fmt::list(&q.items.iter().map(String::as_str).collect::<Vec<_>>())
        ));
    }
    if !q.reward.is_empty() {
        parts.push(format!("gives {}", q.reward.to_lowercase()));
    }
    if parts.is_empty() {
        format!("{} — a quest on file at eqldb.", q.name)
    } else {
        parts.join(" · ")
    }
}

/// The `og:` block, where a page has something to say.
///
/// `theme-color` is here because Discord paints the stripe down the left of
/// an embed with it, and eqldb's own brand gold is a better answer than the
/// grey it picks by default.
pub(crate) fn preview_tags(title: &str, p: Option<&Preview>) -> Markup {
    let name = p
        .map(|p| p.title.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(title);
    let desc = p.map(|p| p.description.as_str()).unwrap_or(
        "EverQuest Legends, assembled from parsed logs: what drops, from what, how \
         often, and what a hand-in is worth in faction.",
    );
    html! {
        meta name="description" content=(desc);
        // The browser chrome's colour. A literal because a `meta` cannot
        // read a custom property; kept in step with `--accent` by hand, and
        // the two themes' accents are close enough that one value serves.
        meta name="theme-color" content="#d9a441";
        meta property="og:site_name" content="eqldb";
        meta property="og:type" content="website";
        meta property="og:title" content=(name);
        meta property="og:description" content=(desc);
        @if let Some(img) = p.map(|p| p.image.as_str()).filter(|s| !s.is_empty()) {
            meta property="og:image" content=(img);
            // `summary` rather than `summary_large_image`: the picture is a
            // 40-pixel item icon scaled up, and asking a client to draw it a
            // thousand pixels wide makes a banner out of a thumbnail.
            meta name="twitter:card" content="summary";
            meta property="og:image:width" content="160";
            meta property="og:image:height" content="160";
        } @else {
            meta name="twitter:card" content="summary";
        }
    }
}

pub fn layout(title: &str, chrome: &Chrome, preview: Option<&Preview>, body: Markup) -> Markup {
    html! {
        (DOCTYPE)
        // The palette, on the root element, chosen by the middleware from
        // `?theme=` or the cookie. Empty for the house palette, which lives
        // on bare `:root` -- so the attribute is absent rather than set to a
        // name, and there is no state in which no theme applies.
        html lang="en" data-theme=[Some(crate::theme()).filter(|t| !t.is_empty())] {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { (title) " · eqldb" }
                (preview_tags(title, preview))
                link rel="stylesheet" href=(crate::style::css_url());
            }
            body {
                // The site is closing. Says when, and where what it knew
                // went: the repository holds the code and the whole
                // database. notice.js remembers a dismissal under a key of
                // its own, so readers who closed the old "under
                // construction" notice still see this one.
                aside #notice .banner role="status" {
                    span {
                        strong { "Closing January 1, 2027." }
                        " eqldb.hammackj.com is no longer updated and goes offline \
                         then. Its code and full database are on "
                        a href="https://github.com/hammackj/eqldb" { "GitHub" }
                        "."
                    }
                    button type="button" aria-label="Dismiss this notice" { "×" }
                }
                script { (PreEscaped(NOTICE_JS)) }
                script { (PreEscaped(HOVER_JS)) }
                script { (PreEscaped(COPY_JS)) }
                script { (PreEscaped(SORT_JS)) }

                header.top {
                    a.brand href="/" { "eqldb" }

                    nav {
                        @for (key, label) in SECTIONS {
                            // Only sections that actually hold something. An
                            // empty one is not greyed out here; it is simply
                            // not offered until something fills it.
                            @if chrome.sections.has(key) {
                                @let on = chrome.section == *key;
                                a href={ "/" (key) }
                                  style=(if on { "color:var(--text);font-weight:600" } else { "" }) {
                                    (label)
                                }
                            }
                        }
                        a href="/about" { "About the data" }
                    }
                    @if chrome.sections.searchable() {
                        form action="/search" method="get" {
                            input type="search" name="q"
                                  placeholder=(format!("search {}…", SITE_GAME.label()))
                                  autocomplete="off";
                            button type="submit" { "Search" }
                        }
                    }
                }
                main { (body) }
                (site_footer(chrome.sections))
            }
        }
    }
}

/// One social link. The paths are the brands' own marks, the same ones
/// eqrng.com carries, so the two sites are recognisably a pair.
pub(crate) fn social(href: &str, title: &str, path: &str) -> Markup {
    html! {
        a href=(href) target="_blank" rel="noopener noreferrer" title=(title) aria-label=(title) {
            svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" {
                path d=(path) {}
            }
        }
    }
}

/// The site footer, built to match eqrng.com's: who made it, where else to
/// find them, and whose trademark this is all about.
///
/// The Daybreak line is the part that matters and is not decoration. Every
/// name, number and icon on this site came out of their game, and a reader
/// arriving from a search result should not have to wonder whether this is
/// an official site. It says plainly that it is not.
/// The part of a theme's name that fits in a footer.
///
/// `THEMES` carries eqlparser's own labels verbatim so the two settings read
/// the same -- "hammackj — the house palette" -- and that is a sentence for a
/// dropdown with a `<label>` beside it, not for a row of two links under a
/// legal notice. The name is the half before the dash.
pub(crate) fn short(label: &str) -> &str {
    label.split(" — ").next().unwrap_or(label)
}

pub(crate) fn site_footer(_sections: &Present) -> Markup {
    const YOUTUBE: &str = "M23.498 6.186a3.016 3.016 0 0 0-2.122-2.136C19.505 3.545 12 3.545 12 3.545s-7.505 0-9.377.505A3.017 3.017 0 0 0 .502 6.186C0 8.07 0 12 0 12s0 3.93.502 5.814a3.016 3.016 0 0 0 2.122 2.136c1.871.505 9.376.505 9.376.505s7.505 0 9.377-.505a3.015 3.015 0 0 0 2.122-2.136C24 15.93 24 12 24 12s0-3.93-.502-5.814zM9.545 15.568V8.432L15.818 12l-6.273 3.568z";
    const GITHUB: &str = "M12 0c-6.626 0-12 5.373-12 12 0 5.302 3.438 9.8 8.207 11.387.599.111.793-.261.793-.577v-2.234c-3.338.726-4.033-1.416-4.033-1.416-.546-1.387-1.333-1.756-1.333-1.756-1.089-.745.083-.729.083-.729 1.205.084 1.839 1.237 1.839 1.237 1.07 1.834 2.807 1.304 3.492.997.107-.775.418-1.305.762-1.604-2.665-.305-5.467-1.334-5.467-5.931 0-1.311.469-2.381 1.236-3.221-.124-.303-.535-1.524.117-3.176 0 0 1.008-.322 3.301 1.23.957-.266 1.983-.399 3.003-.404 1.02.005 2.047.138 3.006.404 2.291-1.552 3.297-1.23 3.297-1.23.653 1.653.242 2.874.118 3.176.77.84 1.235 1.911 1.235 3.221 0 4.609-2.807 5.624-5.479 5.921.43.372.823 1.102.823 2.222v3.293c0 .319.192.694.801.576 4.765-1.589 8.199-6.086 8.199-11.386 0-6.627-5.373-12-12-12z";
    const TWITTER: &str = "M23.953 4.57a10 10 0 01-2.825.775 4.958 4.958 0 002.163-2.723c-.951.555-2.005.959-3.127 1.184a4.92 4.92 0 00-8.384 4.482C7.69 8.095 4.067 6.13 1.64 3.162a4.822 4.822 0 00-.666 2.475c0 1.71.87 3.213 2.188 4.096a4.904 4.904 0 01-2.228-.616v.06a4.923 4.923 0 003.946 4.827 4.996 4.996 0 01-2.212.085 4.936 4.936 0 004.604 3.417 9.867 9.867 0 01-6.102 2.105c-.39 0-.779-.023-1.17-.067a13.995 13.995 0 007.557 2.209c9.053 0 13.998-7.496 13.998-13.985 0-.21 0-.42-.015-.63A9.935 9.935 0 0024 4.59z";
    const LINKEDIN: &str = "M20.447 20.452h-3.554v-5.569c0-1.328-.027-3.037-1.852-3.037-1.853 0-2.136 1.445-2.136 2.939v5.667H9.351V9h3.414v1.561h.046c.477-.9 1.637-1.85 3.37-1.85 3.601 0 4.267 2.37 4.267 5.455v6.286zM5.337 7.433c-1.144 0-2.063-.926-2.063-2.065 0-1.138.92-2.063 2.063-2.063 1.14 0 2.064.925 2.064 2.063 0 1.139-.925 2.065-2.064 2.065zm1.782 13.019H3.555V9h3.564v11.452zM22.225 0H1.771C.792 0 0 .774 0 1.729v20.542C0 23.227.792 24 1.771 24h20.451C23.2 24 24 23.227 24 22.271V1.729C24 .774 23.2 0 22.222 0h.003z";
    const TWITCH: &str = "M11.571 4.714h1.715v5.143H11.57zm4.715 0H18v5.143h-1.714zM6 0L1.714 4.286v15.428h5.143V24l4.286-4.286h3.428L22.286 12V0zm14.571 11.143l-3.428 3.428h-3.429l-3 3v-3H6.857V1.714h13.714Z";
    const KOFI: &str = "M23.881 8.948c-.773-4.085-4.859-4.593-4.859-4.593H.723c-.604 0-.679.798-.679.798s-.082 7.324-.033 11.596c.048 4.272-.001 3.041-.001 3.041s-.073.798.531.798c.604 0 3.056.026 3.056.026s1.723 4.247 7.652 3.502c5.929-.746 6.698-5.255 6.698-5.255l3.674-.009s4.056-.318 3.781-4.357c-.118-1.665-1.058-3.006-2.541-3.647 1.284-.536 2.523-1.683 2.12-3.9zm-5.734 6.771h-2.591s-.851 3.05-4.63 3.364c-3.778.314-4.811-2.632-4.811-2.632V6.707h9.598s3.017.314 3.17 3.15c.094 1.775-.959 3.105-2.736 3.862z";

    html! {
        footer {
            // One row, not a grid of three stubs. The columns were the shape
            // eqrng.com uses because that footer has a site's worth of links
            // to organise; this one has five, and three headed columns to
            // hold five links is most of a screen of chrome under every page.
            .foot-top {
                nav.foot-links {
                    strong { "eqldb" }
                    a href="/" { "Home" }
                    a href="/about" { "About the data" }
                    a href="https://hammackj.com" { "hammackj.com" }
                    a href="https://eqrng.com" { "EQRng.com" }
                    a href="https://arxopia.com" rel="noopener noreferrer" { "Arxopia" }
                }
                .foot-social {
                    (social("https://youtube.com/@hammackj", "YouTube", YOUTUBE))
                    (social("https://github.com/hammackj", "GitHub", GITHUB))
                    (social("https://twitter.com/hammackj", "Twitter", TWITTER))
                    (social("https://linkedin.com/in/hammackj", "LinkedIn", LINKEDIN))
                    (social("https://twitch.tv/hammackj", "Twitch", TWITCH))
                    (social("https://ko-fi.com/hammackj", "Ko-fi", KOFI))
                }
            }

            .foot-bar {
                span { "© 2026 eqldb " (env!("CARGO_PKG_VERSION")) }
                // The only door to the sign-in form. /account was reachable
                // by typing it and by nothing else, so an editor with an
                // account could not find where to use it.
                a.signin href="/account" { "Sign in" }
                // Links rather than a `select`, because a `select` needs a
                // script or a submit button to do anything and the CSP names
                // every inline script by hash. Two links is also simply less
                // chrome than a labelled dropdown for a choice most readers
                // will make never or once.
                //
                // `?theme=` lands on the current page, so the reader sees the
                // palette applied to what they were already looking at rather
                // than being sent to a settings page and back.
                nav.themes aria-label="Palette" {
                    @for (value, label) in crate::THEMES {
                        @let on = crate::theme() == value;
                        @if on {
                            span.on aria-current="true" { (short(label)) }
                        } @else {
                            a href=(crate::theme_href(value)) { (short(label)) }
                        }
                    }
                }
            }

            p.foot-legal {
                "EverQuest is a registered trademark of Daybreak Game Company LLC. eqldb is \
                 not affiliated with Daybreak Game Company, LLC or its subsidiaries. Game \
                 data and artwork are theirs, shown here for reference on a site that \
                 carries no advertising and sells nothing."
            }
        }
    }
}
