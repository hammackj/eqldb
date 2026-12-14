use super::{contributor_name, views};

#[test]
fn a_display_name_becomes_something_that_can_be_a_directory() {
    // Only a suggestion in a text box, but a suggestion that does not pass
    // the check it is a suggestion for is worse than an empty box.
    for name in [
        "Jacob Hammack",
        "O'Brien",
        "  spaced  out  ",
        "Corwin!!!",
        "ünïcode",
    ] {
        let got = contributor_name(name);
        assert!(
            eqldb_core::uploads::name_is_a_safe_directory(&got),
            "{name:?} suggested {got:?}, which `admitted` would refuse"
        );
    }
}

#[test]
fn the_suggestion_is_readable_rather_than_merely_legal() {
    assert_eq!(contributor_name("Jacob Hammack"), "jacob-hammack");
    assert_eq!(contributor_name("Corwin"), "corwin");
    // Runs of punctuation collapse, and no name ends on a separator.
    assert_eq!(contributor_name("a -- b"), "a-b");
    assert_eq!(contributor_name("trailing!!"), "trailing");
}

#[test]
fn a_name_that_folds_away_to_nothing_is_not_offered_as_one() {
    // The box is `required`, and an empty suggestion is an empty box.
    // What must not happen is a *plausible-looking* suggestion that the
    // safety check then refuses.
    let got = contributor_name("!!!");
    assert!(
        got.is_empty(),
        "{got:?} came out of a name with no letters in it"
    );
}

#[test]
fn the_suggestion_cannot_outgrow_the_column_it_has_to_fit() {
    let got = contributor_name(&"x ".repeat(200));
    assert!(got.len() <= 64, "{} characters", got.len());
    assert!(eqldb_core::uploads::name_is_a_safe_directory(&got));
}

/// Every span the page offers has to be one `span_seconds` accepts.
///
/// The select and the parser are in different crates, and a value that
/// does not parse would reach a person as a red error on a form whose
/// options they did not type.
#[test]
fn every_span_the_page_offers_is_one_the_parser_takes() {
    for (value, label) in views::SPANS {
        if value.is_empty() {
            assert_eq!(label, "never");
            continue;
        }
        let secs = eqldb_core::uploads::admin::span_seconds(value)
            .unwrap_or_else(|e| panic!("the page offers {label:?} as {value:?}: {e:#}"));
        assert!(secs > 0);
    }
}
