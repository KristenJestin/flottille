//! What a session's page says, and how its lines are placed.

use crate::state::AgentState;
use std::collections::HashSet;

use gpui_design_system::Palette;
use gpui_kit::{ImageSource, SharedUri, Styled};

use super::about::same_ticket;
use super::conversation::group_line;
use super::markdown::{language, markdown_pieces, markdown_style, no_image};
use super::menu::{OLDER_TOOLS, older_tools};
use super::rail::agents::launch_ink;
use super::rail::tie::{Lines, rail_lines};
use super::rail::{Node, RailRow, fold_key, rail_rows, review_said};
use super::row::{ApprovalCard, as_typed, launched_counts, launched_title};
use super::waiting::RequestKey;
use super::words::{
    blocked_line, blocked_tip, end_sentence, name_of, said_at_offset, seconds, since_at_offset,
    state_of,
};
use crate::conversation::{Block, Call, CallState, Summary};
use crate::session_link::TreeAgent;

use gpui_kit::StyleRefinement;

pub(super) fn call_allowed_by(by: Option<&str>) -> Call {
    Call {
        id: "c".into(),
        name: "run".into(),
        args: String::new(),
        path: None,
        state: CallState::Done,
        since: 0,
        until: Some(1),
        allowed_by: by.map(str::to_owned),
        cut: None,
        pictures: Vec::new(),
        shows: false,
        asked: true,
        input_refused: false,
        unknown: false,
        retried: false,
        reason: None,
        memory: None,
        answer: None,
        told: false,
        made: None,
    }
}

#[test]
fn a_list_of_child_sessions_and_helpers_says_each_by_its_name() {
    assert_eq!(launched_counts(2, 1), "2 child sessions · 1 helper");
    assert_eq!(launched_counts(1, 0), "1 child session");
    assert_eq!(launched_counts(0, 3), "3 helpers");
    assert_eq!(launched_title(2, 1), "Child sessions and helpers");
    assert_eq!(launched_title(1, 0), "Child sessions");
    assert_eq!(launched_title(0, 1), "Helpers");
    // What ends with a session may be either.
    assert_eq!(
        end_sentence(3),
        "This ends 3 agents: the conversation and the 2 it launched. Workspaces stay."
    );
}

#[test]
fn the_words_of_a_launch_that_needs_the_user_take_the_ink_of_its_mark() {
    let p = Palette::base();
    // Held for the user there: nothing here names what it needs, its mark says it.
    assert_eq!(
        launch_ink(&p, None, AgentState::NeedsYou),
        AgentState::NeedsYou.colors(&p).0
    );
    // What it waits for takes the ink of its own mark.
    assert_eq!(
        launch_ink(&p, Some(AgentState::Blocked), AgentState::Blocked),
        AgentState::Blocked.colors(&p).0
    );
    // A launch that only runs keeps the muted ink.
    assert_eq!(launch_ink(&p, None, AgentState::Running), p.faint);
}

#[test]
fn the_folded_steps_say_who_allowed_them_the_judge_or_full_mode() {
    let line = |by: &[Option<&str>]| {
        let calls = by.iter().map(|by| call_allowed_by(*by)).collect();
        let summary = Summary::of(&[Block::Steps { calls }], &[0]);
        group_line(&summary, false)[1..].join(" · ")
    };
    assert_eq!(line(&[None, None]), "");
    assert_eq!(
        line(&[Some("the judge"), Some("the judge")]),
        "allowed by the judge"
    );
    assert_eq!(
        line(&[Some("Full mode"), Some("Full mode")]),
        "allowed by Full mode"
    );
    assert_eq!(
        line(&[
            Some("Full mode"),
            None,
            Some("the judge"),
            Some("Full mode")
        ]),
        "2 allowed by Full mode · 1 allowed by the judge"
    );
}

#[test]
fn the_line_over_the_steps_says_how_many_and_how_long_and_no_tool_s_name() {
    let calls = vec![call_allowed_by(None), call_allowed_by(None)];
    let line = |took: u64, failed: usize| {
        let mut summary = Summary::of(
            &[Block::Steps {
                calls: calls.clone(),
            }],
            &[0],
        );
        (summary.ms, summary.failed) = (Some(took), failed);
        group_line(&summary, false).join(" · ")
    };
    assert_eq!(line(190_000, 0), "2 steps, 3 min");
    assert_eq!(line(45_000, 1), "2 steps, 45s · 1 failed");
}

#[test]
fn a_block_of_code_keeps_room_for_its_language() {
    assert_eq!(language("no code"), 0);
    assert_eq!(language("```\nplain\n```"), 0);
    assert_eq!(
        language("a\n\n```ts\nx\n```\n\n  ```typescript title\ny\n```"),
        10
    );
}

#[test]
fn a_markdown_table_takes_its_surface_and_inks_from_the_palette() {
    let dark = Palette::base();
    let mut light = Palette::base();
    (light.bg, light.card, light.card2, light.text, light.mute) = (
        gpui_design_system::color::hex(0xfafafa),
        gpui_design_system::color::hex(0xf0f0f0),
        gpui_design_system::color::hex(0xe6e6e6),
        gpui_design_system::color::hex(0x1c1c1c),
        gpui_design_system::color::hex(0x555555),
    );
    for (p, muted) in [(dark, false), (dark, true), (light, false), (light, true)] {
        let style = markdown_style(&p, muted);
        let ink = if muted { p.mute } else { p.text };
        let reference = StyleRefinement::default();
        assert_eq!(
            style.table().background,
            reference.clone().bg(p.card).background,
            "the frame is the card colour"
        );
        assert_eq!(
            style.table_cell().text.color,
            reference.text_color(ink).text.color,
            "the cells' ink is the reply's"
        );
        assert_eq!(style.code_background(), p.card2, "the header row");
        assert_eq!(style.border(), p.line);
    }
}

#[test]
fn a_typed_url_is_drawn_as_typed_and_the_marks_around_it_are_escaped() {
    let url = "https://bitbucket.org/krinestt/flottille-sandbox/pull-requests/1";
    assert_eq!(
        as_typed(&format!("see {url} now")),
        format!("see {url} now")
    );
    assert_eq!(
        as_typed(&format!("*see* {url}.")),
        format!("\\*see\\* {url}\\."),
        "the full stop is the sentence's, not the address's"
    );
    assert_eq!(
        as_typed(&format!("(a-b: {url}) and {url}")),
        format!("\\(a\\-b: {url}\\) and {url}")
    );
    assert_eq!(
        as_typed("https://en.wikipedia.org/wiki/Foo_(bar) a_b www.example.com/a-b_c"),
        "https://en.wikipedia.org/wiki/Foo_(bar) a\\_b www.example.com/a-b_c"
    );
    assert_eq!(
        as_typed("xhttps://a.b-c"),
        "xhttps://a\\.b\\-c",
        "a word that ends in a scheme is no address"
    );
}

fn agent(parent: Option<&str>, state: &str) -> TreeAgent {
    TreeAgent {
        id: "a1".into(),
        parent: parent.map(str::to_owned),
        depth: u64::from(parent.is_some()),
        role: "lead".into(),
        title: Some("build the form".into()),
        state: state.into(),
        state_reason: None,
        provider: "claude".into(),
        account: None,
        model: None,
        effort: None,
        runs_on: String::new(),
        pending: crate::session_link::Pending::default(),
        doing: String::new(),
        waiting_on: None,
        needs_user: false,
        questions: Vec::new(),
        resumable: false,
        stopping: false,
        images: None,
        gate_mode: Some("auto".into()),
        pinned: false,
        context: None,
        context_tokens: None,
        queued: Vec::new(),
        tools_outdated: false,
        tools_reload: false,
        extensions: serde_json::Value::Null,
        compacting: false,
        tidying: None,
        quota: None,
        places: Vec::new(),
        limit_near: None,
        led_by: None,
        lasting: false,
        asks: None,
        launcher_questions: Vec::new(),
        answering: Vec::new(),
        attention: None,
        workspace: None,
        project: String::new(),
    }
}

#[test]
fn the_older_list_of_tools_is_said_only_of_a_root_that_runs() {
    let mut root = agent(None, "idle");
    assert_eq!(older_tools(Some(&root)), None);
    root.tools_outdated = true;
    assert_eq!(older_tools(Some(&root)), Some(OLDER_TOOLS));
    for ended in ["ended", "failed"] {
        root.state = ended.into();
        assert_eq!(older_tools(Some(&root)), None, "{ended}");
    }
    assert_eq!(older_tools(None), None);
}

#[test]
fn a_ticket_is_the_same_whatever_its_spelling() {
    assert!(same_ticket("#5", "#5"));
    assert!(same_ticket("#5", "5"));
    assert!(same_ticket(" 5 ", "#5"));
    assert!(same_ticket("abc-1", "ABC-1"));
    assert!(same_ticket("#ABC-1", "abc-1"));
    assert!(!same_ticket("#5", "#6"));
    assert!(!same_ticket("ABC-1", "ABC-11"));
    assert!(!same_ticket("#5", "ABC-5"));
}

#[test]
fn a_wait_says_who_since_when_and_that_it_comes_back_by_itself() {
    let blocked = |by: &[&str]| crate::model::Blocked {
        by: by.iter().map(|name| name.to_string()).collect(),
        why: "ticket ATL-48".into(),
        on: None,
        since: 0,
    };
    let line = blocked_line(&blocked(&["Maya"]), false);
    assert!(line.starts_with("Waits for Maya · since "), "{line}");
    // Away from the line of what it waits on, it says what for.
    let line = blocked_line(&blocked(&["Maya"]), true);
    assert!(
        line.starts_with("Waits for Maya: ticket ATL-48 · since "),
        "{line}"
    );
    assert_eq!(
        blocked_tip(&blocked(&["Maya"])),
        "It comes back by itself when Maya answers."
    );
    assert_eq!(
        blocked_tip(&blocked(&["Maya", "Noor"])),
        "It comes back by itself when they answer."
    );
}

#[test]
fn only_a_root_needs_the_user_and_a_child_waiting_on_its_parent_waits() {
    let mut root = agent(None, "working");
    root.needs_user = true;
    assert_eq!(state_of(&root), AgentState::NeedsYou);
    let mut child = agent(Some("r"), "working");
    child.needs_user = true;
    child.waiting_on = Some("parent".into());
    assert_eq!(state_of(&child), AgentState::Waiting);
    child.waiting_on = None;
    assert_eq!(state_of(&child), AgentState::Running);
}

#[test]
fn a_lasting_launch_needs_the_user_and_waits_on_its_launcher() {
    // A session an agent leads is its launcher's child in the tree, and a root of its own.
    let mut led = agent(Some("r"), "idle");
    led.lasting = true;
    led.needs_user = true;
    led.waiting_on = Some("user".into());
    assert_eq!(state_of(&led), AgentState::NeedsYou);
    led.needs_user = false;
    led.waiting_on = Some("pilot".into());
    assert_eq!(state_of(&led), AgentState::Waiting);
}

#[test]
fn an_ended_child_that_reported_is_completed_else_stopped() {
    let mut child = agent(Some("r"), "ended");
    assert_eq!(state_of(&child), AgentState::Stopped);
    child.state_reason = Some("it reported".into());
    assert_eq!(state_of(&child), AgentState::Completed);
    assert_eq!(state_of(&agent(Some("r"), "failed")), AgentState::Failed);
    assert_eq!(state_of(&agent(None, "idle")), AgentState::Idle);
}

#[test]
fn a_root_is_named_by_its_role_and_a_child_by_its_task() {
    assert_eq!(name_of(&agent(None, "idle")), "lead");
    assert_eq!(name_of(&agent(Some("r"), "idle")), "build the form");
}

fn node<'a>(id: &'a str, parent: Option<&'a str>, ended: bool) -> Node<'a> {
    Node {
        id,
        parent,
        ended,
        pilot: false,
    }
}

#[test]
fn a_review_is_one_row_with_its_checks_behind_it_ended_or_not() {
    let nodes = [
        node("lead", None, false),
        Node {
            pilot: true,
            ..node("pilot", Some("lead"), false)
        },
        node("bugs", Some("pilot"), true),
        node("standards", Some("pilot"), false),
        node("helper", Some("lead"), false),
    ];
    assert_eq!(
        rail_rows(&nodes, &HashSet::new()),
        [
            agent_row("lead"),
            RailRow::Fold {
                holder: "pilot".into(),
                count: 2,
                open: false
            },
            agent_row("helper"),
        ]
    );
    let open: HashSet<String> = [fold_key("pilot")].into();
    assert_eq!(
        rail_rows(&nodes, &open)[1..4],
        [
            RailRow::Fold {
                holder: "pilot".into(),
                count: 2,
                open: true
            },
            agent_row("bugs"),
            agent_row("standards"),
        ]
    );
}

#[test]
fn a_review_s_row_says_its_checks_and_its_findings() {
    let running = serde_json::json!({"review": {"state": "running",
        "passes": {"done": 1, "total": 2}, "findings": 0, "changed": null}});
    assert_eq!(review_said(&running), "1/2 checks");
    let done = serde_json::json!({"review": {"state": "done",
        "passes": {"done": 3, "total": 4}, "findings": 2, "changed": null}});
    assert_eq!(review_said(&done), "3/4 checks · 2 findings");
}

#[test]
fn the_rail_s_line_goes_on_past_a_child_s_own_children_for_its_later_sibling() {
    // lead, a (child), a1 (a's child), a2 (a's child), b (child), an "ended" row of the lead.
    let rows = [
        None,
        Some(("lead", 1)),
        Some(("a", 2)),
        Some(("a", 2)),
        Some(("lead", 1)),
        None,
    ];
    let lines = rail_lines(&rows);
    // The lead's line starts at the first child and goes on under each child but the last.
    assert_eq!(
        (lines[1].first, lines[1].below),
        (true, true),
        "a: the line goes on below its turn"
    );
    assert_eq!(
        (lines[4].first, lines[4].below),
        (false, false),
        "b: the last"
    );
    // It runs past a's children, whose own line starts under a and stops at the last one.
    assert_eq!(lines[2].through, [1]);
    assert_eq!(lines[3].through, [1]);
    assert!(lines[2].below && !lines[3].below);
    assert!(lines[2].first && !lines[3].first);
    // Nothing runs past the last child, nor beside the lead.
    assert_eq!(lines[0], Lines::default());
    assert_eq!(lines[5], Lines::default());
    assert!(lines[4].through.is_empty());
}

#[test]
fn the_rail_s_line_runs_through_a_folded_row_between_two_children() {
    // The "ended" row of a sits between a's last child and b, and the line goes through it.
    let rows = [
        None,
        Some(("lead", 1)),
        Some(("a", 2)),
        None,
        Some(("lead", 1)),
    ];
    let lines = rail_lines(&rows);
    assert_eq!(lines[3].through, [1]);
    assert!(lines[4].through.is_empty() && !lines[4].below);
}

fn agent_row(id: &str) -> RailRow {
    RailRow::Agent(id.to_owned())
}

fn fold_row(holder: &str, count: usize, open: bool) -> RailRow {
    RailRow::Fold {
        holder: holder.to_owned(),
        count,
        open,
    }
}

#[test]
fn an_agent_that_ended_leaves_the_panel() {
    let nodes = [
        node("lead", None, false),
        node("live", Some("lead"), false),
        node("old", Some("lead"), true),
        node("older", Some("old"), true),
    ];
    assert_eq!(
        rail_rows(&nodes, &HashSet::new()),
        [agent_row("lead"), agent_row("live")],
        "no row of the ended, and no `N ended`"
    );
}

#[test]
fn a_launch_s_own_launches_fold_under_it_folded_by_default() {
    // lead launched mid (a lasting launch), which launched a and b; a launched deep.
    let nodes = [
        node("lead", None, false),
        node("mid", Some("lead"), false),
        node("a", Some("mid"), false),
        node("deep", Some("a"), false),
        node("b", Some("mid"), true),
        node("other", Some("lead"), false),
    ];
    assert_eq!(
        rail_rows(&nodes, &HashSet::new()),
        [
            agent_row("lead"),
            fold_row("mid", 1, false),
            agent_row("other")
        ]
    );
    let open: HashSet<String> = [fold_key("mid"), fold_key("a")].into();
    assert_eq!(
        rail_rows(&nodes, &open),
        [
            agent_row("lead"),
            fold_row("mid", 2, true),
            fold_row("a", 1, true),
            agent_row("deep"),
            agent_row("other")
        ]
    );
}

#[test]
fn an_ended_child_with_a_child_still_running_keeps_its_place() {
    let nodes = [
        node("lead", None, false),
        node("gone", Some("lead"), true),
        node("deep", Some("gone"), false),
        node("old", Some("lead"), true),
        node("older", Some("old"), true),
    ];
    let open: HashSet<String> = [fold_key("gone")].into();
    assert_eq!(
        rail_rows(&nodes, &open),
        [
            agent_row("lead"),
            fold_row("gone", 1, true),
            agent_row("deep")
        ]
    );
}

#[test]
fn an_ended_root_and_a_child_that_did_not_end_keep_their_place() {
    let nodes = [node("lead", None, true), node("c", Some("lead"), false)];
    assert_eq!(
        rail_rows(&nodes, &HashSet::new()),
        [agent_row("lead"), agent_row("c")]
    );
}

#[test]
fn a_decided_card_folds_into_one_line() {
    let card = ApprovalCard {
        key: RequestKey::page(4),
        number: 4,
        tool: "fs_read".into(),
        base: false,
        judgement: None,
        kind: "call".into(),
        says: Vec::new(),
        asked: Some("Read .env".into()),
        stated: None,
        at: 0,
        who: None,
        said: None,
        call: None,
        why: None,
        source: None,
        asker: Some("lead".into()),
        routine: None,
        needs: None,
        shares_about: None,
        missing: None,
        cut: false,
        words: None,
        shared: None,
        decision: Some("once".into()),
    };
    assert_eq!(card.record().as_deref(), Some("Allowed · Read .env · lead"));
    let pending = ApprovalCard {
        decision: None,
        ..card
    };
    assert_eq!(pending.record(), None);
    let shared = ApprovalCard {
        asked: Some("Start a child session of pc".into()),
        shared: Some(2),
        ..pending
    };
    let allowed = ApprovalCard {
        decision: Some("once".into()),
        ..shared
    };
    assert_eq!(
        allowed.record().as_deref(),
        Some("Allowed · 2 files shared · Start a child session of pc · lead")
    );
}

#[test]
fn a_message_s_time_is_its_date_and_its_time_in_the_local_zone() {
    assert_eq!(said_at_offset(1_793_455_500_000, 0), "31 Oct 2026, 14:05");
    assert_eq!(
        said_at_offset(1_793_455_500_000, 3600),
        "31 Oct 2026, 15:05"
    );
    assert_eq!(said_at_offset(1_709_251_140_000, 0), "29 Feb 2024, 23:59");
    assert_eq!(said_at_offset(1_709_251_140_000, 60), "1 Mar 2024, 00:00");
    assert_eq!(said_at_offset(0, -60), "31 Dec 1969, 23:59");
}

#[test]
fn a_banner_s_since_says_the_day_when_it_is_not_today() {
    let at = 1_793_455_500_000;
    // The same day: its time alone.
    assert_eq!(since_at_offset(at, at + 3_600_000, 0), "14:05");
    // Three days later: its day too.
    assert_eq!(
        since_at_offset(at, at + 3 * 86_400_000, 0),
        "31 Oct 2026, 14:05"
    );
    // Past midnight in the local zone, though not in UTC.
    assert_eq!(
        since_at_offset(at, at + 9 * 3_600_000, 3600),
        "31 Oct 2026, 15:05"
    );
}

#[test]
fn durations_are_said_short() {
    assert_eq!(seconds(2_000), "2.0s");
    assert_eq!(seconds(38_400), "38s");
    assert_eq!(seconds(240_000), "4m");
}

#[test]
fn a_long_reply_is_cut_where_a_block_starts_and_its_pieces_make_it_whole() {
    let paragraph = "word ".repeat(200) + "\n\n";
    let fence = format!("```\n{}\n\nnot a cut\n```\n\n", "code ".repeat(1000));
    let items: String = (0..400).map(|n| format!("- item {n}\n")).collect();
    let text = format!(
        "{}{fence}{}{items}  indented\n",
        paragraph.repeat(5),
        paragraph.repeat(5)
    );

    let pieces = markdown_pieces(&text);

    assert_eq!(pieces.concat(), text);
    assert!(pieces.len() > 2, "{}", pieces.len());
    for piece in &pieces[1..] {
        assert!(
            piece.starts_with("word") || piece.starts_with("```") || piece.starts_with("- item"),
            "{:?}",
            &piece[..20]
        );
    }
    // Inside a code block, after a blank line, nothing is cut.
    assert!(pieces.iter().all(|p| !p.starts_with("not a cut")));
    assert!(pieces.iter().any(|p| p.contains("\n\nnot a cut\n```")));
}

#[test]
fn a_short_reply_is_one_piece() {
    assert_eq!(
        markdown_pieces("**a**\n\n- b\n- c\n"),
        ["**a**\n\n- b\n- c\n"]
    );
    assert_eq!(markdown_pieces(""), [""]);
}

/// A reply with `before`, then a block of code too long for one piece, holding `inside`:
/// the block comes whole in one piece, and what follows it is still cut.
fn keeps_the_block_whole(before: &str, inside: &str) {
    let block = format!(
        "```sh\n{inside}{}```\n",
        "make all\n\necho done\n\n".repeat(300)
    );
    let after = format!("{}\n\n", "word ".repeat(200)).repeat(10);
    let text = format!("{before}{block}\n{after}");

    let pieces = markdown_pieces(&text);

    assert_eq!(pieces.concat(), text);
    assert!(
        pieces.iter().any(|piece| piece.contains(&block)),
        "cut inside the block, after {before:?} with {inside:?} in it"
    );
    assert!(
        pieces.last().is_some_and(|last| last.len() < after.len()),
        "nothing cut after the block, after {before:?} with {inside:?} in it"
    );
}

#[test]
fn a_line_starting_with_an_inline_code_span_opens_no_fence() {
    keeps_the_block_whole("```make``` is the command.\n\n", "");
}

#[test]
fn a_shorter_fence_inside_a_longer_one_closes_nothing() {
    let code = "make all\n\necho done\n\n".repeat(300);
    let block = format!("````md\n```sh\n{code}```\n{code}````\n");
    let text = format!("{block}\nAfter.\n");

    let pieces = markdown_pieces(&text);

    assert_eq!(pieces, [format!("{block}\n"), "After.\n".to_owned()]);
}

#[test]
fn a_fence_less_indented_than_its_item_s_text_is_not_the_item_s() {
    // The text of a `1. ` item starts three columns in.
    let code = "def f():\n    x\n\nmore_code()\n\n".repeat(300);
    let block = format!("  ```py\n{code}  ```\n");
    let text = format!("1. Step\n\n{block}\nAfter.\n");

    let pieces = markdown_pieces(&text);

    assert_eq!(
        pieces,
        [format!("1. Step\n\n{block}\n"), "After.\n".to_owned()]
    );
    // The outer item's text, not that of one nested in it, is what a fence is held to.
    keeps_the_block_whole("1. Step\n   - then\n\n   ```\n   never closed\n\n", "");
}

#[test]
fn a_long_reply_is_never_cut_inside_a_code_block() {
    for before in [
        "~~~\n```\n~~~\n\n",
        "- ```sh\n  make\n  ```\n\n",
        "1. Run:\n\n    ```sh\n    make\n    ```\n\n",
        "Open a block with:\n\n    ```sh\n\n",
        "> ```\n> quoted, never closed\n\n",
        "- ```\n  in an item, never closed\n\n",
    ] {
        keeps_the_block_whole(before, "");
    }
    for inside in [
        "    ```\n\n",
        "> ```\n\n",
        "- ```\n\n",
        "``` not a close\n\n",
    ] {
        keeps_the_block_whole("", inside);
    }
}

#[test]
fn an_image_in_a_reply_is_never_fetched() {
    let source = no_image(&SharedUri::from("https://example.com/x.png"));
    assert!(matches!(source, ImageSource::Custom(_)));
}
