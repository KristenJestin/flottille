//! The end of a reply still arriving, read as what it is about to become (#529): a span or a
//! link not closed yet is closed, a marker that may still turn into either waits for the next
//! character, and a table's header waits for the line that makes it one. The approach of the Rune
//! UI framework (github.com/anomalyco/rune, MIT), written again here. A finished reply is parsed
//! as it is written.

use std::borrow::Cow;

/// The end of a link still arriving. Its address is not one to open
/// (`tunnels::open_markdown_link` says it is still written), whatever of the real one has come.
const COMING: &str = "](#)";

/// What is written between an opener and its closer: emphasis, strike or a link's text.
struct Open {
    /// `[` for a link.
    mark: &'static str,
    at: usize,
}

/// The Markdown to draw for `text`, the last piece of a reply still arriving.
pub fn arriving(text: &str) -> Cow<'_, str> {
    let last = text.split_inclusive('\n').next_back().unwrap_or_default();
    let start = match last_block(text) {
        Last::Prose(start) => start,
        // The marks of a fence being typed, to open a block of code or to close it.
        Last::Fenced(mark) => {
            let marks = unquoted(last);
            let typing =
                !last.ends_with('\n') && !marks.is_empty() && marks.chars().all(|c| c == mark);
            return match typing {
                true => text[..text.len() - last.len()].into(),
                false => text.into(),
            };
        }
        Last::Code => return text.into(),
    };
    if let Some(at) = unready_table(text) {
        return text[..at].into();
    }
    match closed(&text[start..]) {
        Some(tail) => format!("{}{tail}", &text[..start]).into(),
        None => text.into(),
    }
}

/// A line without its indent, its end and the marks of a quote.
fn unquoted(line: &str) -> &str {
    line.trim().trim_start_matches(['>', ' '])
}

/// What the text ends in.
enum Last {
    /// Where the last run of prose starts: nothing opened before it can still be closed.
    Prose(usize),
    /// A fenced block of code that is open, and the mark of its fence.
    Fenced(char),
    /// An indented block of code.
    Code,
}

fn last_block(text: &str) -> Last {
    let (mut at, mut start, mut code) = (0, 0, false);
    let mut fences = Fences::default();
    for line in text.split_inclusive('\n') {
        let next = at + line.len();
        let (fenced, list, blank) = (fences.open.is_some(), fences.list, !fences.text);
        match fences.read(line) {
            Read::Inside => {}
            Read::Closes => start = next,
            Read::Outside => {
                // Its quote or its item ended an open block: the code is not this prose.
                if fenced {
                    start = at;
                }
                let trimmed = unquoted(line);
                if trimmed.is_empty() {
                    start = next;
                } else {
                    let indented = line.starts_with("    ") || line.starts_with('\t');
                    let item = is_item(trimmed);
                    code = indented && !list && !item && (code || blank);
                    if item {
                        start = at;
                    }
                    // A heading and a table's row end with their line.
                    if trimmed.starts_with('#') || trimmed.starts_with('|') {
                        start = at;
                        if line.ends_with('\n') {
                            start = next;
                        } else if trimmed.starts_with('|') {
                            // Each cell is on its own.
                            start = at + cells_start(line);
                        }
                    }
                }
            }
        }
        at = next;
    }
    match fences.open {
        Some(fence) => Last::Fenced(fence.mark),
        None if code => Last::Code,
        None => Last::Prose(start),
    }
}

/// The fenced blocks of code of a text read line by line, by CommonMark's rules: one reading for
/// the end of a reply and for where a long one is cut.
#[derive(Default)]
pub struct Fences {
    open: Option<Fence>,
    /// The lines are those of a list, where a fence is indented with its item.
    list: bool,
    /// Where the text of that list's outermost item starts.
    margin: usize,
    /// The last line was one of text: no blank line and no block of code ended before this one.
    text: bool,
}

/// The fence of an open block.
#[derive(Clone, Copy)]
struct Fence {
    mark: char,
    length: usize,
    column: usize,
    quoted: bool,
    /// Where the text of the item it is in starts; 0 outside a list.
    item: usize,
}

/// What a line is to the fenced blocks.
pub enum Read {
    Outside,
    /// The fence that opens a block, or a line of the block.
    Inside,
    /// The fence that closes it.
    Closes,
}

impl Fences {
    /// Whether the lines read so far leave a block open.
    pub fn open(&self) -> bool {
        self.open.is_some()
    }

    pub fn read(&mut self, line: &str) -> Read {
        let run = |text: &str, mark: char| text.len() - text.trim_start_matches(mark).len();
        if let Some(fence) = self.open {
            // Inside a block that is not quoted, `>` is code.
            let (inner, quoted) = match fence.quoted {
                true => dequoted(line),
                false => (line, false),
            };
            let (column, trimmed) = indented(inner);
            // A block ends with the quote or the list item it is in.
            if (!fence.quoted || quoted) && (column >= fence.item || trimmed.is_empty()) {
                // Outside a list, a closing fence is indented three columns at most.
                let most = match fence.item {
                    0 => 3,
                    _ => fence.column + 3,
                };
                let closes = column <= most
                    && run(trimmed, fence.mark) >= fence.length
                    && run(trimmed, fence.mark) == trimmed.len();
                if !closes {
                    return Read::Inside;
                }
                (self.open, self.text) = (None, false);
                return Read::Closes;
            }
            (self.open, self.text) = (None, false);
        }
        let (inner, quoted) = dequoted(line);
        let (column, trimmed) = indented(inner);
        let item = is_item(trimmed);
        // A fence may open on the line of its item's marker.
        let after = match trimmed.split_once(' ') {
            Some((_, rest)) if item => rest.trim_ascii_start(),
            _ => trimmed,
        };
        // Where this line's own text starts, past its marker if it has one.
        let starts = column + trimmed.len() - after.len();
        if item && (!self.list || column < self.margin) {
            self.margin = starts;
        }
        let mark = ['`', '~'].into_iter().find(|&mark| {
            // Backticks followed by another on the line are a span of code.
            run(after, mark) >= 3 && (mark == '~' || !after[run(after, mark)..].contains('`'))
        });
        // Four columns in, outside a list, they are the text of an indented block of code.
        if let Some(mark) = mark.filter(|_| column < 4 || self.list) {
            self.list = item || (self.list && column >= self.margin);
            self.open = Some(Fence {
                mark,
                length: run(after, mark),
                column: starts,
                quoted,
                item: if self.list { self.margin } else { 0 },
            });
            return Read::Inside;
        }
        let text_before = std::mem::replace(&mut self.text, !trimmed.is_empty());
        if self.text {
            self.list = item || (self.list && (line.starts_with([' ', '\t']) || text_before));
        }
        Read::Outside
    }
}

/// How many columns a line is indented, and what it says: only spaces and tabs are blank.
fn indented(line: &str) -> (usize, &str) {
    let column = line
        .chars()
        .map_while(|c| match c {
            ' ' => Some(1),
            '\t' => Some(4),
            _ => None,
        })
        .sum();
    (column, line.trim_ascii())
}

/// A line without the marks of the quotes it is in, and whether it had any.
fn dequoted(line: &str) -> (&str, bool) {
    let mut rest = line;
    while let Some(after) = rest.trim_start_matches(' ').strip_prefix('>') {
        rest = after.strip_prefix(' ').unwrap_or(after);
    }
    (rest, rest.len() < line.len())
}

fn is_item(trimmed: &str) -> bool {
    let numbered = trimmed.trim_start_matches(|c: char| c.is_ascii_digit());
    ["- ", "* ", "+ "].iter().any(|m| trimmed.starts_with(m))
        || (numbered.len() < trimmed.len()
            && (numbered.starts_with(". ") || numbered.starts_with(") ")))
}

/// Where the last cell of a table's row starts.
fn cells_start(line: &str) -> usize {
    line.rmatch_indices('|')
        .find(|&(at, _)| !escaped(line, at))
        .map_or(0, |(at, _)| at + 1)
}

fn escaped(text: &str, at: usize) -> bool {
    (at - text[..at].trim_end_matches('\\').len()) % 2 == 1
}

/// The cells of a table's line.
fn cells(line: &str) -> Vec<&str> {
    let line = unquoted(line);
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = match line.ends_with('|') && !escaped(line, line.len() - 1) {
        true => &line[..line.len() - 1],
        false => line,
    };
    let (mut cells, mut start) = (Vec::new(), 0);
    for (at, _) in line.match_indices('|') {
        if !escaped(line, at) {
            cells.push(&line[start..at]);
            start = at + 1;
        }
    }
    cells.push(&line[start..]);
    cells
}

/// Whether a line is made of what the line under a table's header is made of.
fn rules(line: &str) -> bool {
    unquoted(line).chars().all(|c| "|-: ".contains(c))
}

/// Whether a line is the one under a table's header, whole.
fn delimits(line: &str) -> bool {
    rules(line)
        && cells(line).iter().all(|cell| {
            let cell = cell.trim();
            let cell = cell.strip_prefix(':').unwrap_or(cell);
            let cell = cell.strip_suffix(':').unwrap_or(cell);
            !cell.is_empty() && cell.chars().all(|c| c == '-')
        })
}

/// Where the lines of a table that is not one yet start, if the text ends with them: a `|` line
/// alone, or with the start of the line that would make it a header.
fn unready_table(text: &str) -> Option<usize> {
    let mut lines = text.split_inclusive('\n').rev();
    let (last, before, first) = (lines.next()?, lines.next(), lines.next());
    let row = |line: &str| unquoted(line).starts_with('|');
    if row(last) && !before.is_some_and(|line| row(line) || delimits(line)) {
        return Some(text.len() - last.len());
    }
    let header = before.filter(|line| row(line) && !delimits(line))?;
    let columns = cells(header).len();
    let coming = !first.is_some_and(row)
        && !last.ends_with('\n')
        && rules(last)
        && cells(last).len() <= columns
        && !(delimits(last) && cells(last).len() == columns);
    coming.then(|| text.len() - last.len() - header.len())
}

/// `prose` with what it opened and has not closed yet closed; `None` when it is drawn as written.
fn closed(prose: &str) -> Option<String> {
    let mut body = prose;
    // A run of markers at the very end may open a span or close one: the next character says.
    while let Some(last) = body.chars().next_back()
        && "*_~`[".contains(last)
        && !escaped(body, body.len() - 1)
    {
        body = &body[..body.len() - 1];
        if last == '[' {
            body = body.strip_suffix('!').unwrap_or(body);
        }
    }

    let mut open: Vec<Open> = Vec::new();
    // The backticks of a span of code left open.
    let mut code = 0;
    // Where what is drawn ends, before what a link has of its address.
    let mut end = body.len();
    let mut at = 0;
    while let Some(c) = body[at..].chars().next() {
        let previous = body[..at].chars().next_back();
        let word_starts = previous.is_none_or(|p| !p.is_alphanumeric());
        let run = body[at..].len() - body[at..].trim_start_matches(c).len();
        let next = body[at + run..].chars().next();
        let follows = next.is_some_and(|n| !n.is_whitespace());
        match c {
            '\\' => {
                at += 1 + body[at + 1..].chars().next().map_or(0, char::len_utf8);
            }
            '`' => match closing_backticks(&body[at + run..], run) {
                Some(after) => at += run + after,
                None if word_starts && follows => {
                    code = run;
                    break;
                }
                None => at += run,
            },
            '[' => {
                open.push(Open { mark: "[", at });
                at += 1;
            }
            ']' => {
                at += 1;
                let Some(link) = open.iter().rposition(|o| o.mark == "[") else {
                    continue;
                };
                match body[at..].chars().next() {
                    Some('(') => match closing_parenthesis(&body[at + 1..]) {
                        Some(after) => {
                            open.truncate(link);
                            at += 1 + after;
                        }
                        None => {
                            open.truncate(link + 1);
                            end = at - 1;
                            break;
                        }
                    },
                    // The next character will say whether it is a link.
                    None => {
                        open.truncate(link + 1);
                        end = at - 1;
                    }
                    // Not a link: shown as written.
                    Some(_) => {
                        open.remove(link);
                    }
                }
            }
            '*' | '_' | '~' => {
                // One `~` is how prose says "about": only two strike what follows.
                let mut left = if c == '~' && run != 2 { 0 } else { run };
                let closes = previous.is_some_and(|p| !p.is_whitespace())
                    && (c != '_' || !next.is_some_and(char::is_alphanumeric));
                while closes
                    && let Some(opened) = open
                        .iter()
                        .rposition(|o| o.mark.starts_with(c) && o.mark.len() <= left)
                {
                    left -= open[opened].mark.len();
                    open.truncate(opened);
                }
                if word_starts && follows {
                    let (double, single) = match c {
                        '*' => ("**", "*"),
                        '_' => ("__", "_"),
                        _ => ("~~", "~"),
                    };
                    let mut from = at + run - left;
                    if left >= 2 {
                        open.push(Open {
                            mark: double,
                            at: from,
                        });
                        (left, from) = (left - 2, from + 2);
                    }
                    if left == 1 {
                        open.push(Open {
                            mark: single,
                            at: from,
                        });
                    }
                }
                at += run;
            }
            // A bare address: what it holds opens nothing.
            'h' | 'w'
                if word_starts
                    && ["http://", "https://", "www."]
                        .iter()
                        .any(|scheme| body[at..].starts_with(scheme)) =>
            {
                let rest = &body[at..];
                let length = rest
                    .find(|c: char| c.is_whitespace() || "<]".contains(c))
                    .unwrap_or(rest.len());
                at += rest[..length]
                    .trim_end_matches(|c: char| "*_~.,;:!?)".contains(c))
                    .len();
            }
            c => at += c.len_utf8(),
        }
    }

    if open.is_empty() && code == 0 {
        return (body.len() < prose.len()).then(|| body.to_owned());
    }
    let mut drawn = body[..end].trim_end().to_owned();
    drawn.extend(std::iter::repeat_n('`', code));
    for Open { mark, at } in open.into_iter().rev() {
        drawn.truncate(drawn.trim_end().len());
        // Nothing written in it yet.
        if drawn.len() <= at + mark.len() {
            drawn.truncate(at);
        } else if mark == "[" {
            drawn.push_str(COMING);
            // A picture is never loaded: until it is whole, its words are a link's.
            if drawn[..at].ends_with('!') {
                drawn.remove(at - 1);
            }
        } else {
            drawn.push_str(mark);
        }
    }
    Some(drawn)
}

/// How far into `rest` the run of exactly `length` backticks that closes a span of code ends.
fn closing_backticks(rest: &str, length: usize) -> Option<usize> {
    let mut at = 0;
    while let Some(found) = rest[at..].find('`') {
        let start = at + found;
        let run = rest[start..].len() - rest[start..].trim_start_matches('`').len();
        at = start + run;
        if run == length {
            return Some(at);
        }
    }
    None
}

/// How far into `rest`, the address of a link, the parenthesis that closes it ends.
fn closing_parenthesis(rest: &str) -> Option<usize> {
    let mut depth = 0;
    for (at, c) in rest.char_indices() {
        match c {
            '(' if !escaped(rest, at) => depth += 1,
            ')' if !escaped(rest, at) && depth == 0 => return Some(at + 1),
            ')' if !escaped(rest, at) => depth -= 1,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::arriving;

    /// Each case: what has come, and what is drawn of it.
    fn drawn_as(cases: &[(&str, &str)]) {
        for (came, drawn) in cases {
            assert_eq!(arriving(came), *drawn, "{came:?}");
        }
    }

    #[test]
    fn an_unclosed_span_is_closed() {
        drawn_as(&[
            ("**bo", "**bo**"),
            ("*it", "*it*"),
            ("__bo", "__bo__"),
            ("_it", "_it_"),
            ("***both", "***both***"),
            ("~~gone", "~~gone~~"),
            ("`co", "`co`"),
            ("``a ` b", "``a ` b``"),
            ("`**not bold", "`**not bold`"),
            ("**bold and *it", "**bold and *it***"),
            ("**bold with `co", "**bold with `co`**"),
            ("**done** and **no", "**done** and **no**"),
            ("(**aside", "(**aside**"),
            ("**two ", "**two**"),
            ("*one\n", "*one*"),
            ("**bold*", "**bold**"),
            ("- **item", "- **item**"),
            ("# **Title", "# **Title**"),
            ("> **quoted", "> **quoted**"),
            ("**a**\n\nthen *b", "**a**\n\nthen *b*"),
        ]);
    }

    #[test]
    fn only_an_opener_at_a_word_s_start_counts() {
        for text in [
            "2 * 3",
            "snake_case",
            "a_b_c and d",
            "takes ~5 minutes",
            "a \\*star",
            "see https://example.com/_next/a",
            "```inline``` code",
            "- [ ] to do",
            "* item\n* other",
        ] {
            assert_eq!(arriving(text), text);
        }
    }

    #[test]
    fn what_is_closed_or_over_is_left_as_written() {
        for text in [
            "a **bold** word.",
            "`a` and [b](https://example.com/c_(d)) .",
            "**left open\n\nnext",
            "# a *title\n",
            "```\n**code\n",
            "```md\n[not a link",
            // Neither closes: four columns in from the margin, or more than spaces after it.
            "  ```\n    ```\n**code",
            "```\n```\u{a0}\n**code",
            "text\n\n    **indented code",
        ] {
            assert_eq!(arriving(text), text);
        }
    }

    #[test]
    fn a_quoted_block_is_read_as_one_outside_a_quote() {
        drawn_as(&[
            ("> a\n>\n> | x | y |", "> a\n>\n"),
            ("> ```\n> code\n> ``", "> ```\n> code\n"),
            // The block ends with its quote, closed or not.
            ("> ```\n> code\n\n**bo", "> ```\n> code\n\n**bo**"),
        ]);
        let code = "> ```\n> a **b";
        assert_eq!(arriving(code), code);
    }

    #[test]
    fn a_repl_prompt_inside_an_item_s_fence_stays_code() {
        let code = "1. Try:\n\n   ```py\n   >>> a **b";
        assert_eq!(arriving(code), code);
        drawn_as(&[(
            "- Try:\n\n  ```py\n  >>> a\n  ```\n\n**bo",
            "- Try:\n\n  ```py\n  >>> a\n  ```\n\n**bo**",
        )]);
    }

    /// Whatever has come is read: a panic here would take the window with it.
    #[test]
    fn every_start_of_a_reply_is_read() {
        let reply = "# é **à** _ü_ ~~ø~~ `ç` ``a`b`` [é](https://é.example/a_(b)) ![é](u)\n\n\
                     > - [x] \\* | é\n\n| é | b |\n|:--|--:|\n| \\| | **é |\n\n```é\né\n```\n    é";
        for (end, _) in reply.char_indices() {
            arriving(&reply[..end]);
        }
    }

    #[test]
    fn a_link_still_arriving_is_a_link_with_no_address_yet() {
        drawn_as(&[
            ("see [the do", "see [the do](#)"),
            ("see [docs]", "see [docs](#)"),
            ("see [docs](", "see [docs](#)"),
            ("see [docs](https://exa", "see [docs](#)"),
            ("**see [docs](https://exa", "**see [docs](#)**"),
            ("[**bo", "[**bo**](#)"),
            ("![a chart](https://exa", "[a chart](#)"),
            ("see [", "see "),
            ("see ![", "see "),
            ("- [ ", "- "),
        ]);
    }

    #[test]
    fn a_bracket_that_is_no_link_is_left_as_written() {
        for text in ["item [1] is", "item [1].", "[a]\n"] {
            assert_eq!(arriving(text), text);
        }
    }

    #[test]
    fn trailing_markers_are_left_out() {
        drawn_as(&[
            ("2 *", "2 "),
            ("then **", "then "),
            ("a `", "a "),
            ("a ~~", "a "),
            ("snake_", "snake"),
            ("**bold**", "**bold**"),
            ("`code`", "`code`"),
            ("a\n``", "a\n"),
            ("a\n\n```", "a\n\n"),
            ("```\ncode\n``", "```\ncode\n"),
            ("a \\*", "a \\*"),
            ("done!", "done!"),
        ]);
    }

    #[test]
    fn a_table_waits_for_the_line_that_makes_it_one() {
        drawn_as(&[
            ("a\n\n|", "a\n\n"),
            ("a\n\n| x | y |", "a\n\n"),
            ("a\n\n| x | y |\n", "a\n\n"),
            ("a\n\n| x | y |\n|", "a\n\n"),
            ("a\n\n| x | y |\n|--", "a\n\n"),
            ("a\n\n| x | y |\n|---|", "a\n\n"),
            ("a\n\n| x | y |\n|---|:", "a\n\n"),
        ]);
        for text in [
            "| x | y |\n|---|-",
            "| x | y |\n|---|---|\n",
            "| x | y |\n|---|---|\n| 1 |",
            "x | y\n--|--\n| 1 | 2 |",
            "| not a table\nbut prose",
            "| not a table\n\n",
        ] {
            assert_eq!(arriving(text), text);
        }
        assert_eq!(arriving("| x |\n|---|\n| **bo"), "| x |\n|---|\n| **bo**");
    }
}
