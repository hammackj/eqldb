//! Creating and administering accounts from a terminal.
//!
//! There is no signup and there must not be one yet, so every account on
//! this site is made here. These run on the machine the database is on,
//! reached through `eqldb-web`'s flags for the same reason the upload
//! commands are — see [`crate::uploads::admin`], which this is the shape of.
//!
//! # The password does not go on the command line
//!
//! It is read from the terminal with echo off, or from a pipe. Never from
//! argv, for the reason `main.rs` already refuses a database URL there:
//! `/proc/<pid>/cmdline` is mode 0444 and every local account can read it.
//! A password is worse than the database URL was, because it is the one
//! secret that is also a person's, and people reuse them.
//!
//! It is not read from the environment either. `/proc/<pid>/environ` is
//! 0400, which is why the database URL lives there — but an environment is
//! inherited by every child, and a shell that exported it has it in history.

use anyhow::{Context, Result};

use super::{Account, Role, Site};

/// Ask for a password twice, without echoing it.
///
/// Twice because there is no reset flow: a mistyped password on the only
/// admin account is an account nobody can use, on a site with nothing to
/// let them back in.
fn ask_password(prompt: &str) -> Result<String> {
    let first = read_secret(prompt)?;
    super::check_password(&first)?;
    let again = read_secret("Again: ")?;
    anyhow::ensure!(first == again, "those did not match");
    Ok(first)
}

/// One line from the terminal, with echo off where there is a terminal.
///
/// `stty` rather than a crate: turning off echo is two `Command`s and a
/// dependency here would be a dependency in the deployed binary. Where
/// stdin is not a terminal — a pipe from a password manager, which is a
/// reasonable way to do this — there is no echo to turn off and the input
/// is read as it comes.
fn read_secret(prompt: &str) -> Result<String> {
    use std::io::{BufRead, Write};

    let tty = stty(&["-echo"]).is_ok();
    if tty {
        eprint!("{prompt}");
        std::io::stderr().flush().ok();
    }
    let mut line = String::new();
    let read = std::io::stdin().lock().read_line(&mut line);
    if tty {
        // Restore before reporting anything, including a failure: leaving a
        // terminal with echo off is a broken shell, and the person is then
        // typing blind into whatever comes next.
        let _ = stty(&["echo"]);
        eprintln!();
    }
    read.context("reading a password")?;
    Ok(line.trim_end_matches(['\n', '\r']).to_string())
}

fn stty(args: &[&str]) -> Result<()> {
    let ok = std::process::Command::new("stty")
        .args(args)
        .stdin(std::process::Stdio::inherit())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    anyhow::ensure!(ok, "no terminal");
    Ok(())
}

/// Create an account.
///
/// # Why the first one must be an admin
///
/// Because nothing else can make the second. There is no signup, the only
/// path to an account is this command, and this command needs a shell on the
/// server. Creating a lone contributor produces a site that has a login and
/// no way to grant anybody anything — recoverable, but only by coming back
/// here, which is a confusing half-hour for no reason.
pub fn add_account(site: &Site, name: &str, role: Role) -> Result<Account> {
    let existing = site.accounts()?;
    if existing.is_empty() && role != Role::Admin {
        anyhow::bail!(
            "the first account has to be an admin -- nothing else can create the second.\n\
             Run this again with --role admin, then make the rest from that account."
        );
    }
    let password = ask_password("Password: ")?;
    let account = site.create_account(name, &password, role)?;
    println!(
        "created {} ({})",
        account.display_name,
        account.role.as_str()
    );
    if existing.is_empty() {
        println!();
        println!("That is the only account. It is also the only copy of it:");
        println!("the password is stored as an argon2 hash and cannot be read");
        println!("back, and there is no reset by email. Put it somewhere now.");
    }
    Ok(account)
}

/// Who has an account.
pub fn list_accounts(site: &Site) -> Result<()> {
    let accounts = site.accounts()?;
    if accounts.is_empty() {
        println!("no accounts. `--add-account NAME --role admin` makes the first.");
        return Ok(());
    }
    println!("{:<24} {:<12} {:<12} sessions", "name", "role", "created");
    for a in &accounts {
        let live = site.sessions_for(&a.id)?.len();
        let state = if a.enabled() {
            a.role.as_str().to_string()
        } else {
            "disabled".to_string()
        };
        println!(
            "{:<24} {:<12} {:<12} {}",
            a.display_name,
            state,
            day(a.created),
            if live == 0 {
                "-".to_string()
            } else {
                live.to_string()
            }
        );
    }
    Ok(())
}

/// A date, for a listing. Not a time: nothing here is answered by the minute.
fn day(t: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(t)
        .map(|d| d.date().to_string())
        .unwrap_or_else(|_| "-".to_string())
}

/// Find an account by the name a person typed, or say what is there.
fn find(site: &Site, name: &str) -> Result<Account> {
    match site.account_by_name(name)? {
        Some(a) => Ok(a),
        None => {
            let names: Vec<String> = site
                .accounts()?
                .into_iter()
                .map(|a| a.display_name)
                .collect();
            anyhow::bail!(
                "no account called {name:?}. There {}: {}",
                if names.len() == 1 { "is" } else { "are" },
                if names.is_empty() {
                    "none".to_string()
                } else {
                    names.join(", ")
                }
            )
        }
    }
}

/// Replace somebody's password. Every session they hold ends.
pub fn set_password(site: &Site, name: &str) -> Result<()> {
    let account = find(site, name)?;
    let password = ask_password(&format!("New password for {}: ", account.display_name))?;
    site.set_password(&account.id, &password)?;
    println!(
        "{} has a new password, and is signed out everywhere.",
        account.display_name
    );
    Ok(())
}

/// Change what somebody may do.
pub fn set_role(site: &Site, name: &str, role: Role) -> Result<()> {
    let account = find(site, name)?;
    // Refusing to remove the last admin, because the site would then have no
    // way to make another without a shell on the server. The same reason the
    // first account must be one.
    if account.role == Role::Admin && role != Role::Admin {
        let admins = site
            .accounts()?
            .into_iter()
            .filter(|a| a.role == Role::Admin && a.enabled())
            .count();
        anyhow::ensure!(
            admins > 1,
            "{} is the only admin. Promote somebody else first, or the site \
             has no way to grant anything without a shell on the server.",
            account.display_name
        );
    }
    let was = site.set_role(&account.id, role)?;
    println!(
        "{}: {} -> {}",
        account.display_name,
        was.as_str(),
        role.as_str()
    );
    Ok(())
}

/// Turn an account off, and end its sessions.
pub fn disable_account(site: &Site, name: &str) -> Result<()> {
    let account = find(site, name)?;
    if account.role == Role::Admin {
        let admins = site
            .accounts()?
            .into_iter()
            .filter(|a| a.role == Role::Admin && a.enabled())
            .count();
        anyhow::ensure!(admins > 1, "{} is the only admin.", account.display_name);
    }
    site.disable_account(&account.id)?;
    println!(
        "{} is disabled and signed out everywhere.",
        account.display_name
    );
    Ok(())
}

pub fn enable_account(site: &Site, name: &str) -> Result<()> {
    let account = find(site, name)?;
    site.enable_account(&account.id)?;
    println!("{} can sign in again.", account.display_name);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site() -> Site {
        Site::scratch().unwrap()
    }

    #[test]
    fn the_last_admin_cannot_be_demoted_or_disabled() {
        let s = site();
        let a = s
            .create_account("Hammackj", "correct horse battery staple", Role::Admin)
            .unwrap();
        s.create_account("Somebody", "a long enough password", Role::Contributor)
            .unwrap();

        assert!(set_role(&s, "Hammackj", Role::Editor).is_err());
        assert!(disable_account(&s, "Hammackj").is_err());
        assert_eq!(s.account(&a.id).unwrap().unwrap().role, Role::Admin);
        assert!(s.account(&a.id).unwrap().unwrap().enabled());

        // With a second admin it is allowed, which is the half that proves
        // the count is being read rather than the role compared to Admin.
        set_role(&s, "Somebody", Role::Admin).unwrap();
        set_role(&s, "Hammackj", Role::Editor).unwrap();
        assert_eq!(s.account(&a.id).unwrap().unwrap().role, Role::Editor);
    }

    #[test]
    fn a_disabled_admin_does_not_count_as_the_second_one() {
        // The failure this catches: two admins, one disabled, demote the
        // other, and the site has no admin who can sign in. `enabled()` in
        // the filter is the whole fix and it is invisible from the outside.
        let s = site();
        s.create_account("Hammackj", "correct horse battery staple", Role::Admin)
            .unwrap();
        s.create_account("Retired", "a long enough password", Role::Admin)
            .unwrap();
        disable_account(&s, "Retired").unwrap();
        assert!(
            set_role(&s, "Hammackj", Role::Editor).is_err(),
            "demoting the only admin who can sign in was allowed"
        );
    }

    #[test]
    fn an_unknown_name_says_which_names_there_are() {
        let s = site();
        s.create_account("Hammackj", "correct horse battery staple", Role::Admin)
            .unwrap();
        let e = find(&s, "hamackj").unwrap_err().to_string();
        assert!(e.contains("hamackj"), "{e}");
        assert!(e.contains("Hammackj"), "{e}");
    }

    #[test]
    fn the_first_account_must_be_an_admin() {
        // add_account asks for a password, so this checks the refusal that
        // happens before it does -- which is the point: the check must come
        // first, or somebody types a password twice and is then told no.
        let s = site();
        let e = add_account(&s, "Somebody", Role::Contributor)
            .unwrap_err()
            .to_string();
        assert!(e.contains("first account has to be an admin"), "{e}");
        assert!(s.accounts().unwrap().is_empty());
    }
}
