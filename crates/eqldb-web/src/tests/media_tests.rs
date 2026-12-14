use super::{media_kind, media_name};

/// Both halves of a patch-media path are joined onto the assets
/// directory, so anything that could leave it must fail here.
#[test]
fn media_names_cannot_leave_the_directory() {
    for ok in [
        "2026-10-22-post-patch",
        "nektropos",
        "it30925",
        "robe11-hum",
    ] {
        assert!(media_name(ok), "{ok}");
    }
    for bad in [
        "",
        "..",
        "../etc",
        "a/b",
        "a\\b",
        "Nektropos",
        "x.png",
        "a b",
        "%2e%2e",
        &"a".repeat(65),
    ] {
        assert!(!media_name(bad), "{bad}");
    }
    assert_eq!(media_kind("it30929-anim.gif"), Some("image/gif"));
    assert_eq!(media_kind("nektropos.png"), Some("image/png"));
    for bad in ["a.jpg", "../a.png", ".png", "a.gif.txt", "A.gif"] {
        assert_eq!(media_kind(bad), None, "{bad}");
    }
}
