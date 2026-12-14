//! Identifying an uploaded log, and deciding what is new in it.
//!
//! # Why the parser's identity does not work here
//!
//! eqlparser identifies a log by a hash of its path and remembers how many
//! bytes of it it has read, so a second run picks up where the first stopped.
//! That is exactly right on one machine and useless the moment a log arrives
//! over HTTP: the same file uploaded from two directories would be two logs,
//! the same file uploaded twice would be new both times, and nobody's path is
//! anybody else's business anyway.
//!
//! # What identifies a log instead
//!
//! A log is appended to while it is played. The beginning never moves, so the
//! beginning is the identity and the length is the progress:
//!
//!   * `log_key` — SHA-256 of the first 64 KiB (or of the whole file, if it is
//!     shorter). Stable across every append.
//!   * `bytes` — how much is held.
//!   * `digest` — SHA-256 of the whole of what is held, so a claim to extend
//!     it can be checked instead of believed.
//!
//! A log that was rotated or truncated has a different beginning, so it gets a
//! different key and is treated as the different log it is.
//!
//! # The four things an upload can be
//!
//! [`Verdict`] enumerates them, and the useful one is `Appended`: somebody who
//! plays for an hour and uploads again should send a 120 MB file and have
//! eqldb take the last few thousand lines. The check is not "is this file
//! bigger" but "is what I already hold a prefix of it", which is why the
//! stored digest exists.

pub mod admin;
pub mod state;
pub use state::UploadState;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// How much of the file decides its identity.
///
/// Big enough that two different logs cannot collide by both opening with the
/// client's banner and a few zone lines; small enough to hash on every upload
/// without thinking about it. A day's play is megabytes, so this is always the
/// unchanging part.
pub const KEY_PREFIX: usize = 64 * 1024;

/// What an upload turned out to be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Verdict {
    /// A log eqldb has not seen.
    New { bytes: u64 },
    /// The same log, longer. Only the tail is new.
    Appended { had: u64, now: u64, new_bytes: u64 },
    /// Byte for byte what is already held. Nothing to do, and saying so is
    /// more use than a silent success — it tells the contributor their last
    /// upload landed.
    Unchanged { bytes: u64 },
    /// Shorter than the copy already held.
    ///
    /// Distinct from [`Verdict::Diverged`] and it matters, because the two are
    /// told apart by nothing except which is true. This one is what an older
    /// copy looks like: a second machine, a backup, a log restored from before
    /// the last session. Nothing is wrong with it and nothing needs doing --
    /// the held copy already contains everything it has, if it is the same log.
    ///
    /// Deliberately not claiming it *is* a prefix. Proving that needs the held
    /// bytes, which are compressed on disk, and the answer would not change
    /// what happens: shorter is not an append either way. So it says what was
    /// measured -- shorter -- rather than the more useful thing it did not
    /// check.
    Shorter { had: u64, now: u64 },
    /// Shares a beginning with a log already held but disagrees with it before
    /// the end of what is held. Not an append; something was edited, or two
    /// files genuinely begin the same way. Refused rather than guessed at,
    /// because the alternative is silently rewriting history somebody else may
    /// already have read.
    Diverged { had: u64, differs_at: u64 },
}

impl Verdict {
    /// Whether this upload gives eqldb anything it did not have.
    pub fn is_new(&self) -> bool {
        matches!(self, Verdict::New { .. } | Verdict::Appended { .. })
    }

    /// A sentence for the contributor.
    pub fn describe(&self) -> String {
        match self {
            Verdict::New { bytes } => format!("new log, {bytes} bytes"),
            Verdict::Appended {
                had,
                now,
                new_bytes,
            } => {
                format!("appended: held {had}, now {now}, {new_bytes} new")
            }
            Verdict::Unchanged { bytes } => {
                format!("already held, all {bytes} bytes of it")
            }
            Verdict::Shorter { had, now } => format!(
                "already hold a longer copy: {had} bytes here against the {now} \
                 sent, so there is nothing in this that is not already in it"
            ),
            Verdict::Diverged { had, differs_at } => format!(
                "refused: this starts like a log already held but differs at \
                 byte {differs_at} of the {had} held"
            ),
        }
    }
}

/// Where a log key is stored, whichever extension it landed under.
///
/// `.log.gz` where the server compressed it, `.log` where it arrived already
/// compressed in a format we did not choose.
pub fn store_path(dir: &std::path::Path, log_key: &str) -> Option<std::path::PathBuf> {
    ["log.gz", "log"]
        .iter()
        .map(|ext| dir.join(format!("{log_key}.{ext}")))
        .find(|p| p.exists())
}

/// The digest of the first `n` bytes of a stored log, expanding it if it is
/// compressed.
///
/// Needed to tell an older copy from an edited one when the upload is shorter
/// than what is held. Both look identical from the incoming side -- fewer
/// bytes than the stored copy -- and the difference matters: one is somebody
/// sending yesterday's file from another machine, and the other is a log that
/// disagrees with the one this site has been drawing facts from.
///
/// Guessing either way is wrong in a way that costs something. Calling an
/// older copy "diverged" tells a contributor their log is corrupt when it is
/// fine; calling an edited one "older" tells them there is nothing to do when
/// there is. So this reads the held bytes and settles it.
///
/// The cost is a decompress of up to `n` bytes, which is bounded by the size
/// of the *incoming* file rather than the held one -- it stops as soon as it
/// has enough.
pub fn held_prefix_digest(stored: &std::path::Path, n: u64) -> std::io::Result<String> {
    use std::io::Read;
    let file = std::fs::File::open(stored)?;
    let mut head = [0u8; 2];
    let gz = {
        let mut probe = std::fs::File::open(stored)?;
        let got = probe.read(&mut head)?;
        got >= 2 && head[0] == 0x1f && head[1] == 0x8b
    };
    let mut src: Box<dyn Read> = if gz {
        // Every member, as `expand_in_place` reads them (EQLDB-261).
        Box::new(flate2::read::MultiGzDecoder::new(file))
    } else {
        Box::new(file)
    };
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut left = n;
    while left > 0 {
        let want = (left as usize).min(buf.len());
        let got = src.read(&mut buf[..want])?;
        if got == 0 {
            break;
        }
        h.update(&buf[..got]);
        left -= got as u64;
    }
    Ok(crate::hex(&h.finalize()))
}

/// The identity of a log, from its opening bytes.
pub fn log_key(content: &[u8]) -> String {
    let head = &content[..content.len().min(KEY_PREFIX)];
    let mut h = Sha256::new();
    h.update(b"eqldb-log-v1\0");
    h.update(head);
    crate::hex(&h.finalize())
}

/// SHA-256 of a whole file, as stored.
pub fn digest(content: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(content);
    crate::hex(&h.finalize())
}

/// How much is read at a time when hashing a file on disk.
///
/// A log is 120 MB and there may be several uploads in flight, so nothing here
/// holds a whole one. 64 KiB is a comfortable read and happens to be
/// [`KEY_PREFIX`], which makes the first chunk the identity.
const CHUNK: usize = 64 * 1024;

/// SHA-256 of a whole file on disk, and its size.
///
/// The picture equivalent of [`fingerprint`], and a separate function because
/// the difference is the point rather than an omission. A log's identity is
/// its *first* 64 KiB, so that a later upload of the same log with more
/// appended is recognised as the same log grown; a picture is never appended
/// to, so the whole file is the identity and there is no prefix to diverge
/// from. Computing a head hash for a picture would produce a number that means
/// nothing and invites somebody to compare two pictures by their first 64 KiB,
/// which for two JPEGs out of the same camera settings is not as distinct as
/// it looks.
pub fn digest_whole(path: &std::path::Path) -> std::io::Result<(String, u64)> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut whole = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut bytes = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        whole.update(&buf[..n]);
        bytes += n as u64;
    }
    Ok((crate::hex(&whole.finalize()), bytes))
}

/// The identity and digest of a log already written to disk.
///
/// Returns `(log_key, digest, bytes)` in one pass. The alternative is three
/// passes over 120 MB to answer three questions about the same bytes.
pub fn fingerprint(path: &std::path::Path) -> std::io::Result<(String, String, u64)> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut whole = Sha256::new();
    let mut head = Sha256::new();
    head.update(b"eqldb-log-v1\0");
    let mut buf = vec![0u8; CHUNK];
    let mut bytes = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        whole.update(&buf[..n]);
        // Only the first KEY_PREFIX bytes decide the identity.
        if bytes < KEY_PREFIX as u64 {
            let want = (KEY_PREFIX as u64 - bytes).min(n as u64) as usize;
            head.update(&buf[..want]);
        }
        bytes += n as u64;
    }
    Ok((
        crate::hex(&head.finalize()),
        crate::hex(&whole.finalize()),
        bytes,
    ))
}

/// The digest of a file's first `n` bytes.
///
/// What makes an append checkable: the stored copy's digest is compared
/// against the same span of the incoming file, so an edit before the end of
/// what is held is caught rather than appended onto.
pub fn prefix_digest(path: &std::path::Path, n: u64) -> std::io::Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut left = n;
    while left > 0 {
        let want = (left as usize).min(buf.len());
        let got = file.read(&mut buf[..want])?;
        if got == 0 {
            break;
        }
        h.update(&buf[..got]);
        left -= got as u64;
    }
    Ok(crate::hex(&h.finalize()))
}

/// [`classify`], for a file too big to hold in memory.
///
/// The same four outcomes and the same rules; it just reads the bytes off the
/// disk twice rather than keeping 120 MB of them about. `now` and the incoming
/// digest come from [`fingerprint`], which the caller has already run to learn
/// the log's identity.
pub fn classify_file(
    path: &std::path::Path,
    now: u64,
    held: Option<(u64, &str)>,
) -> std::io::Result<Verdict> {
    let Some((had, held_digest)) = held else {
        return Ok(Verdict::New { bytes: now });
    };
    if now < had {
        // Shorter, which cannot be an append. Reported as what it is rather
        // than as a disagreement: calling an older copy "diverged" tells a
        // contributor their log is edited or corrupt when the ordinary cause
        // is that they sent yesterday's file from another machine.
        return Ok(Verdict::Shorter { had, now });
    }
    if prefix_digest(path, had)? != held_digest {
        // Without the old bytes there is nothing to compare position by
        // position, so the honest answer is "somewhere in the first `had`".
        return Ok(Verdict::Diverged { had, differs_at: 0 });
    }
    Ok(if now == had {
        Verdict::Unchanged { bytes: now }
    } else {
        Verdict::Appended {
            had,
            now,
            new_bytes: now - had,
        }
    })
}

/// Decide what an upload is, given what is already held for that log.
///
/// `held` is `(bytes, digest)` of the stored copy, or `None` for a log never
/// seen. The incoming bytes are not trusted to extend the stored copy: the
/// first `bytes` of them are hashed and compared, so an edited file is caught
/// rather than appended onto.
pub fn classify(incoming: &[u8], held: Option<(u64, &str)>) -> Verdict {
    let now = incoming.len() as u64;
    let Some((had, held_digest)) = held else {
        return Verdict::New { bytes: now };
    };

    // Shorter than what is held cannot be an append. It is either the same log
    // truncated or a stale copy, and neither is something to act on.
    if now < had {
        return Verdict::Shorter { had, now };
    }

    let prefix = &incoming[..had as usize];
    if digest(prefix) != held_digest {
        return Verdict::Diverged {
            had,
            differs_at: first_difference(prefix, held_digest),
        };
    }

    if now == had {
        Verdict::Unchanged { bytes: now }
    } else {
        Verdict::Appended {
            had,
            now,
            new_bytes: now - had,
        }
    }
}

/// Where a mismatching prefix stops agreeing.
///
/// Only the digests are kept, not the old bytes, so this cannot actually find
/// the offset — it reports the length of what is held, which is the honest
/// answer to "how much of this do I know is wrong". Named for what a caller
/// wants rather than for what it can prove, and saying so here rather than
/// letting the field's name imply a precision it does not have.
fn first_difference(prefix: &[u8], _held_digest: &str) -> u64 {
    prefix.len() as u64
}

#[cfg(test)]
mod file_tests {
    use super::*;
    use std::io::Write;

    fn scratch(name: &str, body: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("eqldb-up-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        std::fs::File::create(&p).unwrap().write_all(body).unwrap();
        p
    }

    /// The streaming path and the in-memory one must agree, on a file long
    /// enough to cross the chunk boundary in both hashes.
    ///
    /// The identity is the first 64 KiB and the reads are 64 KiB, so an
    /// off-by-one in "how much of this chunk still counts towards the key"
    /// would show up only above that size — which is every real log and no
    /// small fixture.
    #[test]
    fn hashing_a_file_agrees_with_hashing_a_slice() {
        // Deliberately not a multiple of the chunk size.
        let body: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let p = scratch("agree.log", &body);

        let (key, dig, bytes) = fingerprint(&p).unwrap();
        assert_eq!(bytes, body.len() as u64);
        assert_eq!(key, log_key(&body), "identity");
        assert_eq!(dig, digest(&body), "whole-file digest");
        assert_eq!(prefix_digest(&p, 1234).unwrap(), digest(&body[..1234]));

        std::fs::remove_file(&p).ok();
    }

    /// And the four verdicts come out the same either way.
    #[test]
    fn the_verdicts_agree_too() {
        let head: Vec<u8> = (0..100_000u32).map(|i| (i % 97) as u8).collect();
        let mut longer = head.clone();
        longer.extend(std::iter::repeat_n(b'x', 5_000));
        let mut edited = head.clone();
        edited[80_000] ^= 0xff;

        for (name, body) in [("head", &head), ("longer", &longer), ("edited", &edited)] {
            let p = scratch(&format!("{name}.log"), body);
            let (_, _, bytes) = fingerprint(&p).unwrap();
            let held = (head.len() as u64, digest(&head));
            assert_eq!(
                classify_file(&p, bytes, Some((held.0, &held.1))).unwrap(),
                match classify(body, Some((held.0, &held.1))) {
                    // The file path cannot say where a mismatch starts,
                    // having kept only the digest — see classify_file.
                    Verdict::Diverged { had, .. } => Verdict::Diverged { had, differs_at: 0 },
                    other => other,
                },
                "{name}"
            );
            std::fs::remove_file(&p).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(n: usize, fill: u8) -> Vec<u8> {
        vec![fill; n]
    }

    #[test]
    fn a_log_keeps_its_identity_as_it_grows() {
        // The whole point: play for an hour, upload the same file again, and
        // it is the same log with more in it.
        let monday = log(KEY_PREFIX * 2, b'a');
        let mut tuesday = monday.clone();
        tuesday.extend_from_slice(b"more play\n");
        assert_eq!(log_key(&monday), log_key(&tuesday));

        let held = Some((monday.len() as u64, digest(&monday)));
        let v = classify(&tuesday, held.as_ref().map(|(b, d)| (*b, d.as_str())));
        assert_eq!(
            v,
            Verdict::Appended {
                had: monday.len() as u64,
                now: tuesday.len() as u64,
                new_bytes: 10
            }
        );
        assert!(v.is_new());
    }

    #[test]
    fn the_same_upload_twice_is_not_new_data() {
        let l = log(1000, b'x');
        let held = (l.len() as u64, digest(&l));
        let v = classify(&l, Some((held.0, held.1.as_str())));
        assert_eq!(v, Verdict::Unchanged { bytes: 1000 });
        assert!(!v.is_new(), "re-uploading counted as new data");
    }

    #[test]
    fn a_never_seen_log_is_new() {
        let v = classify(&log(10, b'q'), None);
        assert_eq!(v, Verdict::New { bytes: 10 });
        assert!(v.is_new());
    }

    #[test]
    fn an_edited_log_is_refused_rather_than_appended() {
        // Same opening, so the same identity, but the middle changed. Taking
        // the tail would splice two different histories together and leave
        // the join undetectable.
        let original = log(KEY_PREFIX + 500, b'a');
        let mut edited = original.clone();
        edited[KEY_PREFIX + 100] = b'z';
        edited.extend_from_slice(b"and more\n");
        assert_eq!(log_key(&original), log_key(&edited), "identity should hold");

        let d = digest(&original);
        let v = classify(&edited, Some((original.len() as u64, d.as_str())));
        assert!(matches!(v, Verdict::Diverged { .. }), "got {v:?}");
        assert!(!v.is_new());
    }

    #[test]
    fn a_truncated_log_is_a_different_log() {
        // Rotation: the client starts a new file. It does not share the old
        // beginning, so it is not the old log and must not resume from its
        // length.
        let old = log(KEY_PREFIX * 2, b'a');
        let rotated = log(KEY_PREFIX * 2, b'b');
        assert_ne!(log_key(&old), log_key(&rotated));
    }

    #[test]
    fn a_shorter_upload_does_not_rewind_what_is_held() {
        let full = log(2000, b'a');
        let stale = log(500, b'a');
        let d = digest(&full);
        let v = classify(&stale, Some((full.len() as u64, d.as_str())));
        // `Shorter`, not `Diverged`. This fixture is a genuine *prefix* of what
        // is held -- 500 bytes of the same log -- and calling that a divergence
        // told a contributor their log disagreed with the site's copy when it
        // agreed with every byte of it. The property the name is about is
        // unchanged: nothing is rewound either way.
        assert_eq!(
            v,
            Verdict::Shorter {
                had: 2000,
                now: 500
            }
        );
        assert!(!v.is_new(), "an older copy gives eqldb nothing new");
    }

    /// Shorter and *edited* is a different thing, and `classify` cannot tell.
    ///
    /// It is handed only the held file's length and whole-file digest, so a
    /// shorter upload can be compared against neither. Both cases come back
    /// `Shorter`, which is what was actually measured. Telling them apart
    /// needs the held bytes, which is `held_prefix_digest` and lives where the
    /// stored file is.
    #[test]
    fn classify_does_not_claim_a_shorter_upload_is_a_prefix() {
        let full = log(2000, b'a');
        let edited = log(500, b'z');
        let d = digest(&full);
        assert_eq!(
            classify(&edited, Some((full.len() as u64, d.as_str()))),
            Verdict::Shorter {
                had: 2000,
                now: 500
            },
            "the verdict says shorter, which is true, rather than guessing which kind"
        );
    }

    /// And the thing that does tell them apart, against a real file.
    #[test]
    fn the_held_bytes_settle_older_from_edited() {
        let dir = std::env::temp_dir().join(format!("eqldb-prefix-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        let full = log(2000, b'a');
        let stored = dir.join("held.log");
        std::fs::write(&stored, &full).unwrap();

        let older = log(500, b'a');
        let edited = log(500, b'z');
        let head = held_prefix_digest(&stored, 500).unwrap();
        assert_eq!(head, digest(&older[..500]), "an earlier copy matches");
        assert_ne!(head, digest(&edited[..500]), "an edited one does not");

        // And through gzip, which is how a log is actually stored.
        let gz = dir.join("held.log.gz");
        {
            use std::io::Write;
            let mut enc = flate2::write::GzEncoder::new(
                std::fs::File::create(&gz).unwrap(),
                flate2::Compression::default(),
            );
            enc.write_all(&full).unwrap();
            enc.finish().unwrap();
        }
        assert_eq!(
            held_prefix_digest(&gz, 500).unwrap(),
            head,
            "a compressed copy answers the same as a plain one"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_log_shorter_than_the_prefix_still_has_an_identity() {
        let tiny = b"[Thu Aug 13 18:25:04 2026] You feel replenished.\n";
        assert_eq!(log_key(tiny), log_key(tiny));
        assert_ne!(log_key(tiny), log_key(b"something else"));
    }
}

/// Whether a file's first bytes say it is already a compressed container.
///
/// Checked rather than assumed from the name: a contributor who gzips a log
/// and calls it `.txt` still sends compressed bytes, and one who names a plain
/// file `.gz` still sends plain ones. The magic numbers are the only thing
/// that knows, and the cost of being wrong is either storing something twice
/// compressed or storing something raw and calling it compressed.
///
/// The list is what a person plausibly reaches for when told to compress a
/// log. It is not exhaustive and does not need to be: an unrecognised format
/// gets gzipped, which wastes a little space on an already-compact file and
/// loses nothing.
pub fn looks_compressed(head: &[u8]) -> bool {
    const MAGIC: &[&[u8]] = &[
        b"\x1f\x8b",           // gzip
        b"\x28\xb5\x2f\xfd",   // zstd
        b"BZh",                // bzip2
        b"\xfd7zXZ\x00",       // xz
        b"PK\x03\x04",         // zip
        b"7z\xbc\xaf\x27\x1c", // 7z
        b"\x04\x22\x4d\x18",   // lz4
        b"\x5d\x00\x00",       // lzma, alone
        b"Rar!\x1a\x07",       // rar
    ];
    MAGIC.iter().any(|m| head.starts_with(m))
}

#[cfg(test)]
mod compressed_tests {
    use super::*;

    /// The magic numbers, and the two ways of getting this wrong.
    #[test]
    fn compression_is_read_from_the_bytes_not_the_name() {
        assert!(looks_compressed(b"\x1f\x8b\x08\x00"));
        assert!(looks_compressed(b"\x28\xb5\x2f\xfd\x00"));
        assert!(looks_compressed(b"BZh9"));
        assert!(looks_compressed(b"PK\x03\x04"));
        // A log. The client's first line is a timestamp in brackets.
        assert!(!looks_compressed(b"[Thu Aug 20 12:00:00 2026] You have"));
        assert!(!looks_compressed(b""));
        // Shorter than the shortest magic number, and not a panic.
        assert!(!looks_compressed(b"\x1f"));
    }
}

/// Whether a contributor's name may be used as a directory.
///
/// It becomes one twice: `eqldb-web` writes uploads to `<uploads>/<who>` and
/// `eqldb-ingest --forget-log` removes `<work>/<who>` with `remove_dir_all`.
/// The second is why this is a function rather than a check written out where
/// it is needed -- it was written out in the first place and not the second,
/// and `--forget-log '../outside:k'` deleted a directory outside the work
/// tree. Recursively.
///
/// Not attacker-controlled: a name is whatever an operator typed after
/// `--issue-token`. That is why it is a footgun rather than a vulnerability,
/// and it is also exactly why one of the two call sites had no check --
/// "trusted because of where it came from" is how a path bug survives being
/// read.
pub fn name_is_a_safe_directory(who: &str) -> bool {
    !who.is_empty()
        && who.len() <= 64
        && who != "."
        && who != ".."
        && who
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

#[cfg(test)]
mod name_tests {
    use super::name_is_a_safe_directory as ok;

    #[test]
    fn a_contributor_name_that_is_a_path_is_refused() {
        assert!(ok("hammackj"));
        assert!(ok("a-contributor_2"));
        assert!(ok("name.with.dots"));

        // The one that actually happened.
        assert!(!ok("../outside"));
        assert!(!ok(".."));
        assert!(!ok("."));
        assert!(!ok("/etc"));
        assert!(!ok("a/b"));
        assert!(!ok("a\\b"));
        assert!(!ok(""));
        assert!(!ok(&"x".repeat(65)));
        // A null byte truncates a path in the C library underneath.
        assert!(!ok("ok\0/etc"));
    }
}

/// What a compressed upload expanded to, or that it would not fit.
#[derive(Debug)]
pub enum Expanded {
    /// It was not compressed. Nothing was done.
    NotCompressed,
    /// Replaced in place with its contents, this many bytes.
    Expanded(u64),
    /// It expands past the ceiling. Nothing was kept.
    TooBig,
    /// It claims a format this cannot open. Left as it is.
    UnknownFormat,
}

/// Replace a gzipped upload with what it contains, up to `ceiling` bytes.
///
/// # Why this happens at all
///
/// Uploads used to be stored as they arrived, compressed or not, and were
/// identified by the bytes that arrived. That made a compressed log a
/// second-class one in a way that was invisible until somebody looked: the
/// same log sent raw and gzipped was *two logs*, and appending to a gzipped
/// log read as a whole new log every time, because gzip output is not a prefix
/// of the gzip of a longer input.
///
/// Contributors will gzip. A session is 120 MB and compresses to twelve, and
/// anybody uploading over a home connection will do the obvious thing. So the
/// choice was between a fast path that quietly loses append detection and
/// counting the same log repeatedly, or expanding on receipt. Expanding wins:
/// after this everything downstream — the sniff, the identity, the append
/// check, the quota — sees the log itself, and how it travelled stops
/// mattering.
///
/// # The ceiling is the whole safety argument
///
/// Decompressing something a stranger sent is how a small upload becomes a
/// large disk. The output is capped at `ceiling` and abandoned the moment it
/// is passed, so a bomb costs what an ordinary large upload costs and no more.
///
/// The cost that remains, and is deliberate: an upload of a few kilobytes can
/// make the server write up to `ceiling` bytes of temporary file before being
/// refused. That is the same disk a raw upload of `ceiling` bytes already
/// costs, so it widens the bandwidth-to-disk ratio and not the disk. The
/// temporary file is removed on every path out.
pub fn expand_in_place(path: &std::path::Path, ceiling: u64) -> std::io::Result<Expanded> {
    use std::io::{Read, Write};

    let mut head = [0u8; 8];
    let read = {
        let mut f = std::fs::File::open(path)?;
        let mut n = 0;
        while n < head.len() {
            match f.read(&mut head[n..])? {
                0 => break,
                k => n += k,
            }
        }
        n
    };
    let head = &head[..read];
    if !looks_compressed(head) {
        return Ok(Expanded::NotCompressed);
    }
    if !head.starts_with(b"\x1f\x8b") {
        // zstd, xz, zip, 7z, rar. Accepted and stored as they came, as
        // before: there is no decoder here for them, and adding five is not
        // the same job as making gzip work properly.
        return Ok(Expanded::UnknownFormat);
    }

    let out_path = path.with_extension("expanding");

    // The half-written file is removed on every way out of this, including
    // the error ones. It was not, and a body that says gzip and then is not
    // -- which costs an attacker nothing to send -- left a file behind on
    // each attempt. Small files, and unbounded in number.
    let expand = |out_path: &std::path::Path| -> std::io::Result<Option<u64>> {
        let src = std::fs::File::open(path)?;
        // `MultiGzDecoder`, not `GzDecoder`: the latter stops after the first
        // member and calls that the end, so `cat a.gz b.gz` came back as `a`
        // and replaced the upload (EQLDB-261). A later member that is not
        // gzip is an error from this, never a short success.
        let mut dec = flate2::read::MultiGzDecoder::new(src);
        let mut out = std::fs::File::create(out_path)?;
        let mut buf = vec![0u8; CHUNK];
        let mut written = 0u64;
        loop {
            let n = dec.read(&mut buf)?;
            if n == 0 {
                break;
            }
            written += n as u64;
            if written > ceiling {
                return Ok(None);
            }
            out.write_all(&buf[..n])?;
        }
        out.sync_all()?;
        Ok(Some(written))
    };

    match expand(&out_path) {
        Ok(Some(written)) => {
            std::fs::rename(&out_path, path)?;
            Ok(Expanded::Expanded(written))
        }
        Ok(None) => {
            std::fs::remove_file(&out_path).ok();
            Ok(Expanded::TooBig)
        }
        Err(e) => {
            std::fs::remove_file(&out_path).ok();
            Err(e)
        }
    }
}

#[cfg(test)]
mod expand_tests {
    use super::*;
    use std::io::Write;

    fn gz(body: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(body).unwrap();
        e.finish().unwrap()
    }
    fn tmp(name: &str, body: &[u8]) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("eqldb-expand-{name}-{}", std::process::id()));
        std::fs::write(&p, body).unwrap();
        p
    }

    /// A gzipped log becomes the log, so how it travelled stops mattering.
    ///
    /// This is what makes a compressed upload the *same* log as the raw one.
    /// Without it the identity comes from the compressed bytes: the same
    /// session sent both ways counted twice, and an append to a gzipped log
    /// read as a whole new log every time, because gzip output is not a
    /// prefix of the gzip of a longer input.
    #[test]
    fn a_gzipped_upload_becomes_what_it_contains() {
        let body = b"[Thu Aug 20 12:00:00 2026] You have slain a rat!\n".repeat(50);
        let p = tmp("ok", &gz(&body));
        match expand_in_place(&p, 1024 * 1024).unwrap() {
            Expanded::Expanded(n) => assert_eq!(n, body.len() as u64),
            other => panic!("{other:?}"),
        }
        assert_eq!(std::fs::read(&p).unwrap(), body, "the file is now the log");
        std::fs::remove_file(&p).ok();
    }

    /// A plain upload is left exactly alone.
    #[test]
    fn a_plain_upload_is_untouched() {
        let body = b"[Thu Aug 20 12:00:00 2026] plain\n".to_vec();
        let p = tmp("plain", &body);
        assert!(matches!(
            expand_in_place(&p, 1024 * 1024).unwrap(),
            Expanded::NotCompressed
        ));
        assert_eq!(std::fs::read(&p).unwrap(), body);
        std::fs::remove_file(&p).ok();
    }

    /// The ceiling holds, and nothing is left on disk.
    #[test]
    fn a_bomb_stops_at_the_ceiling_and_leaves_nothing() {
        let p = tmp("bomb", &gz(&vec![0u8; 4 * 1024 * 1024]));
        assert!(
            std::fs::metadata(&p).unwrap().len() < 64 * 1024,
            "small on the wire"
        );
        assert!(matches!(
            expand_in_place(&p, 64 * 1024).unwrap(),
            Expanded::TooBig
        ));
        assert!(
            !p.with_extension("expanding").exists(),
            "no half-written file"
        );
        std::fs::remove_file(&p).ok();
    }

    /// Every member of a gzip file is read, not only the first (EQLDB-261).
    ///
    /// `gzip a; gzip b; cat a.gz b.gz` is a valid gzip file whose contents are
    /// `a` then `b` -- it is how an appended archive comes out, and `zcat`
    /// reads all of it. A single-member decoder returned `a`, reported
    /// success, and the file was replaced with that: everything after the
    /// first member gone from what was kept.
    #[test]
    fn every_gzip_member_is_expanded() {
        let mut two = gz(b"first member\n");
        two.extend(gz(b"second member\n"));
        let p = tmp("members", &two);
        match expand_in_place(&p, 1024 * 1024).unwrap() {
            Expanded::Expanded(n) => assert_eq!(n, 27),
            other => panic!("{other:?}"),
        }
        assert_eq!(std::fs::read(&p).unwrap(), b"first member\nsecond member\n");
        std::fs::remove_file(&p).ok();
    }

    /// The ceiling is one budget across all the members, not one per member.
    #[test]
    fn the_ceiling_counts_every_member() {
        let mut two = gz(&vec![b'a'; 40 * 1024]);
        two.extend(gz(&vec![b'b'; 40 * 1024]));
        let p = tmp("members-big", &two);
        assert!(matches!(
            expand_in_place(&p, 64 * 1024).unwrap(),
            Expanded::TooBig
        ));
        assert!(!p.with_extension("expanding").exists());
        std::fs::remove_file(&p).ok();
    }

    /// A broken second member is an error, never a truncated success.
    #[test]
    fn a_corrupt_later_member_is_refused() {
        let mut two = gz(b"first member\n");
        two.extend(b"\x1f\x8b\x08\x00this is not a deflate stream");
        let p = tmp("members-bad", &two);
        assert!(expand_in_place(&p, 1024 * 1024).is_err());
        assert!(!p.with_extension("expanding").exists());
        assert_eq!(
            std::fs::read(&p).unwrap(),
            two,
            "the upload is left as it came"
        );
        std::fs::remove_file(&p).ok();
    }

    /// A body that claims gzip and is not leaves nothing behind either.
    ///
    /// It costs an attacker nothing to send and used to leave a file per
    /// attempt: small files, unbounded in number.
    #[test]
    fn a_lie_about_the_format_leaves_nothing_behind() {
        let p = tmp(
            "lying",
            b"\x1f\x8b\x08\x00this is not a deflate stream at all",
        );
        assert!(expand_in_place(&p, 1024 * 1024).is_err());
        assert!(!p.with_extension("expanding").exists());
        std::fs::remove_file(&p).ok();
    }

    /// A format there is no decoder for is accepted as it stands.
    #[test]
    fn another_container_is_left_as_it_came() {
        let p = tmp("zstd", b"\x28\xb5\x2f\xfd\x00\x00\x00\x00");
        assert!(matches!(
            expand_in_place(&p, 1024 * 1024).unwrap(),
            Expanded::UnknownFormat
        ));
        std::fs::remove_file(&p).ok();
    }
}

/// A picture format this recognises, and the extension it is stored under.
///
/// The client writes JPEG — a Legends screenshot arrives as `EQ000098.jpg` —
/// and that is what the readings on file cite as their evidence. The rest are
/// here because somebody will convert one before sending it and there is no
/// reason to refuse a PNG of the same window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picture {
    Jpeg,
    Png,
    Gif,
    Bmp,
    WebP,
}

impl Picture {
    /// What the stored file is called. The name the sender used is kept
    /// separately, as a label; this is derived from the bytes.
    pub fn extension(self) -> &'static str {
        match self {
            Picture::Jpeg => "jpg",
            Picture::Png => "png",
            Picture::Gif => "gif",
            Picture::Bmp => "bmp",
            Picture::WebP => "webp",
        }
    }
}

/// What a run of bytes says it is, by its own opening.
///
/// The extension a sender chose is not consulted anywhere: a file called
/// `.png` that opens with JPEG bytes is a JPEG, and is stored as one.
pub fn looks_like_a_picture(head: &[u8]) -> Option<Picture> {
    if head.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some(Picture::Jpeg);
    }
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(Picture::Png);
    }
    if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        return Some(Picture::Gif);
    }
    if head.starts_with(b"BM") {
        return Some(Picture::Bmp);
    }
    // RIFF....WEBP — the size sits between the two, so both ends are checked
    // and the four bytes carrying the length are not.
    if head.len() >= 12 && head.starts_with(b"RIFF") && &head[8..12] == b"WEBP" {
        return Some(Picture::WebP);
    }
    None
}

/// The smallest thing that could be a screenshot of a tooltip.
///
/// Not a security boundary and not an image validator. It is the difference
/// between a screenshot and a 40-byte file that begins with the right two
/// bytes — the ordinary mistake, which is somebody sending an icon, a
/// thumbnail, or a truncated transfer and nobody noticing until a
/// transcription pass turns up nothing readable.
const SMALLEST_PICTURE: u64 = 4 * 1024;

/// Why a file was not taken as a picture.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NotAPicture {
    /// It does not begin like any picture format this knows.
    UnknownFormat,
    /// It begins like one and is too small to be a screenshot of anything.
    TooSmall { bytes: u64 },
}

/// Read the front of a file and decide whether it is a picture.
///
/// Deliberately shallow: the format is taken from the opening bytes and the
/// size from the file, and nothing decodes the image. Decoding attacker-shaped
/// pixel data to decide whether to keep it would be a much larger attack
/// surface than the thing it is guarding, and this server's whole claim is
/// that it stores bytes and does not interpret them. What reads these pictures
/// is a person, on another machine.
pub fn sniff_picture(path: &std::path::Path) -> std::io::Result<Result<Picture, NotAPicture>> {
    use std::io::Read;
    let mut head = [0u8; 16];
    let mut f = std::fs::File::open(path)?;
    let mut n = 0;
    while n < head.len() {
        match f.read(&mut head[n..])? {
            0 => break,
            k => n += k,
        }
    }
    let Some(kind) = looks_like_a_picture(&head[..n]) else {
        return Ok(Err(NotAPicture::UnknownFormat));
    };
    let bytes = f.metadata()?.len();
    if bytes < SMALLEST_PICTURE {
        return Ok(Err(NotAPicture::TooSmall { bytes }));
    }
    Ok(Ok(kind))
}

#[cfg(test)]
mod picture_tests {
    use super::*;

    fn head(bytes: &[u8]) -> Option<Picture> {
        looks_like_a_picture(bytes)
    }

    #[test]
    fn each_format_is_known_by_its_opening() {
        assert_eq!(head(&[0xff, 0xd8, 0xff, 0xe0]), Some(Picture::Jpeg));
        assert_eq!(head(b"\x89PNG\r\n\x1a\n...."), Some(Picture::Png));
        assert_eq!(head(b"GIF89a..."), Some(Picture::Gif));
        assert_eq!(head(b"BM......"), Some(Picture::Bmp));
        assert_eq!(head(b"RIFF\0\0\0\0WEBPVP8 "), Some(Picture::WebP));
    }

    /// The things somebody actually sends by mistake.
    #[test]
    fn what_is_not_a_picture_is_refused() {
        for not in [
            &b"[Thu Aug 20 21:00:00 2026] You have slain a rockhopper!"[..],
            &b"\x1f\x8b\x08\x00"[..], // gzip
            &b"PK\x03\x04"[..],       // a zip of screenshots
            &b"%PDF-1.7"[..],         // a pdf
            &b"RIFF\0\0\0\0AVI "[..], // RIFF, but not WebP
            &b""[..],
            &b"BM"[..][..1], // one byte of a bitmap
        ] {
            assert_eq!(head(not), None, "took {not:?} for a picture");
        }
    }

    /// The extension comes from the bytes, never from the name.
    #[test]
    fn a_jpeg_called_png_is_stored_as_a_jpeg() {
        assert_eq!(head(&[0xff, 0xd8, 0xff]).unwrap().extension(), "jpg");
    }

    #[test]
    fn a_thing_that_opens_right_and_is_tiny_is_refused() {
        let dir = std::env::temp_dir().join(format!("eqldb-pic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("tiny.png");
        std::fs::write(&p, b"\x89PNG\r\n\x1a\nnot much here").unwrap();
        match sniff_picture(&p).unwrap() {
            Err(NotAPicture::TooSmall { bytes }) => assert!(bytes < SMALLEST_PICTURE),
            other => panic!("expected TooSmall, got {other:?}"),
        }

        // And the same opening with enough behind it is taken.
        let big = dir.join("real.png");
        let mut body = b"\x89PNG\r\n\x1a\n".to_vec();
        body.resize(SMALLEST_PICTURE as usize + 1, 0x5a);
        std::fs::write(&big, &body).unwrap();
        assert_eq!(sniff_picture(&big).unwrap().unwrap(), Picture::Png);
        std::fs::remove_dir_all(&dir).ok();
    }
}

/// One picture pulled out of an archive, written to its own file.
#[derive(Debug)]
pub struct Unpacked {
    /// The name the entry had inside the zip, with any directory stripped.
    ///
    /// It matters more than a name usually would: a transcribed reading
    /// cites its evidence by exactly this string, so `EQ000098.jpg` inside
    /// an archive has to reach the site as `EQ000098.jpg` and not as entry 7.
    pub name: String,
    pub path: std::path::PathBuf,
}

/// What an archive turned out to hold.
#[derive(Debug, Default)]
pub struct Unpacking {
    pub pictures: Vec<Unpacked>,
    /// Entries that were not pictures, by name. Directories and the junk
    /// every archiver adds -- `__MACOSX`, `Thumbs.db` -- are not counted as
    /// skipped, because nobody meant to send them.
    pub not_pictures: Vec<String>,
    /// Entries refused for being too big on their own.
    pub too_big: Vec<String>,
    /// True when the rest of the archive was not looked at: it held more
    /// entries than [`MOST_ENTRIES`], or decompressing it used up the whole
    /// `total` budget. Said out loud rather than silently truncated.
    pub truncated: bool,
}

/// How many entries an archive may hold before the rest are left unread.
///
/// A screenshot folder is hundreds of files, not tens of thousands. The cap
/// is a bound on work rather than a judgement about what is reasonable, and
/// hitting it is reported.
pub const MOST_ENTRIES: usize = 2_000;

/// The most central-directory bytes an archive may declare.
///
/// A directory record is 46 bytes plus a name; 2,000 screenshots named
/// `EverQuest_YYYY-MM-DD_HH-MM-SS.png` come to about 160 KB. Four megabytes is
/// room for long names and far short of what an index can be made to cost.
pub const MOST_DIRECTORY_BYTES: u64 = 4 << 20;

/// Refuse an archive whose directory is too big, before the zip reader
/// indexes it (EQLDB-327).
///
/// `ZipArchive::new` parses every central-directory record into memory in its
/// constructor, and `MOST_ENTRIES` was applied after, so an archive within
/// the wire-size cap could declare far more entries than are ever extracted
/// and cost their index anyway. This reads the end-of-central-directory
/// records itself -- every one in the tail, since the reader may try more than
/// one, and the zip64 record any of them points to -- and refuses a declared
/// count above `MOST_ENTRIES` or a directory above `MOST_DIRECTORY_BYTES`.
pub fn check_zip_directory<R: std::io::Read + std::io::Seek>(r: &mut R) -> std::io::Result<()> {
    use std::io::SeekFrom;
    let bad = |m: String| std::io::Error::new(std::io::ErrorKind::InvalidData, m);
    let le16 = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]) as u64;
    let le32 = |b: &[u8], i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as u64;
    let le64 = |b: &[u8], i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());

    let len = r.seek(SeekFrom::End(0))?;
    // The record is 22 bytes and its comment at most 65,535.
    let tail_len = len.min(22 + 65_535);
    r.seek(SeekFrom::Start(len - tail_len))?;
    let mut tail = vec![0u8; tail_len as usize];
    r.read_exact(&mut tail)?;

    let mut found = false;
    let check = |entries: u64, dir: u64| -> std::io::Result<()> {
        if entries > MOST_ENTRIES as u64 {
            return Err(bad(format!(
                "the archive declares {entries} entries; at most {MOST_ENTRIES} are read"
            )));
        }
        if dir > MOST_DIRECTORY_BYTES {
            return Err(bad(format!(
                "the archive's directory is {dir} bytes; at most {MOST_DIRECTORY_BYTES}"
            )));
        }
        Ok(())
    };
    for at in (0..tail.len().saturating_sub(21)).rev() {
        if tail[at..at + 4] != [0x50, 0x4b, 0x05, 0x06] {
            continue;
        }
        found = true;
        let eocd = &tail[at..];
        let (entries, dir) = (le16(eocd, 10), le32(eocd, 12));
        // A zip64 archive says 0xFFFF / 0xFFFFFFFF here and the real figures
        // in a record the locator just before this one points to. Without a
        // locator the placeholders are taken at their word, and refused.
        let deferred = (entries == 0xFFFF || dir == 0xFFFF_FFFF)
            && at >= 20
            && tail[at - 20..at - 16] == [0x50, 0x4b, 0x06, 0x07];
        if !deferred {
            check(entries, dir)?;
        } else {
            let loc = &tail[at - 20..at];
            {
                let off = le64(loc, 8);
                if off.checked_add(56).is_none_or(|end| end > len) {
                    return Err(bad("the zip64 record points past the archive".into()));
                }
                r.seek(SeekFrom::Start(off))?;
                let mut z = [0u8; 56];
                r.read_exact(&mut z)?;
                if z[..4] != [0x50, 0x4b, 0x06, 0x06] {
                    return Err(bad("the zip64 locator points at no zip64 record".into()));
                }
                check(le64(&z, 32), le64(&z, 40))?;
            }
        }
    }
    if !found {
        return Err(bad("no end-of-central-directory record; not a zip".into()));
    }
    r.seek(SeekFrom::Start(0))?;
    Ok(())
}

/// Pull the pictures out of a zip, one file each, bounded at every step.
///
/// # Why every entry is bounded and not just the archive
///
/// A zip states an uncompressed size per entry and a decompressor does not
/// have to believe it. So the ceiling is applied to the bytes actually
/// written, per entry, by a reader that stops: an archive of ten one-byte
/// entries that each claim to be a gigabyte is refused ten times and costs
/// ten bounded reads, and one that lies the other way is cut off at the
/// ceiling like any other.
///
/// `total` bounds the sum, so a thousand entries just under the per-entry
/// ceiling cannot add up to a disk full.
///
/// # What it does not do
///
/// It does not decode a picture, for the reason `api_upload_shot` gives: the
/// format is read from the opening bytes and nothing here parses pixel data.
/// It does not preserve directories -- an entry's path is reduced to its file
/// name, so an entry called `../../etc/passwd` becomes `passwd` and is then
/// refused for not being a picture anyway.
pub fn unpack_pictures(
    zip_path: &std::path::Path,
    into: &std::path::Path,
    per_entry: u64,
    total: u64,
) -> std::io::Result<Unpacking> {
    use std::io::{Read, Write};

    let mut file = std::fs::File::open(zip_path)?;
    check_zip_directory(&mut file)?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;

    let mut out = Unpacking::default();
    // Every byte decompressed, kept or not (EQLDB-277). An entry refused for
    // size was still inflated up to its ceiling and written to disk first,
    // and counting only what was kept let an archive of oversized entries
    // spend the per-entry ceiling two thousand times under a total meant to
    // bound the work. `total` bounds this, so it bounds the work.
    let mut worked: u64 = 0;
    let count = zip.len();
    if count > MOST_ENTRIES {
        out.truncated = true;
    }

    for i in 0..count.min(MOST_ENTRIES) {
        let mut entry = match zip.by_index(i) {
            Ok(e) => e,
            // One unreadable entry is not a broken archive. Named and
            // stepped over, so a single corrupt file cannot cost somebody
            // the other four hundred.
            Err(e) => {
                out.not_pictures.push(format!("entry {i}: {e}"));
                continue;
            }
        };
        if entry.is_dir() {
            continue;
        }
        // The file name only. `enclosed_name` already refuses a path that
        // escapes, and taking the last component means even a name it
        // allows cannot put a file anywhere but `into`.
        let name = entry
            .enclosed_name()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_default();
        if name.is_empty() || name.starts_with('.') || name.eq_ignore_ascii_case("Thumbs.db") {
            continue;
        }

        if worked >= total {
            out.truncated = true;
            break;
        }
        let dest = into.join(format!("entry-{i}"));
        let mut sink = std::fs::File::create(&dest)?;
        let mut left = per_entry.min(total - worked);
        let mut buf = vec![0u8; 64 * 1024];
        let mut wrote: u64 = 0;
        let mut overflowed = false;
        loop {
            if left == 0 {
                // Read one more byte to tell "exactly at the ceiling" from
                // "past it": a file that is precisely the limit is fine.
                let mut probe = [0u8; 1];
                if entry.read(&mut probe)? > 0 {
                    overflowed = true;
                    worked += 1;
                }
                break;
            }
            let want = buf.len().min(left as usize);
            let n = entry.read(&mut buf[..want])?;
            if n == 0 {
                break;
            }
            sink.write_all(&buf[..n])?;
            wrote += n as u64;
            worked += n as u64;
            left -= n as u64;
        }
        sink.flush()?;
        drop(sink);

        if overflowed {
            std::fs::remove_file(&dest).ok();
            out.too_big.push(name);
            continue;
        }
        if wrote == 0 {
            std::fs::remove_file(&dest).ok();
            continue;
        }
        match sniff_picture(&dest) {
            Ok(Ok(_)) => out.pictures.push(Unpacked { name, path: dest }),
            _ => {
                std::fs::remove_file(&dest).ok();
                out.not_pictures.push(name);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod zip_tests {
    use super::*;
    use std::io::Write;

    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("eqldb-zip-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A JPEG's opening bytes, padded past `SMALLEST_PICTURE`.
    ///
    /// 4 KB is the floor `sniff_picture` applies — a few dozen bytes with the
    /// right magic is not a screenshot — so a fixture under it is rejected
    /// for a reason that has nothing to do with what is being tested.
    fn jpeg(len: usize) -> Vec<u8> {
        let mut v = vec![0xFF, 0xD8, 0xFF, 0xE0];
        v.resize(len.max(8 * 1024), 0x41);
        v
    }

    fn build(dir: &std::path::Path, entries: &[(&str, Vec<u8>)]) -> std::path::PathBuf {
        let p = dir.join("in.zip");
        let f = std::fs::File::create(&p).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, body) in entries {
            w.start_file(*name, opts).unwrap();
            w.write_all(body).unwrap();
        }
        w.finish().unwrap();
        p
    }

    /// The pictures come out under the names they had inside.
    ///
    /// The name is the point: a transcribed reading cites its evidence by
    /// exactly that string, so an archive that renumbered its entries would
    /// break the link between a stat and the picture it was read off.
    #[test]
    fn pictures_come_out_under_their_own_names() {
        let d = scratch("names");
        let z = build(
            &d,
            &[
                ("EQ000098.jpg", jpeg(0)),
                ("shots/EQ000099.jpg", jpeg(0)),
                (
                    "notes.txt",
                    b"not a picture, and under the floor besides".to_vec(),
                ),
            ],
        );
        let out = unpack_pictures(&z, &d, 64 * 1024, 4 * 1024 * 1024).unwrap();
        let mut names: Vec<&str> = out.pictures.iter().map(|p| p.name.as_str()).collect();
        names.sort();
        assert_eq!(
            names,
            ["EQ000098.jpg", "EQ000099.jpg"],
            "directory stripped, names kept"
        );
        assert_eq!(out.not_pictures, ["notes.txt"]);
        assert!(out.pictures.iter().all(|p| p.path.exists()));
        std::fs::remove_dir_all(&d).ok();
    }

    /// An entry that expands past the ceiling is refused, not truncated.
    ///
    /// The bound is on bytes actually written rather than on the size the
    /// archive claims, because a zip states its own uncompressed size and a
    /// decompressor does not have to believe it.
    #[test]
    fn an_entry_that_expands_past_the_ceiling_is_refused() {
        let d = scratch("bomb");
        // Compresses to almost nothing and expands to 4 MB.
        let z = build(
            &d,
            &[("big.jpg", jpeg(4 * 1024 * 1024)), ("small.jpg", jpeg(0))],
        );
        let out = unpack_pictures(&z, &d, 64 * 1024, 8 * 1024 * 1024).unwrap();
        assert_eq!(out.too_big, ["big.jpg"], "the bomb is named");
        assert_eq!(
            out.pictures.len(),
            1,
            "and the honest file beside it still lands"
        );
        assert_eq!(out.pictures[0].name, "small.jpg");
        // Nothing of the refused entry is left behind.
        let kept = std::fs::read_dir(&d)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("entry-"))
            .count();
        assert_eq!(kept, 1, "the oversized entry's partial file is removed");
        std::fs::remove_dir_all(&d).ok();
    }

    /// A file exactly at the ceiling is not a bomb.
    #[test]
    fn a_file_exactly_at_the_ceiling_is_kept() {
        let d = scratch("exact");
        let z = build(&d, &[("exact.jpg", jpeg(8 * 1024))]);
        let out = unpack_pictures(&z, &d, 8 * 1024, 1024 * 1024).unwrap();
        assert_eq!(
            out.pictures.len(),
            1,
            "8192 bytes against an 8192 ceiling is fine"
        );
        assert!(out.too_big.is_empty());
        std::fs::remove_dir_all(&d).ok();
    }

    /// The sum is bounded too, so many honest entries cannot fill a disk.
    #[test]
    fn the_total_is_bounded_as_well_as_each_entry() {
        let d = scratch("total");
        let z = build(
            &d,
            &[("a.jpg", jpeg(0)), ("b.jpg", jpeg(0)), ("c.jpg", jpeg(0))],
        );
        // Room for two of the three 8 KB pictures.
        let out = unpack_pictures(&z, &d, 8 * 1024, 20 * 1024).unwrap();
        assert!(
            out.pictures.len() < 3,
            "the third does not fit under the total"
        );
        assert!(
            !out.pictures.is_empty(),
            "and the first ones still come out"
        );
        std::fs::remove_dir_all(&d).ok();
    }

    /// EQLDB-277: entries refused for size still cost what was inflated to
    /// find that out, so a run of them uses up the total and the archive
    /// stops -- where it used to cost nothing against the total, and a
    /// picture after any number of them was still taken.
    #[test]
    fn refused_entries_spend_the_total_too() {
        let d = scratch("refused-work");
        let over = jpeg(8 * 1024 + 1);
        let z = build(
            &d,
            &[
                ("a.jpg", over.clone()),
                ("b.jpg", over.clone()),
                ("c.jpg", over),
                ("late.jpg", jpeg(0)),
            ],
        );
        let out = unpack_pictures(&z, &d, 8 * 1024, 16 * 1024).unwrap();
        assert!(
            out.pictures.is_empty(),
            "a picture came out after the work budget was spent: {:?}",
            out.pictures.iter().map(|p| &p.name).collect::<Vec<_>>()
        );
        assert!(out.truncated, "and the stop is reported");
        assert_eq!(out.too_big, ["a.jpg", "b.jpg"]);
        let kept = std::fs::read_dir(&d)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("entry-"))
            .count();
        assert_eq!(kept, 0, "nothing refused is left on disk");
        std::fs::remove_dir_all(&d).ok();
    }

    /// EQLDB-327: an archive declaring more entries than are ever read, or
    /// a directory too big to index, is refused from its end record --
    /// before the zip reader builds the index -- and an ordinary archive is
    /// not.
    #[test]
    fn an_oversized_directory_is_refused_before_it_is_indexed() {
        let d = scratch("directory");
        let ok = build(&d, &[("a.jpg", jpeg(0))]);
        let mut f = std::fs::File::open(&ok).unwrap();
        check_zip_directory(&mut f).expect("an ordinary archive is refused");

        // A real archive with one entry more than is ever read.
        let names: Vec<String> = (0..=MOST_ENTRIES).map(|i| format!("{i}.jpg")).collect();
        let many: Vec<(&str, Vec<u8>)> = names.iter().map(|n| (n.as_str(), vec![0u8])).collect();
        let big = build(&d, &many);
        let e = unpack_pictures(&big, &d, 1 << 20, 1 << 30).unwrap_err();
        assert!(e.to_string().contains("declares 2001 entries"), "{e}");

        // A forged end record: 22 bytes claiming 65,534 entries, and one
        // claiming a directory of a gigabyte. Neither reaches the zip reader.
        let eocd = |entries: u16, dir: u32| {
            let mut v = vec![0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0];
            v.extend(entries.to_le_bytes());
            v.extend(entries.to_le_bytes());
            v.extend(dir.to_le_bytes());
            v.extend([0, 0, 0, 0, 0, 0]);
            v
        };
        for (bytes, why) in [
            (eocd(65_534, 46), "declares"),
            (eocd(1, 1 << 30), "directory is"),
        ] {
            let e = check_zip_directory(&mut std::io::Cursor::new(bytes)).unwrap_err();
            assert!(e.to_string().contains(why), "{e}");
        }

        // zip64: the end record defers to a zip64 record that claims a
        // million entries.
        let mut z64 = vec![0x50, 0x4b, 0x06, 0x06];
        z64.extend(44u64.to_le_bytes());
        z64.extend([0u8; 4 + 8]);
        z64.extend(1_000_000u64.to_le_bytes());
        z64.extend(1_000_000u64.to_le_bytes());
        z64.extend(46u64.to_le_bytes());
        z64.extend(0u64.to_le_bytes());
        let mut file = z64;
        file.extend([0x50, 0x4b, 0x06, 0x07, 0, 0, 0, 0]);
        file.extend(0u64.to_le_bytes());
        file.extend(1u32.to_le_bytes());
        file.extend(eocd(0xFFFF, 0xFFFF_FFFF));
        let e = check_zip_directory(&mut std::io::Cursor::new(file)).unwrap_err();
        assert!(e.to_string().contains("1000000 entries"), "{e}");
        std::fs::remove_dir_all(&d).ok();
    }

    /// A name that tries to escape cannot, and is not a picture anyway.
    #[test]
    fn an_entry_cannot_write_outside_the_directory() {
        let d = scratch("escape");
        let z = build(&d, &[("../../etc/passwd", b"root:x:0:0".to_vec())]);
        let out = unpack_pictures(&z, &d, 1024, 1024 * 1024).unwrap();
        assert!(out.pictures.is_empty());
        assert!(!std::path::Path::new("/tmp/etc/passwd").exists());
        std::fs::remove_dir_all(&d).ok();
    }
}
