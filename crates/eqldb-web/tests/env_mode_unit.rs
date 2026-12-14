//! `load_env` refuses a settings file anyone but its owner can read.
//!
//! The file holds three live database passwords. Everything downstream of it
//! already treats that string as secret — `deploy.sh` rsyncs the server's
//! copy with `--chmod=F600`, the systemd unit is 0600, and both binaries
//! refuse a `postgresql://` URL on `--db` because argv is mode 0444. The
//! source of the credential was the one copy nothing checked, and it was
//! 0644 on the workstation until 4 Sep 2026.
//!
//! That was not reachable in practice — the home directory is 0700, so nothing
//! could traverse to it — but the mode was the only thing that would still be
//! true after a restore, a copy onto a shared box, or a `chmod 755 ~`.
//!
//! This runs the real function out of `deploy/lib.sh` rather than asserting
//! that the text of the check exists, because a check that is present and
//! wrong looks exactly like a check that is present and right.

use std::path::PathBuf;
use std::process::Command;

/// The least a settings file needs for `load_env` to reach its end.
///
/// No credential in it -- the URL has no password: the check under test is
/// about the mode, and a fixture holding a plausible password is a fixture
/// somebody greps for one day. A URL it must have, since EQLDB-179 made one
/// required.
const FIXTURE: &str = "\
DEPLOY_HOST=deploy@example.invalid
DEPLOY_DIR=/srv/eqldb
DEPLOY_BASE_URL=https://eqldb.example.invalid
DEPLOY_DB=postgresql://eqldb_web@127.0.0.1/eqldb
";

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Source `deploy/lib.sh`, call `load_env` on a file at `mode`, and say what
/// happened: `Ok(())` for a load that went through, `Err(stderr)` for a
/// refusal.
fn load_env_at(mode: u32) -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("eqldb-envmode-{}-{mode}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    let env_file = dir.join("deploy.env");
    std::fs::write(&env_file, FIXTURE).expect("writing the fixture");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&env_file, std::fs::Permissions::from_mode(mode))
            .expect("setting the mode");
    }

    let out = Command::new("bash")
        .arg("-c")
        .arg(format!(
            ". {}/deploy/lib.sh && load_env {} && echo LOADED",
            repo().display(),
            env_file.display()
        ))
        .output()
        .expect("running bash");

    let _ = std::fs::remove_dir_all(&dir);

    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if out.status.success() && stdout.contains("LOADED") {
        Ok(())
    } else {
        Err(stderr)
    }
}

#[test]
#[cfg(unix)]
fn a_settings_file_only_its_owner_can_read_is_loaded() {
    for mode in [0o600, 0o400, 0o700] {
        load_env_at(mode)
            .unwrap_or_else(|e| panic!("mode {mode:o} was refused, and it should not be:\n{e}"));
    }
}

#[test]
#[cfg(unix)]
fn a_settings_file_anyone_else_can_read_stops_the_deploy() {
    // 0644 is the one that was real. 0640 is the tempting compromise — a
    // group-readable credential is still a credential somebody else can read.
    for mode in [0o644, 0o640, 0o604, 0o666] {
        let err = load_env_at(mode).err().unwrap_or_else(|| {
            panic!(
                "mode {mode:o} loaded. A settings file holding three database \
                 passwords is readable by somebody other than its owner and \
                 nothing said so."
            )
        });
        assert!(
            err.contains("chmod 600"),
            "mode {mode:o} was refused without saying how to fix it:\n{err}"
        );
    }
}

/// And it refuses rather than warning.
///
/// A warning in a deploy log is read afterwards, if at all — the same reason
/// `--shrink-check` refuses instead of reporting. This asserts the exit
/// status, which is the difference between the two.
#[test]
#[cfg(unix)]
fn the_refusal_is_a_refusal_and_not_a_note() {
    let dir = std::env::temp_dir().join(format!("eqldb-envmode-exit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let env_file = dir.join("deploy.env");
    std::fs::write(&env_file, FIXTURE).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&env_file, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    let out = Command::new("bash")
        .arg("-c")
        .arg(format!(
            ". {}/deploy/lib.sh && load_env {}",
            repo().display(),
            env_file.display()
        ))
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        !out.status.success(),
        "a loose settings file exited 0, so every script that sources it carries on"
    );
}
