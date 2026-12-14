use super::last_sheet_in_run;

fn names(v: &[&str]) -> impl Iterator<Item = String> {
    v.iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>()
        .into_iter()
}

/// The production directory, which is what found this.
///
/// 50 sheets were installed, scattered up to `273.png`, because the deploy
/// sent only the ones some item already had an icon from. The count said
/// 50 and the grid drew `1..=50`: 22 of those tiles had no file behind
/// them, and `273.png` --- which is on the disk --- could not be reached.
#[test]
fn a_scattered_directory_offers_only_the_unbroken_run() {
    let mut v: Vec<String> = (1..=22).map(|n| format!("{n:03}.png")).collect();
    for n in [24, 27, 29, 30, 40, 41, 42, 43, 48, 87, 273] {
        v.push(format!("{n:03}.png"));
    }
    assert_eq!(v.len(), 33);
    assert_eq!(last_sheet_in_run(v.into_iter()), 22);
}

#[test]
fn a_full_directory_offers_every_sheet() {
    let v: Vec<String> = (1..=379).map(|n| format!("{n:03}.png")).collect();
    assert_eq!(last_sheet_in_run(v.into_iter()), 379);
}

/// `index.json` sits in the same directory, and a sheet that does not
/// start at one leaves nothing to offer.
#[test]
fn only_the_extractors_names_count() {
    assert_eq!(last_sheet_in_run(names(&["index.json", "readme.md"])), 0);
    assert_eq!(last_sheet_in_run(names(&["002.png", "003.png"])), 0);
    assert_eq!(
        last_sheet_in_run(names(&["1.png", "0001.png", "00a.png"])),
        0
    );
    assert_eq!(last_sheet_in_run(names(&["001.png", "index.json"])), 1);
}
