//! The account and content commands: `--add-account`, `--promote-content`
//! and the rest, which act on the `site` schema and exit. Moved out of
//! main.rs's `run` by EQLDB-204; the body is unchanged.

use super::*;

/// The flags `run` parsed for these commands, carried over whole.
pub(crate) struct SiteAdminFlags {
    pub(crate) list_accounts: bool,
    pub(crate) list_content: bool,
    pub(crate) promote_content: bool,
    pub(crate) import_marks: bool,
    pub(crate) import_ranks: Option<String>,
    pub(crate) stand_down: Option<String>,
    pub(crate) stand_down_dry: bool,
    pub(crate) import_stated: Option<String>,
    pub(crate) add_account: Option<String>,
    pub(crate) set_password: Option<String>,
    pub(crate) set_role: Option<String>,
    pub(crate) disable_account: Option<String>,
    pub(crate) enable_account: Option<String>,
    pub(crate) role_flag: Option<String>,
}

/// Run whichever of the account and content commands were asked for, then
/// return; the caller exits without serving.
pub(crate) fn site_admin(db: &str, schema: &str, flags: SiteAdminFlags) -> Result<()> {
    let SiteAdminFlags {
        list_accounts,
        list_content,
        promote_content,
        import_marks,
        import_ranks,
        stand_down,
        stand_down_dry,
        import_stated,
        add_account,
        set_password,
        set_role,
        disable_account,
        enable_account,
        role_flag,
    } = flags;
    use eqldb_core::site::{admin, Role, Site};

    if !db.starts_with("postgres") {
        // Named plainly rather than left as a connection error, because
        // the first person to try this will have $EQLDB_DATABASE unset
        // rather than wrong.
        anyhow::bail!(
            "accounts live in the PostgreSQL `site` schema, and \
                 $EQLDB_DATABASE is {db:?}.\n\n  \
                 Set $EQLDB_DATABASE to the postgresql:// URL first. On the \
                 server that is\n  the same value the service reads:\n\n    \
                 export EQLDB_DATABASE=\"$(grep -o 'EQLDB_DATABASE=.*' \
                 /srv/eqldb/eqldb.db.env | cut -d= -f2-)\""
        );
    }
    // A role is needed by two of these and meaningless to the rest, so it
    // is parsed once here and refused loudly. `Role::parse` answers
    // Anonymous for anything it does not know, which is right for reading
    // a database row and wrong for reading a person's typing: a typo in
    // `--role editorr` must not quietly create a contributor.
    let role = |what: &str| -> anyhow::Result<Role> {
        let given = role_flag.as_deref().ok_or_else(|| {
            anyhow::anyhow!("{what} needs --role contributor, --role editor or --role admin")
        })?;
        let parsed = Role::parse(given);
        anyhow::ensure!(
            parsed != Role::Anonymous,
            "{given:?} is not a role. Use contributor, editor or admin."
        );
        Ok(parsed)
    };

    let mut site = Site::open_pg(db)?;
    if let Some(dir) = import_stated.as_deref() {
        use eqldb_core::site::content;
        let dir = std::path::Path::new(dir);
        // Named individually rather than globbed: these are the two the
        // export knows about, and a third file appearing in assets/ is
        // not something this should quietly start importing.
        let recipes = dir.join("recipes.json");
        let raids = dir.join("raids.json");
        let (r, d) = content::import_stated(
            &mut site,
            recipes.exists().then_some(recipes.as_path()),
            raids.exists().then_some(raids.as_path()),
        )?;
        println!("imported {r} recipe(s) and {d} raid(s) as published.");
        if r == 0 && d == 0 {
            println!("Nothing new -- either they are already in, or neither file is");
            println!("in {}.", dir.display());
        }
    }
    // Before the promote, because the promote *replaces* what is in
    // `game` with what is in `site` -- run the other way round on a box
    // that has never been imported, it would delete every mark and then
    // carry the empty result back.
    if import_marks {
        carry_marks(&site, db, schema)?;
    }
    if let Some(path) = import_ranks.as_deref() {
        let n = carry_icon_ranks(&site, path)?;
        println!("{n} icon ranking(s) from {path}.");
    }
    // Laid down after the import, so one command can do both on a box
    // that has neither yet.
    // Before the promote, so `--stand-down WHO --promote-content` in one
    // command does the right thing rather than laying the readings back
    // down after taking them up.
    if let Some(who) = stand_down.as_deref() {
        let n = site.stand_down_contributor(who, "withdrawal", stand_down_dry)?;
        if n == 0 {
            println!("{who} has no live readings on this site.");
        } else {
            println!(
                "{} {n} live reading(s) from {who}.",
                if stand_down_dry {
                    "would take down"
                } else {
                    "took down"
                }
            );
            if !stand_down_dry {
                println!(
                    "They are drafts now, not deletions -- somebody's photographs, \
                         and a withdrawal is not a rejection.\n\
                         The other half is on the importer, which is the only thing that \
                         can reach `game`:\n    eqldb-ingest --withdraw {who}"
                );
            }
        }
    }
    if promote_content {
        promote_overlay(&site, db, schema)?;
    }
    if list_content {
        let counts = site.content_counts()?;
        if counts.is_empty() {
            println!("no authored content yet.");
        } else {
            println!("{:<10} {:<12} count", "kind", "state");
            for (kind, state, n) in counts {
                println!("{kind:<10} {state:<12} {n}");
            }
        }
        // The marks belong in the same listing: they are authored too,
        // and "what does the site hold that a publish cannot rebuild"
        // is one question rather than two.
        let marks = site.mark_counts()?;
        println!();
        match site.marks_imported()? {
            None => println!(
                "marks: site has never been imported. If the game schema holds any, \
                     run --import-marks before --promote-content."
            ),
            Some(at) => println!("marks: carried across at {at}"),
        }
        if marks.is_empty() {
            println!("no marks.");
        } else {
            let total: i64 = marks.iter().map(|(_, n)| n).sum();
            for (kind, n) in marks {
                println!("{kind:<16} {n}");
            }
            println!("{:<16} {}", "total", total);
        }
        let f = site.flags()?.len();
        println!("{:<16} {}", "flags", f);

        // Whether the copy still matches the source.
        //
        // `site.marks` is the source and `game.published` is the copy the
        // reader's gate subqueries read. `--promote-content` replaces the
        // copy wholesale from the source, so a mark that exists only in
        // `game` is one the next promote deletes -- and a deleted mark and
        // a mark nobody ever made look identical afterwards, which is why
        // this is printed rather than left to be noticed.
        //
        // All three builders released things in `game` alone until
        // 2026-09-04. Production happened to be clean when that was found,
        // because nothing had been stated between the carry-across and the
        // fix; that was luck, and this is what would have said so.
        //
        // Both directions, because they mean different things: `game` only
        // is about to be lost, and `site` only is about to appear.
        let store = eqldb_core::store::Source::parse(db, schema)?.open()?;
        let live: std::collections::BTreeSet<(String, String)> = store
            .all_marks()?
            .into_iter()
            .map(|(kind, key, _)| (kind, key))
            .collect();
        let kept: std::collections::BTreeSet<(String, String)> =
            site.marks()?.into_iter().map(|m| (m.kind, m.key)).collect();
        let lost: Vec<_> = live.difference(&kept).collect();
        let coming: Vec<_> = kept.difference(&live).collect();
        if lost.is_empty() && coming.is_empty() {
            println!("{:<16} game and site hold the same marks", "in step");
        } else {
            println!();
            for (what, rows) in [
                (
                    "only in game — the next --promote-content DELETES these",
                    &lost,
                ),
                (
                    "only in site — the next --promote-content adds these",
                    &coming,
                ),
            ] {
                if rows.is_empty() {
                    continue;
                }
                println!("{} ({}):", what, rows.len());
                // Capped: a schema nobody has imported would print every
                // mark it has, and the number is the finding either way.
                for (kind, key) in rows.iter().take(20) {
                    println!("    {kind:<16} {key}");
                }
                if rows.len() > 20 {
                    println!("    ... and {} more", rows.len() - 20);
                }
            }
            println!();
            println!(
                "`--import-marks` carries game into site; it is additive and \
                          can be run twice."
            );
        }

        // And what has been ingested here directly, which is the third
        // answer to the same question: what does this server hold that a
        // rebuild from the workstation would not put back?
        let (n, last) = site.ingest_summary()?;
        println!();
        if n == 0 {
            println!("nothing has been ingested into this server directly.");
        } else {
            println!(
                "{n} ingest(s) recorded here, the most recent at {}",
                eqldb_core::fmt::datetime(last)
            );
            for e in site.ingests(10)? {
                println!(
                    "  {}  {:<12} {:<8} {}",
                    eqldb_core::fmt::datetime(e.ingested_at),
                    e.contributor,
                    e.arrived_by,
                    e.bundle_id
                );
                if !e.summary.is_empty() {
                    println!("      {}", e.summary);
                }
            }
        }
    }
    if list_accounts {
        admin::list_accounts(&site)?;
    }
    if let Some(name) = add_account.as_deref() {
        admin::add_account(&site, name, role("--add-account")?)?;
    }
    if let Some(name) = set_role.as_deref() {
        admin::set_role(&site, name, role("--set-role")?)?;
    }
    if let Some(name) = set_password.as_deref() {
        admin::set_password(&site, name)?;
    }
    if let Some(name) = disable_account.as_deref() {
        admin::disable_account(&site, name)?;
    }
    if let Some(name) = enable_account.as_deref() {
        admin::enable_account(&site, name)?;
    }
    Ok(())
}
