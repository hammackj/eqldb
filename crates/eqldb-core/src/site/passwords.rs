//! Passwords and names: the limits, the checks, and the Argon2 hash.
//! Moved out of site.rs by EQLDB-204.

use super::*;

/// The shortest password this accepts.
///
/// Twelve, not eight. There is no signup here — every account is created by
/// an admin for somebody who was asked — so the usual argument that a long
/// minimum drives people to `Password1!` does not apply to this population.
pub const MIN_PASSWORD: usize = 12;

/// A PHC string for a password nobody has, used to spend the same time on an
/// unknown username as on a known one. Generated once at build time would be
/// nicer; a constant is honest, because its only property that matters is
/// that no input verifies against it.
pub(crate) const DUMMY_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$\
                          c2FsdHNhbHRzYWx0c2FsdA$\
                          Nl7YQqL2n0DQMFXbT5DZ3vFdVw3pGmv1Y7mzUqLzPKk";

/// The longest password this accepts, in bytes.
///
/// Bytes rather than characters, because what is being bounded is the work:
/// Argon2 hashes bytes, and a limit in characters puts no ceiling on them.
///
/// The same number bounds creating a password and verifying one, and it has
/// to be the same number in both places. A verify limit *below* the create
/// limit would accept a password and then refuse to let its owner in, which
/// is the kind of bug that looks like a forgotten password and is not.
pub const MAX_PASSWORD: usize = 1024;

/// The longest username this accepts, in bytes.
///
/// A username here is somebody's display name folded by [`key`], and there
/// is no signup: every one was typed by an admin for a person. 128 bytes is
/// far past any of them and still small enough that folding one is free.
pub const MAX_USERNAME: usize = 128;

/// Refuse a password before it is hashed.
///
/// Length only. No character-class rule: they are known to produce worse
/// passwords, and this is not the place to relitigate that.
pub fn check_password(password: &str) -> Result<()> {
    anyhow::ensure!(
        password.chars().count() >= MIN_PASSWORD,
        "a password needs at least {MIN_PASSWORD} characters"
    );
    // Argon2 will hash anything, but a megabyte pasted into a login form is
    // a way to spend the server's CPU without an account.
    anyhow::ensure!(
        password.len() <= MAX_PASSWORD,
        "that password is implausibly long"
    );
    Ok(())
}

/// Refuse a display name before it becomes an account.
///
/// The upper bound is what [`Site::sign_in`] relies on. It refuses an
/// oversized username without touching the database, which is only sound
/// because no account can have one -- so this is the half of that pair that
/// makes the other half correct, and the two share [`MAX_USERNAME`].
pub fn check_display_name(display_name: &str) -> Result<()> {
    let name = display_name.trim();
    anyhow::ensure!(!name.is_empty(), "an account needs a name");
    anyhow::ensure!(
        name.len() <= MAX_USERNAME,
        "that name is implausibly long -- {MAX_USERNAME} bytes at most"
    );
    Ok(())
}

/// Hash a password into a PHC string.
///
/// Argon2id at the RustCrypto defaults, which are the OWASP recommendation:
/// 19 MiB, two passes, one lane. The parameters live inside the returned
/// string, so raising them later verifies old hashes unchanged — that is the
/// whole reason for storing PHC rather than a bare digest.
pub fn hash_password(password: &str) -> Result<String> {
    use argon2::password_hash::PasswordHasher;
    // 16 bytes of salt, from the one random source this codebase has, rather
    // than from `rand`: argon2's own generator would pull a second RNG crate
    // in to do what /dev/urandom already does. Raw bytes since argon2 0.6,
    // which encodes them into the PHC string itself.
    let mut raw = [0u8; 16];
    crate::uploads::admin::getrandom(&mut raw)?;
    argon2::Argon2::default()
        .hash_password_with_salt(password.as_bytes(), &raw)
        .map(|h| h.to_string())
        .map_err(|e| anyhow::anyhow!("hashing a password: {e}"))
}

/// Check a password against a stored PHC string.
///
/// `false` for a malformed hash as well as a wrong password. A row this
/// cannot parse must not be a row that lets somebody in, and the two cases
/// have the same consequence for the caller.
pub fn verify_password(password: &str, phc: &str) -> bool {
    use argon2::password_hash::{phc::PasswordHash, PasswordVerifier};
    let Ok(parsed) = PasswordHash::new(phc) else {
        return false;
    };
    argon2::Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}
