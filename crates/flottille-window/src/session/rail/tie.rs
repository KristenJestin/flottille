//! The lines that tie each agent of the panel to the one that launched it.

use crate::design::line_of;
use std::collections::HashMap;

use gpui_design_system::TextStep;
use gpui_design_system::{Palette, Tie, TieAt, enter, space, tree_through, tree_tie_at};
use gpui_kit::{App, Div, ElementId, IntoElement, ParentElement, Pixels, Styled, div, px};

use super::{RAIL_ROW, RailAgent};

/// The side of a row's status icon, which sits first on the row's first line.
pub(super) const MARK: f32 = 16.;
/// The side of a machine's icon on the row of a launch on another machine.
pub(super) const REMOTE_MARK: f32 = 13.;
/// The height of a row's first line, which holds its icon.
pub(crate) const FIRST_LINE: f32 = line_of(TextStep::Interface);
/// The height of a row's second line, a small one.
const SECOND_LINE: f32 = line_of(TextStep::Small);

/// Where a row of the rail at `depth` puts its status icon, the one place the lines that tie the
/// rows read it from (#1641): the middle of the icon from the row's left, and from the row's top,
/// on its first line, the lines being centred in the row; `second` is how much of a second line
/// it shows (0 to 1, as one unfolds or folds away).
fn mark_at(depth: u64, second: f32) -> (f32, f32) {
    let x = f32::from(space::LG) * depth as f32 + f32::from(space::SM) + MARK / 2.;
    let y = (RAIL_ROW - FIRST_LINE - SECOND_LINE * second) / 2. + FIRST_LINE / 2.;
    (x, y)
}

/// The column of a row's context gauge, the same on every row so that the gauges line up.
pub(super) const GAUGE: Pixels = px(64.);

/// The lines the rail draws on a row to tie the children to their parent: a child turns right
/// into its row from the line that comes down from its parent, and that line goes on below the
/// turn while the parent has another child under this one, past every row between them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Lines {
    /// This row is its parent's first child listed: its line starts at the parent's row.
    pub(in crate::session) first: bool,
    /// This row is a child and its parent has another child below it: the line goes on.
    pub(in crate::session) below: bool,
    /// The levels (the depth of the children each ties) whose line goes on past this row.
    pub(in crate::session) through: Vec<u64>,
    /// How much of a second line its parent's row shows (0 to 1), which moves the parent's icon
    /// up with its first line (#1641).
    pub(super) parent_second_line: f32,
    /// The side of its parent's drawn icon, whose bottom its line leaves from.
    pub(super) parent_glyph: f32,
}

/// The lines of each row of the rail, in order: `rows` holds, for each row, the parent and the
/// depth of a child's row, `None` for any other row (a root, the folded "ended" row).
pub(in crate::session) fn rail_lines(rows: &[Option<(&str, u64)>]) -> Vec<Lines> {
    // Where the children of each parent start and stop, and their depth.
    let mut spans: HashMap<&str, (usize, usize, u64)> = HashMap::new();
    for (at, row) in rows.iter().enumerate() {
        if let Some((parent, level)) = row {
            spans
                .entry(parent)
                .and_modify(|span| span.1 = at)
                .or_insert((at, at, *level));
        }
    }
    rows.iter()
        .enumerate()
        .map(|(at, row)| {
            let mut lines = Lines::default();
            for (parent, &(first, last, level)) in &spans {
                match row {
                    Some((own, _)) if own == parent => {
                        lines.first |= at == first;
                        lines.below |= at < last;
                    }
                    _ if first < at && at < last => lines.through.push(level),
                    _ => {}
                }
            }
            lines.through.sort_unstable();
            lines
        })
        .collect()
}

/// How a child's row is tied to its parent: how much of a second line it shows (0 to 1, which
/// moves its icon up with its first line) and the side of its icon's drawn shape, which its turn
/// ends against.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Turn {
    pub second: f32,
    pub glyph: f32,
}

/// Where the kit's connector runs on the rail's rows (#1641): each level's line under the
/// middle of its parent's icon, the turn ending against the left side of the child's drawn icon
/// (`glyph` wide), and a first child's line leaving from under its parent's drawn icon a row up.
pub(super) fn tie_at(lines: &Lines, glyph: f32, p: Palette) -> TieAt {
    let (centre, _) = mark_at(0, 0.);
    let from = match lines.first {
        true => RAIL_ROW - mark_at(0, lines.parent_second_line).1 - lines.parent_glyph / 2.,
        false => 0.,
    };
    TieAt {
        indent: f32::from(space::LG),
        // A line of one pixel, centred on the icon.
        line: centre - 0.5,
        into: centre - glyph / 2.,
        from,
        ink: Some(p.line2),
    }
}

/// The levels whose line goes on past a row, as the kit's connector reads them: one entry for
/// each level from the first, up to `levels`.
pub(super) fn through_of(lines: &Lines, levels: u64) -> Vec<bool> {
    (1..=levels)
        .map(|level| lines.through.contains(&level))
        .collect()
}

/// A row of the rail at `depth`, indented and tied to its parent by the lines `tie` says, which
/// come in over the row's own entrance: the one place a child's branch is drawn, through the
/// kit's connector, whether the row is an agent of the tree, a session its pilot leads or its
/// launch on another machine. A row that is no child (`child` `None`) carries only the lines that
/// go on past it. The lines are drawn over the row, so that a chosen row's fill does not hide
/// the end of its turn.
pub(crate) fn tied(
    key: &str,
    depth: u64,
    child: Option<Turn>,
    tie: &Lines,
    p: Palette,
    row: impl IntoElement,
    cx: &App,
) -> Div {
    let id = ElementId::Name(key.to_owned().into());
    let lines = match child {
        Some(turn) => {
            let kit = Tie {
                through: through_of(tie, depth.saturating_sub(1)),
                last: !tie.below,
            };
            let at = tie_at(tie, turn.glyph, p);
            // The bottom of the turn is a line of one pixel, centred on the icon's middle.
            let first_line = mark_at(depth, turn.second).1 + 0.5;
            Some(tree_tie_at(id, &kit, first_line, 1., &at, cx).into_any_element())
        }
        None if !tie.through.is_empty() => {
            let levels = tie.through.iter().copied().max().unwrap_or_default();
            let at = tie_at(tie, MARK, p);
            Some(tree_through(id, &through_of(tie, levels), &at, cx).into_any_element())
        }
        None => None,
    };
    div()
        .relative()
        .flex()
        .items_center()
        .pl(space::LG * depth as f32)
        .child(row)
        .children(lines.map(|lines| {
            div().absolute().top_0().left_0().w_full().child(enter(
                ElementId::Name(format!("elbow-{key}").into()),
                0,
                div().relative().w_full().h(px(RAIL_ROW)).child(lines),
            ))
        }))
}

/// The column of a row's status icon, first on its first line, where [`mark_at`] says it is.
pub(crate) fn mark_column(mark: impl IntoElement) -> Div {
    div()
        .size(px(MARK))
        .mr(space::SM)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(mark)
}

/// A row's second line, under its name, past the icon's column.
pub(crate) fn second_line_column(line: impl IntoElement) -> Div {
    div()
        .pl(space::LG + space::SM)
        .overflow_hidden()
        .whitespace_nowrap()
        .child(line)
}

/// Whether a root's row says, on a second line, what it waits for between turns.
pub(super) fn says_what_it_waits_for(agent: &RailAgent) -> bool {
    agent.waits_on_subscription || agent.compacting || agent.out_of_quota.is_some()
}

/// Whether a review still runs, from its pilot's facts.
/// What an agent's row says under its name (#1537): the question it asks its launcher while it
/// waits on it; else, for a one-shot, its model and effort then what it does; for a lasting launch,
/// its place then what it does.
pub fn second_line(agent: &RailAgent) -> String {
    if let Some(asks) = &agent.asks {
        return format!("asks: {asks}");
    }
    let first = match agent.lasting {
        true => agent.place.clone().unwrap_or_else(|| "main".to_owned()),
        false => agent.model_effort.clone(),
    };
    match (first.as_str(), agent.doing.as_str()) {
        (first, "") => first.to_owned(),
        ("", doing) => doing.to_owned(),
        (first, doing) => format!("{first} · {doing}"),
    }
}
