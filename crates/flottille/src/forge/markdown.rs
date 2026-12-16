//! The Markdown an agent writes, as the forge it is sent to renders it (#1908). An agent writes
//! GitHub's Markdown, where a list may follow a paragraph line; Bitbucket's (Cloud and Data
//! Center) glues such a list into the paragraph. Only what the dialect needs changes: a blank
//! line before a list or a fenced block that follows a paragraph line, never inside a fenced
//! block or an inline code span. A text normalized twice is unchanged.

/// The text Bitbucket is sent for `text`: a blank line inserted before each list item (`-`, `*`,
/// `+`, `1.`, `1)`) or opening fence that follows a paragraph line, nothing else changed.
pub(crate) fn for_bitbucket(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    // The fence a fenced block was opened with (its character and length), while inside one.
    let mut fence: Option<(char, usize)> = None;
    // The previous line was a paragraph's, outside a list.
    let mut paragraph = false;
    // A list item was seen since the last blank line: what follows it without a blank line is
    // the item's own (a lazy continuation), not a paragraph.
    let mut in_list = false;
    // The line ending of the previous line, which an inserted blank line copies.
    let mut ending = "\n";
    // The length of an inline code span's backticks opened on an earlier line of the paragraph
    // and not closed yet: a line starting inside it is code.
    let mut span: Option<usize> = None;
    for line in text.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        if let Some((mark, length)) = fence {
            if closes(content, mark, length) {
                fence = None;
            }
            out.push_str(line);
            continue;
        }
        if content.trim().is_empty() {
            (paragraph, in_list, span) = (false, false, None);
            out.push_str(line);
            continue;
        }
        let opened = opening(content).filter(|_| span.is_none());
        let item = item(content);
        // Only an item that may interrupt a paragraph starts a list after one; any other is the
        // paragraph's own text.
        let interrupts = span.is_none() && item == Some(true);
        if paragraph && (opened.is_some() || interrupts) {
            out.push_str(ending);
        }
        if let Some(opened) = opened {
            fence = Some(opened);
            // A fence indented under an item is the item's: the list goes on after it.
            in_list &= content.starts_with(' ');
            (paragraph, span) = (false, None);
        } else {
            in_list |= item.is_some() && (!paragraph || interrupts);
            paragraph = !in_list;
            span = spans(content, span);
        }
        if line.len() > content.len() {
            ending = &line[content.len()..];
        }
        out.push_str(line);
    }
    out
}

/// The indentation of `line` when it is at most three spaces (a block may start there), with
/// the rest of the line.
fn block_start(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches(' ');
    (line.len() - rest.len() <= 3 && !rest.starts_with('\t')).then_some(rest)
}

/// A list item's first line (`-`, `*` or `+`, or one to nine digits and `.` or `)`, then a space),
/// with whether it may interrupt a paragraph (CommonMark): an item with text, numbered `1` when
/// it is numbered. `Released in\n2024. Then` stays one paragraph, `Title\n- ` a heading.
fn item(line: &str) -> Option<bool> {
    let rest = block_start(line)?;
    let (after, first) = match rest.chars().next() {
        Some('-' | '*' | '+') => (&rest[1..], true),
        Some(c) if c.is_ascii_digit() => {
            let digits = rest.chars().take_while(char::is_ascii_digit).count();
            match rest[digits..].chars().next() {
                Some('.' | ')') if digits <= 9 => (&rest[digits + 1..], &rest[..digits] == "1"),
                _ => return None,
            }
        }
        _ => return None,
    };
    after
        .starts_with([' ', '\t'])
        .then(|| first && !after.trim().is_empty())
}

/// The fence a line opens a fenced block with: three or more backticks or tildes (backticks
/// with none in what follows them).
fn opening(line: &str) -> Option<(char, usize)> {
    let rest = block_start(line)?;
    let mark = rest.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let length = rest.chars().take_while(|c| *c == mark).count();
    let info = &rest[length..];
    (length >= 3 && !(mark == '`' && info.contains('`'))).then_some((mark, length))
}

/// Whether `line` closes a fenced block opened with `length` times `mark`.
fn closes(line: &str, mark: char, length: usize) -> bool {
    block_start(line).is_some_and(|rest| {
        let run = rest.chars().take_while(|c| *c == mark).count();
        run >= length && rest[run..].trim().is_empty()
    })
}

/// The inline code span still open at the end of `line`, given the one open at its start: a run
/// of backticks opens one, the next run of the same length closes it.
fn spans(line: &str, mut open: Option<usize>) -> Option<usize> {
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && open.is_none() {
            chars.next();
            continue;
        }
        if c != '`' {
            continue;
        }
        let mut run = 1;
        while chars.next_if_eq(&'`').is_some() {
            run += 1;
        }
        open = match open {
            None => Some(run),
            Some(length) if length == run => None,
            still => still,
        };
    }
    open
}

#[cfg(test)]
mod tests {
    use super::for_bitbucket;

    #[test]
    fn a_list_after_a_paragraph_line_gets_its_blank_line() {
        assert_eq!(for_bitbucket("Changes:\n- a\n- b"), "Changes:\n\n- a\n- b");
        assert_eq!(
            for_bitbucket("Changes:\n* a\n+ b\n"),
            "Changes:\n\n* a\n+ b\n"
        );
    }

    #[test]
    fn a_numbered_list_after_a_paragraph_gets_its_blank_line() {
        assert_eq!(
            for_bitbucket("Steps:\n1. build\n2. test"),
            "Steps:\n\n1. build\n2. test"
        );
        assert_eq!(for_bitbucket("Steps:\n1) build"), "Steps:\n\n1) build");
    }

    #[test]
    fn a_fenced_block_after_a_paragraph_gets_its_blank_line() {
        assert_eq!(
            for_bitbucket("Run:\n```sh\ncargo test\n```\n"),
            "Run:\n\n```sh\ncargo test\n```\n"
        );
    }

    #[test]
    fn a_list_inside_a_fenced_code_block_is_untouched() {
        for text in [
            "Before.\n\n```\nChanges:\n- a\n- b\n```\nAfter.",
            "~~~~\nText\n- a\n~~~\n- b\n~~~~\n",
        ] {
            assert_eq!(for_bitbucket(text), text);
        }
    }

    #[test]
    fn an_already_blank_separated_list_is_untouched() {
        let text = "Changes:\n\n- a\n- b\n\nSteps:\r\n\r\n1. one\r\n";
        assert_eq!(for_bitbucket(text), text);
    }

    #[test]
    fn a_list_inside_inline_code_is_untouched() {
        let text = "Run `cargo\n- test` first.";
        assert_eq!(for_bitbucket(text), text);
    }

    #[test]
    fn nested_items_and_continuations_of_a_list_are_untouched() {
        let text = "- a\n  - nested\n- b\ncontinued\n- c\n\n# Title\nNot -a list, **bold** \
                    nor 2024 nor ---\n***\n";
        assert_eq!(for_bitbucket(text), text);
    }

    #[test]
    fn a_number_other_than_one_does_not_interrupt_a_paragraph() {
        let text = "Released in\n2024. Then it broke";
        assert_eq!(for_bitbucket(text), text);
        assert_eq!(for_bitbucket("Steps:\n1. build"), "Steps:\n\n1. build");
    }

    #[test]
    fn an_empty_item_does_not_interrupt_a_paragraph() {
        for text in ["Title\n- ", "Title\n- \nMore"] {
            assert_eq!(for_bitbucket(text), text);
        }
    }

    #[test]
    fn a_fence_inside_a_list_item_keeps_the_list() {
        let text = "- Run:\n  ```\n  x\n  ```\n  then\n- Next";
        assert_eq!(for_bitbucket(text), text);
    }

    #[test]
    fn a_tilde_fence_after_a_paragraph_gets_its_blank_line() {
        assert_eq!(
            for_bitbucket("Run:\n~~~\nx\n~~~\n"),
            "Run:\n\n~~~\nx\n~~~\n"
        );
    }

    #[test]
    fn an_indented_fence_after_a_paragraph_gets_its_blank_line() {
        for indent in [" ", "  ", "   "] {
            let text = format!("Run:\n{indent}```\nx\n{indent}```\n");
            let blank = format!("Run:\n\n{indent}```\nx\n{indent}```\n");
            assert_eq!(for_bitbucket(&text), blank);
        }
    }

    #[test]
    fn a_text_normalized_twice_is_unchanged() {
        let once = for_bitbucket("Changes:\r\n- a\r\n\r\nSteps:\n1. one\n\nCode:\n```\nx\n```\n");
        assert_eq!(
            once,
            "Changes:\r\n\r\n- a\r\n\r\nSteps:\n\n1. one\n\nCode:\n\n```\nx\n```\n"
        );
        assert_eq!(for_bitbucket(&once), once);
    }
}
