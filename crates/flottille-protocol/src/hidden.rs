//! The characters that show nothing, or turn the text around them: what a name shown to a person
//! never holds.

/// Whether `c` hides or turns text a reader sees: a format character (`invisible`), a line or
/// paragraph separator (U+2028, U+2029), which no control check catches, or one of the characters
/// that are no format character yet show nothing: variation selectors, Hangul fillers, the
/// combining grapheme joiner and the blank braille pattern. The text and emoji presentation
/// selectors (U+FE0E, U+FE0F) are left out: they are part of the emoji people write (⚠️ ❤️).
pub fn hidden(c: char) -> bool {
    const BLANK: &[(u32, u32)] = &[
        (0x034F, 0x034F),
        (0x115F, 0x1160),
        (0x2028, 0x2029),
        (0x2800, 0x2800),
        (0x3164, 0x3164),
        (0xFE00, 0xFE0D),
        (0xFFA0, 0xFFA0),
        (0xE0100, 0xE01EF),
    ];
    let code = u32::from(c);
    invisible(c)
        || BLANK
            .iter()
            .any(|&(first, last)| (first..=last).contains(&code))
}

/// Whether `c` is a format character (Unicode's category `Cf`, as of Unicode 15.1): it shows
/// nothing, or turns the text around it (zero-width spaces and joiners, bidirectional overrides
/// and isolates, the byte order mark, tags), so that two texts that look the same are not.
pub fn invisible(c: char) -> bool {
    const FORMAT: &[(u32, u32)] = &[
        (0x00AD, 0x00AD),
        (0x0600, 0x0605),
        (0x061C, 0x061C),
        (0x06DD, 0x06DD),
        (0x070F, 0x070F),
        (0x0890, 0x0891),
        (0x08E2, 0x08E2),
        (0x180E, 0x180E),
        (0x200B, 0x200F),
        (0x202A, 0x202E),
        (0x2060, 0x2064),
        (0x2066, 0x206F),
        (0xFEFF, 0xFEFF),
        (0xFFF9, 0xFFFB),
        (0x110BD, 0x110BD),
        (0x110CD, 0x110CD),
        (0x13430, 0x1343F),
        (0x1BCA0, 0x1BCA3),
        (0x1D173, 0x1D17A),
        (0xE0001, 0xE0001),
        (0xE0020, 0xE007F),
    ];
    let c = u32::from(c);
    FORMAT
        .iter()
        .any(|&(first, last)| (first..=last).contains(&c))
}
