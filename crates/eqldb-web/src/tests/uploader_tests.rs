use super::{listed, parse_uploaders};

/// Only a listed name sends. A near-miss of the name is somebody else.
#[test]
fn only_a_listed_contributor_may_upload() {
    let list = parse_uploaders(" hammackj , ,Rowan");
    assert_eq!(list, ["hammackj", "Rowan"]);
    assert!(listed(&list, "hammackj"));
    assert!(listed(&list, "Rowan"));
    for other in ["someone", "", "Hammackj", "hammackj ", "hammackj2", "rowan"] {
        assert!(!listed(&list, other), "{other:?}");
    }
}

/// Unset is closed, not open.
#[test]
fn no_list_admits_nobody() {
    let list = parse_uploaders("");
    assert!(list.is_empty());
    assert!(!listed(&list, "hammackj"));
    assert!(!listed(&list, ""));
}
