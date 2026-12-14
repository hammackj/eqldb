/// The release gate is the caller's to lift, and both quest handlers do.
///
/// It used to be `EQLDB_SHOW_UNPUBLISHED`, a property of the process:
/// on for the dev server, off everywhere else. An editor signed in to
/// production could publish, verify and draft a quest and could not see
/// one that was none of those. `/quests?draft=1` filtered the 98 released
/// quests down to the 3 that were somehow marked released, verified *and*
/// draft, while the 24 real drafts were not in the set being filtered --
/// a list that was right about the wrong question, which is the kind of
/// wrong nobody reports as a bug.
///
/// Checked against the source because the failure is a `with` where a
/// `with_gate` belongs: it compiles, every test passes, and the only
/// symptom is a short list.
#[test]
fn the_quest_handlers_read_through_the_viewer() {
    let src: &str = &crate::source_text::whole();
    for (name, head) in [
        ("the quest list", "async fn quest_list("),
        ("the quest page", "async fn quest("),
    ] {
        let i = src.find(head).unwrap_or_else(|| panic!("{name} has moved"));
        // To the next handler, so this reads one body and not the file.
        let rest = &src[i + head.len()..];
        let end = rest.find("\nasync fn ").unwrap_or(rest.len());
        let body = &rest[..end];
        assert!(
            body.contains("with_gate(viewer.editor()"),
            "{name} reads through `with`, so an editor sees only released \
                 quests and the draft filter has nothing to find"
        );
    }
}

/// And the flag is set on every read, not raised on some.
///
/// A connection comes from a pool. `if ungated { set(true) }` leaves it
/// true for whoever is handed that connection next, which is a release
/// gate that holds until the site is busy. Every read goes through
/// `with_gate`, including `with`, and says which it wants.
#[test]
fn the_ordinary_read_says_gated_rather_than_saying_nothing() {
    let src: &str = &crate::source_text::whole();
    let i = src.find("fn with<T>(&self").expect("App::with has moved");
    let body = &src[i..i + 200];
    assert!(
        body.contains("self.with_gate(false, f)"),
        "App::with must go through with_gate, or a lifted gate outlives \
             the request that lifted it"
    );
}

/// Every public route that serves a section's content asks whether that
/// section is open (EQLDB-323).
///
/// `/recipe/{id}` and `/embed/spell/{id}` did not, so closing tradeskills
/// or spells left a second door onto both. Read from the router: a route
/// added without a gate fails here unless it is named below with the reason
/// it has none.
#[test]
fn every_public_content_route_checks_its_section() {
    let src: &str = &crate::source_text::whole();
    let routes = include_str!("../routes.rs");
    // Not section content: the site's own pages, the admin pages behind a
    // login, token-gated APIs, and static files.
    let exempt = |path: &str| {
        matches!(
            path,
            "/" | "/about" | "/account" | "/upload" | "/robots.txt" | "/api/census"
        ) || path.starts_with("/admin")
            || path.starts_with("/static/")
            || path.starts_with("/api/readings/")
            || path.starts_with("/npc-shot/")
    };
    let mut checked = 0;
    for part in routes.split(".route(\"").skip(1) {
        let Some((path, rest)) = part.split_once('"') else {
            continue;
        };
        let Some(h) = rest.split_once("get(").map(|(_, h)| {
            h.split(|c: char| !c.is_alphanumeric() && c != '_')
                .next()
                .unwrap_or("")
        }) else {
            continue;
        };
        if exempt(path) || h.is_empty() || !rest[..rest.find(')').unwrap_or(0)].contains("get(") {
            continue;
        }
        let head = format!("async fn {h}(");
        let Some(i) = src.find(&head) else {
            panic!("{path}: handler {h} not found");
        };
        let body = &src[i + head.len()..];
        let body = &body[..body.find("\nasync fn ").unwrap_or(body.len())];
        assert!(
            body.contains("open("),
            "{path} ({h}) serves content without asking whether its section is open"
        );
        checked += 1;
    }
    assert!(
        checked > 50,
        "only {checked} routes checked; the router read went wrong"
    );
}

/// Every section count in the census is zero while its section is closed
/// (EQLDB-322). Achievements and factions were copied in after the mask and
/// left out of it.
#[test]
fn a_closed_section_has_no_count_in_the_census() {
    let full = || eqldb_core::store::Census {
        items: 1,
        creatures: 2,
        zones: 3,
        recipes: 4,
        drop_sightings: 5,
        kills: 6,
        quests: 7,
        contributors: 8,
        logs: 9,
        achievements: 10,
        factions: 11,
    };
    let mut c = full();
    let r = crate::Released::parse("spells");
    crate::mask_census(&mut c, |s| r.open(s));
    let held = [
        c.items,
        c.creatures,
        c.zones,
        c.recipes,
        c.drop_sightings,
        c.kills,
        c.quests,
        c.achievements,
        c.factions,
    ];
    assert!(held.iter().all(|n| *n == 0), "{held:?}");
    assert_eq!(
        (c.contributors, c.logs),
        (8, 9),
        "the site's own counts stay"
    );

    let mut c = full();
    let r = crate::Released::parse("achievements,factions");
    crate::mask_census(&mut c, |s| r.open(s));
    assert_eq!((c.achievements, c.factions, c.items), (10, 11, 0));
}
