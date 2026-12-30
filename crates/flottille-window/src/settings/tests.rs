//! The words of the settings.

use super::compaction::{COMPACTION_HINT, COMPACTION_LINE, COMPACTION_USAGE, COMPACTOR_COST};
use super::grouped;
use super::tool_results::{FILTERS_HINT, OUTLINE_HINT, TOOL_RESULTS_SENTENCE, UNCHANGED_HINT};

#[test]
fn the_sentence_of_the_tool_results_section_has_no_run_of_spaces() {
    assert!(!UNCHANGED_HINT.contains("  "), "{UNCHANGED_HINT}");
    assert!(!OUTLINE_HINT.contains("  "), "{OUTLINE_HINT}");
    assert!(!FILTERS_HINT.contains("  "), "{FILTERS_HINT}");
    assert!(
        !TOOL_RESULTS_SENTENCE.contains("  "),
        "{TOOL_RESULTS_SENTENCE}"
    );
}

#[test]
fn the_compaction_never_says_compactor() {
    for text in [
        COMPACTION_LINE,
        COMPACTION_USAGE,
        COMPACTION_HINT,
        COMPACTOR_COST,
    ] {
        assert!(!text.contains("compactor"), "{text}");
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
