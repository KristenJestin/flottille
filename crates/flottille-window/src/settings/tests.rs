//! The words of the settings.

use super::grouped;

#[test]
fn the_compaction_never_says_compactor() {
    let sentences = crate::sentences::english();
    let compaction = sentences
        .iter()
        .filter(|(key, _)| key.starts_with("settings.compaction."));
    assert!(compaction.clone().count() > 20);
    for (key, text) in compaction {
        assert!(!text.contains("compactor"), "{key}: {text}");
    }
}

#[test]
fn a_count_sets_its_thousands_apart() {
    assert_eq!(grouped(0), "0");
    assert_eq!(grouped(999), "999");
    assert_eq!(grouped(1_000), "1,000");
    assert_eq!(grouped(9_400), "9,400");
    assert_eq!(grouped(1_234_567), "1,234,567");
}
