use super::{
    page_offset, ACHIEVEMENTS_PER_PAGE, ITEMS_PER_PAGE, MAX_PAGE, QUESTS_PER_PAGE, SPELLS_PER_PAGE,
};

/// Every page size on the site, so a new one cannot skip this file.
fn sizes() -> Vec<i64> {
    vec![
        ITEMS_PER_PAGE,
        SPELLS_PER_PAGE,
        ACHIEVEMENTS_PER_PAGE as i64,
        QUESTS_PER_PAGE as i64,
    ]
}

/// The value that answered 500 in production, and its neighbours.
///
/// `i64::MAX` is the obvious one and is not the only one: any page above
/// `i64::MAX / per` overflows, and for a page size of 100 that is a
/// seventeen-digit number somebody could plausibly reach by pasting.
/// So the boundary is computed per size rather than guessed.
#[test]
fn no_page_a_url_can_carry_overflows_its_offset() {
    for per in sizes() {
        let edge = i64::MAX / per;
        for page in [
            i64::MAX,
            i64::MAX - 1,
            i64::MIN,
            i64::MIN + 1,
            edge,
            edge + 1,
            edge - 1,
            MAX_PAGE,
            MAX_PAGE + 1,
            -1,
            0,
            1,
        ] {
            let (n, offset) = page_offset(page, per);
            assert!(
                n >= 0 && offset >= 0,
                "page={page} per={per} gave n={n} offset={offset}; a negative \
                     offset is what the database refused with a 500"
            );
            assert!(
                n <= MAX_PAGE && offset <= MAX_PAGE * per,
                "page={page} per={per} gave n={n} offset={offset}, past the cap"
            );
            // The arithmetic the handlers used to do, done here without
            // wrapping: whatever this says, `offset` must equal it or be
            // the cap. This is the assertion that fails if the clamp is
            // ever moved after the multiplication.
            let want = (page.max(0) as i128 * per as i128).min(MAX_PAGE as i128 * per as i128);
            assert_eq!(offset as i128, want, "page={page} per={per}");
        }
    }
}

/// Every page a reader can actually reach is unchanged.
///
/// The cap is only worth having if it is invisible. A fix that also
/// moved page 400 of the spell list would be a different bug.
#[test]
fn the_cap_is_past_the_end_of_every_list_this_site_has() {
    // The longest list is spells, about 40,000 rows.
    let longest_list = 40_000i64;
    for per in sizes() {
        let last_real_page = longest_list / per;
        assert!(
            last_real_page < MAX_PAGE,
            "a page size of {per} makes the last real page {last_real_page}, \
                 at or past the cap of {MAX_PAGE} -- readers would lose pages"
        );
        for page in [0, 1, 2, last_real_page, last_real_page + 1] {
            let (n, offset) = page_offset(page, per);
            assert_eq!(n, page, "page {page} was moved");
            assert_eq!(offset, page * per, "page {page} starts in the wrong place");
        }
    }
}

/// A page size of zero does not divide by zero or stall the list.
///
/// No handler passes one today. It is here because `per` is a parameter
/// and the failure would be a page that shows nothing, for ever, with no
/// error to find.
#[test]
fn a_page_size_of_zero_is_treated_as_one_rather_than_nothing() {
    let (n, offset) = page_offset(5, 0);
    assert_eq!((n, offset), (5, 5));
}
