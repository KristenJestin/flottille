//! The rules of the window (`docs/reference/gpui.md`, "Rules of the window") that a scan of the
//! window's sources can hold: a confirmation is a dialog, never buttons that turn into others in
//! place; an action's result is seen on the page or said in a toast, never a line under a form; a dialog offers no segmented
//! control; a gap or a padding is a step of the spacing scale. Each scan is shown a sample of the
//! wrong code first.

use std::fs;
use std::path::{Path, PathBuf};

fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

/// The window's own components, which were parts of `flottille-ui` and keep the exact sizes of
/// the design as the kit's do: only the spacing scan leaves them out, every other scan reads them.
const COMPONENTS: [&str; 2] = ["state.rs", "steps.rs"];

/// A source with the sentence of each `say!` and `say_count!` in place of its key, so that a scan
/// reads the words the screen says as if they were written there.
fn with_its_sentences(source: &str) -> String {
    let sentences = flottille_window::sentences::english();
    let mut text = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(at) = [("say!(", ""), ("say_count!(", ".other")]
        .into_iter()
        .filter_map(|(call, form)| rest.find(call).map(|at| (at + call.len(), form)))
        .min()
    {
        let (call, after) = rest.split_at(at.0);
        text.push_str(call);
        rest = after;
        // The key, on the call's line or the next.
        let key = after.trim_start();
        let Some((key, _)) = key.strip_prefix('"').and_then(|key| key.split_once('"')) else {
            continue;
        };
        if let Some(sentence) = sentences.get(&format!("{key}{}", at.1)) {
            let start = after.find(key).unwrap();
            text.push_str(&after[..start]);
            text.push_str(&sentence.replace('"', "\\\""));
            rest = &after[start + key.len()..];
        }
    }
    text.push_str(rest);
    text
}

#[test]
fn a_scan_reads_the_sentence_of_a_key() {
    let read = with_its_sentences(
        "Button::new(\"x\", say!(\"common.save\"))\n    say_count!(\n        \"settings.sessions.days\", n)",
    );
    assert_eq!(
        read,
        "Button::new(\"x\", say!(\"Save\"))\n    say_count!(\n        \"%{count} days\", n)"
    );
}

/// Every source of the window, with its text and its sentences.
fn window() -> Vec<(PathBuf, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    sources(&root.join("src"), &mut files);
    assert!(files.len() > 20, "the sources were found: {}", files.len());
    files
        .into_iter()
        .map(|file| {
            let text = with_its_sentences(&fs::read_to_string(&file).unwrap());
            (file, text)
        })
        .collect()
}

/// A line without what says who sees the item it opens: `pub`, `pub(crate)`, `pub(super)`,
/// `pub(in …)`. The scans that name a function find it in a module of a page as in one file.
fn without_visibility(line: &str) -> &str {
    match line.strip_prefix("pub(") {
        Some(rest) => rest.split_once(") ").map_or(line, |(_, item)| item),
        None => line.strip_prefix("pub ").unwrap_or(line),
    }
}

/// The lines of code, numbered from 1, comments left out.
fn code(source: &str) -> impl Iterator<Item = (usize, &str)> {
    source
        .lines()
        .enumerate()
        .map(|(at, line)| (at + 1, line.trim()))
        .filter(|(_, line)| !line.starts_with("//"))
}

fn offenders(find: impl Fn(&str) -> Vec<(usize, String)>) -> Vec<String> {
    offenders_in(window(), find)
}

fn offenders_in(
    files: Vec<(PathBuf, String)>,
    find: impl Fn(&str) -> Vec<(usize, String)>,
) -> Vec<String> {
    files
        .into_iter()
        .flat_map(|(file, text)| {
            find(&text).into_iter().map(move |(at, line)| {
                // The rules name their files with `/`, whatever the system writes.
                let file = file.display().to_string().replace('\\', "/");
                format!("{file}:{at}: {line}")
            })
        })
        .collect()
}

#[test]
fn the_scans_read_the_components_the_spacing_scan_leaves_out() {
    let files = window();
    for own in COMPONENTS {
        assert!(
            files.iter().any(|(file, _)| file.ends_with(own)),
            "{own} is read by the scans"
        );
    }
}

// ── 2. One confirmation: a modal dialog ────────────────────────────────────────────────────────

/// The element ids of a row's button that turned into Cancel and a second button in place.
fn inline_confirmations(source: &str) -> Vec<(usize, String)> {
    code(source)
        .filter(|(_, line)| {
            [
                "\"confirm-remove",
                "\"cancel-remove",
                "\"confirm-end",
                "\"cancel-end",
            ]
            .iter()
            .any(|id| line.contains(id))
        })
        .map(|(at, line)| (at, line.to_owned()))
        .collect()
}

#[test]
fn a_button_that_turns_into_others_in_place_is_found() {
    let sample = "Button::quiet(id(\"cancel-remove-task\"), \"Cancel\")\n\
                  Button::secondary(id(\"confirm-remove-task\"), \"Remove\")";
    assert_eq!(inline_confirmations(sample).len(), 2);
    assert!(inline_confirmations("Confirm::new(\"remove-task\", question)").is_empty());
}

#[test]
fn every_confirmation_of_the_window_is_a_dialog() {
    let found = offenders(inline_confirmations);
    assert!(
        found.is_empty(),
        "a confirmation is a `Confirm` dialog, never buttons that turn into others in place:\n{}",
        found.join("\n")
    );
}

// ── 3. An action's result is seen on the page, or said in a toast ─────────────────────────────

/// The words that say an action's result, written as a line of a page instead of a toast.
fn results_under_a_form(source: &str) -> Vec<(usize, String)> {
    code(source)
        .filter(|(_, line)| {
            (line.contains("\"Saved") || line.contains("\"Added:") || line.contains("\"Removed:"))
                && !line.contains("Toast::")
        })
        .map(|(at, line)| (at, line.to_owned()))
        .collect()
}

#[test]
fn a_result_written_under_a_form_is_found() {
    let sample = "Said::Fine(\n\"Saved: Flottille reads these forges from now on.\".into())";
    assert_eq!(results_under_a_form(sample).len(), 1);
    assert!(results_under_a_form("toast(Toast::success(\"Saved\"), cx)").is_empty());
    assert!(results_under_a_form("toast(Toast::success(\"Forges saved\"), cx)").is_empty());
}

#[test]
fn no_result_of_an_action_is_a_line_under_a_form() {
    let found = offenders(results_under_a_form);
    assert!(
        found.is_empty(),
        "an action's result is seen on the page, or said in a toast (`gpui_design_system::toast`), \
         never a line under a form:\n{}",
        found.join("\n")
    );
}

/// What a success or a notice says that the page does not show, by file, with how many each says. A
/// success one already sees is said by no toast: one more is a reason more here.
const SAID: &[(&str, usize, &str)] = &[
    ("about.rs", 1, "the other machines have it later"),
    ("all_settings.rs", 1, "the other machines have it later"),
    ("ask_dock.rs", 1, "a machine is back, and who still waits"),
    (
        "attachments.rs",
        2,
        "what was pasted became a file, and how to have it as text",
    ),
    (
        "bots/look.rs",
        3,
        "a machine of an older version left something out",
    ),
    ("browsers.rs", 1, "copied"),
    ("claude.rs", 1, "what was left out, or nothing to import"),
    ("done.rs", 1, "copied"),
    ("drawn_blocks.rs", 2, "copied"),
    (
        "extensions/connection_request.rs",
        2,
        "written in the settings, asked from a session",
    ),
    (
        "extensions/connections.rs",
        8,
        "given to agents, waits for a review, signed in elsewhere",
    ),
    (
        "extensions/mod.rs",
        2,
        "given to agents by the switch of another line",
    ),
    (
        "extensions/review.rs",
        2,
        "it goes on for minutes, and what it finds comes back",
    ),
    ("machine_update.rs", 1, "a new version runs there"),
    ("machines_page.rs", 1, "a device joined, from elsewhere"),
    ("memory/tab.rs", 2, "it is now in another place"),
    ("programs.rs", 1, "copied"),
    (
        "project_removal.rs",
        1,
        "what was stopped, and what was kept",
    ),
    ("run_block.rs", 1, "copied"),
    ("runs.rs", 1, "copied"),
    ("services.rs", 2, "nothing was started"),
    ("services/said.rs", 1, "copied"),
    ("session/markdown.rs", 1, "copied"),
    (
        "session/menu.rs",
        3,
        "it comes later, or at the next message",
    ),
    ("session/removal.rs", 1, "its files stay"),
    ("session/row.rs", 1, "copied"),
    ("session/row/parts.rs", 1, "copied"),
    (
        "session/runs.rs",
        2,
        "it ended out of sight, or changed hands",
    ),
    ("settings/developer.rs", 2, "copied, or written in a file"),
    ("shell/answers.rs", 6, "undone, kept in the vault, or later"),
    (
        "shell/bell.rs",
        2,
        "a notification, or a machine that is off",
    ),
    ("shell/groups.rs", 1, "undone"),
    (
        "shell/pieces.rs",
        1,
        "a ticket is handed to a bot in its talk, on another page",
    ),
    (
        "shell/snapshot.rs",
        4,
        "an agent of another session shares it",
    ),
    ("sign_in.rs", 1, "it ended in the browser"),
    (
        "tasks.rs",
        3,
        "in another project, on another page, or changed hands",
    ),
    ("vault.rs", 2, "on another machine, or moved by an update"),
    ("version.rs", 1, "a new version runs"),
];

#[test]
fn a_success_the_page_shows_is_said_by_no_toast() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let said: Vec<(String, usize)> = window()
        .into_iter()
        .map(|(file, text)| {
            let file = file.strip_prefix(&root).unwrap().display().to_string();
            let count = code(&text)
                .map(|(_, line)| {
                    line.matches("Toast::success(").count() + line.matches("Toast::notice(").count()
                })
                .sum();
            (file.replace('\\', "/"), count)
        })
        .filter(|(_, count)| *count > 0)
        .collect();
    let mut wrong: Vec<String> = said
        .iter()
        .filter(|(file, count)| {
            !SAID
                .iter()
                .any(|(known, kept, _)| known == file && kept == count)
        })
        .map(|(file, count)| format!("{file} says {count}"))
        .collect();
    let gone = SAID
        .iter()
        .filter(|(known, ..)| !said.iter().any(|(file, _)| file == known));
    wrong.extend(gone.map(|(known, ..)| format!("{known} says none any more")));
    assert!(
        wrong.is_empty(),
        "a toast says what the page does not show (`docs/reference/gpui.md`, rule 3), and `SAID` \
         why:\n{}",
        wrong.join("\n")
    );
}

/// The files that offer to undo what a confirmation asked about before.
fn asked_and_undone(source: &str) -> Vec<(usize, String)> {
    let asks = code(source).any(|(_, line)| line.contains("dialogs::confirm("));
    code(source)
        .filter(|(_, line)| asks && line.contains(".undo("))
        .map(|(at, line)| (at, line.to_owned()))
        .collect()
}

#[test]
fn a_removal_is_asked_before_or_undone_after_never_both() {
    let both = "crate::dialogs::confirm(\"x\", said, open, cx)\ntoast(Toast::success(said).undo(undo, run), cx)";
    assert_eq!(asked_and_undone(both).len(), 1);
    assert!(asked_and_undone("toast(Toast::success(said).undo(undo, run), cx)").is_empty());
    let found = offenders(asked_and_undone);
    assert!(
        found.is_empty(),
        "a confirmation before or an undo after, never both:\n{}",
        found.join("\n")
    );
}

// ── 4. Every control has a visible label: no segmented control in a dialog's form ──────────────

/// The segmented controls that choose between the ways of one dialog, two to four short words at
/// its top or under the name of what it makes, what is under them being the way's: each named here
/// on purpose.
const WAYS: [&str; 2] = ["\"add-project-way\"", "\"connection-reach\""];

/// The functions that build a dialog and put a segmented control in it.
fn segmented_in_a_dialog(source: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    let mut function: Option<(usize, String)> = None;
    let (mut dialog, mut segmented) = (false, None);
    let mut close = |function: &Option<(usize, String)>, dialog: bool, segmented: Option<usize>| {
        if let (Some((_, name)), true, Some(at)) = (function, dialog, segmented) {
            found.push((at, name.clone()));
        }
    };
    for (at, line) in code(source) {
        if line.starts_with("fn ") || line.contains(" fn ") {
            close(&function, dialog, segmented);
            function = Some((at, line.to_owned()));
            (dialog, segmented) = (false, None);
        }
        if [
            "Modal::new",
            "Confirm::new",
            "dialogs::modal(",
            "dialogs::confirm(",
        ]
        .iter()
        .any(|made| line.contains(made))
        {
            dialog = true;
        }
        if line.contains("Segmented::new") && !WAYS.iter().any(|way| line.contains(way)) {
            segmented.get_or_insert(at);
        }
    }
    close(&function, dialog, segmented);
    found
}

#[test]
fn a_segmented_control_in_a_dialog_is_found() {
    let sample = "fn modal(&self) -> Modal {\n    Modal::new(\"skill-modal\", title)\n\
                  .child(Segmented::new(\"skill-kind\", \"Kind\", [], 0))\n}\n\
                  fn bar(&self) {\n    Segmented::new(\"mode\", \"Mode\", [], 0)\n}";
    assert_eq!(segmented_in_a_dialog(sample).len(), 1);
    let ways = "fn modal(&self) -> Modal {\n    Modal::new(\"add-project-modal\", title)\n\
                .child(Segmented::new(\"add-project-way\", \"From\", [], 0))\n}";
    assert!(segmented_in_a_dialog(ways).is_empty());
}

#[test]
fn no_dialog_of_the_window_offers_a_segmented_control() {
    let found = offenders(segmented_in_a_dialog);
    assert!(
        found.is_empty(),
        "a form's choice of a kind is `RadioChoices` or a `Select`, never `Segmented`, which only \
         chooses between the ways of one dialog (`WAYS`):\n{}",
        found.join("\n")
    );
}

// ── A dialog open holds the update back (#1572) ───────────────────────────────────────────────

/// The Settings modals of `page.rs`: they hold no input of their own (every edit in them is a
/// dialog, which holds), so that Settings left open does not hold the update back for ever.
const SETTINGS_MODALS: [&str; 2] = ["\"settings-dialog\"", "\"project-settings-dialog\""];

/// What's new (`whats_new.rs`, its `DIALOG`): it holds no input, and it is opened from the
/// update's own button; left open, it would hold back the install it describes.
const WHATS_NEW: &str = "Modal::new(DIALOG";

/// A dialog made with the kit's own `Modal::new` or `Confirm::new`, not through `dialogs`, which
/// says it is open: the window would let its machine's update restart under it.
fn dialogs_not_said(source: &str) -> Vec<(usize, String)> {
    let lines: Vec<(usize, &str)> = code(source).collect();
    lines
        .iter()
        .enumerate()
        .filter(|(_, (_, line))| line.contains("Modal::new(") || line.contains("Confirm::new("))
        .filter(|(at, (_, line))| {
            // Its id is on its line, or on the next one when the call is broken after `new(`.
            let broken = line.ends_with("::new(");
            let next = lines
                .get(at + 1)
                .filter(|_| broken)
                .map_or("", |(_, next)| next);
            let id = format!("{line} {next}");
            !SETTINGS_MODALS.iter().any(|settings| id.contains(settings)) && !id.contains(WHATS_NEW)
        })
        .map(|(_, (at, line))| (*at, (*line).to_owned()))
        .collect()
}

/// The sources that make a dialog through `dialogs.rs`: every one but it.
fn dialog_makers() -> Vec<(PathBuf, String)> {
    window()
        .into_iter()
        .filter(|(file, _)| !file.ends_with("dialogs.rs"))
        .collect()
}

#[test]
fn a_dialog_made_without_dialogs_is_found() {
    let sample = "let modal = Modal::new(\"task-modal\", title)\n\
                  Confirm::new(\"remove-task\", question)\n\
                  Modal::new(\"settings-dialog\", \"Settings\")\n\
                  crate::dialogs::modal(\"task-modal\", title, open, cx)";
    assert_eq!(dialogs_not_said(sample).len(), 2);
}

#[test]
fn every_dialog_of_the_window_says_it_is_open() {
    let found = offenders_in(dialog_makers(), dialogs_not_said);
    assert!(
        found.is_empty(),
        "a dialog is made with `crate::dialogs::modal` or `crate::dialogs::confirm`, which hold \
         the update back while it is open:\n{}",
        found.join("\n")
    );
}

/// What the shell draws itself: the top bar, the sidebar (and its drawer), the page, the host of
/// the dialogs and the toasts.
const SHELL_DRAWS: [&str; 6] = ["top", "sidebar", "main", "left", "modals", "toasts"];

/// The views the shell draws that are none of [`SHELL_DRAWS`]: a dialog beside the host.
fn drawn_beside_the_host(source: &str) -> Vec<(usize, String)> {
    code(source)
        .skip_while(|(_, line)| *line != "impl Render for Shell {")
        .skip(1)
        .take_while(|(_, line)| !line.starts_with("impl "))
        .filter(|(_, line)| {
            line.split(".child(self.").skip(1).any(|child| {
                let (view, rest) = child.split_once('.').unwrap_or((child, ""));
                rest.starts_with("clone()") && !SHELL_DRAWS.contains(&view)
            })
        })
        .map(|(at, line)| (at, line.to_owned()))
        .collect()
}

#[test]
fn a_dialog_drawn_outside_the_host_is_found() {
    let sample = "impl Render for Shell {\n    .child(self.top.clone())\n    \
                  .child(self.bot_settings.clone())\n    .child(self.notice_card(true, cx))\n    \
                  .child(self.modals.clone())\n}\nimpl Render for TopBar {\n    \
                  .child(self.update.clone())\n}";
    assert_eq!(
        drawn_beside_the_host(sample),
        vec![(3, ".child(self.bot_settings.clone())".to_owned())]
    );
    // A page's own dialog the host is not told of.
    let page = "fn end(&self) -> Modal {\n    Modal::new(\"session-end-modal\", question)\n}";
    assert_eq!(dialogs_not_said(page).len(), 1);
}

#[test]
fn no_dialog_is_drawn_outside_the_host() {
    let shell: Vec<_> = window()
        .into_iter()
        .filter(|(file, _)| file.ends_with("src/shell.rs"))
        .collect();
    assert!(
        shell[0].1.contains("\nimpl Render for Shell {\n"),
        "the shell's render is found"
    );
    let mut found = offenders_in(shell, drawn_beside_the_host);
    // A dialog a page draws in its own view stays there, and tells `dialogs.rs`: the host gives
    // its focus back.
    found.extend(offenders_in(dialog_makers(), dialogs_not_said));
    assert!(
        found.is_empty(),
        "a dialog of the window is given to its host (`Modals::add_view`), or tells it through \
         `dialogs::modal` or `dialogs::confirm` when its page draws it:\n{}",
        found.join("\n")
    );
}

// ── 9. Spacing: the scale ──────────────────────────────────────────────────────────────────────

/// The gaps and paddings given as a literal instead of a step of `space`.
fn spacing_literals(source: &str) -> Vec<(usize, String)> {
    const SPACING: [&str; 10] = [
        ".gap(", ".gap_x(", ".gap_y(", ".p(", ".px(", ".py(", ".pt(", ".pb(", ".pl(", ".pr(",
    ];
    code(source)
        .filter(|(_, line)| {
            SPACING.iter().any(|call| {
                line.match_indices(call)
                    .any(|(at, _)| line[at + call.len()..].starts_with("px("))
            })
        })
        .map(|(at, line)| (at, line.to_owned()))
        .collect()
}

#[test]
fn a_gap_or_a_padding_off_the_scale_is_found() {
    let sample = ".gap(px(10.))\n.px(px(if narrow { 12. } else { 28. }))\n.gap(space::SM)\n\
                  .py(space::XS)\n.w(px(10.))";
    assert_eq!(
        spacing_literals(sample)
            .into_iter()
            .map(|(at, _)| at)
            .collect::<Vec<_>>(),
        [1, 2]
    );
}

#[test]
fn every_gap_and_padding_of_the_window_is_a_step_of_the_scale() {
    let screens = window()
        .into_iter()
        .filter(|(file, _)| !COMPONENTS.iter().any(|own| file.ends_with(own)))
        .collect();
    let found = offenders_in(screens, spacing_literals);
    assert!(
        found.is_empty(),
        "a gap or a padding is a step of `gpui_design_system::space` (4, 8, 12, 16, 24, 32, 48) or of \
         `design::step` (2, 6, 10, 14):\n{}",
        found.join("\n")
    );
}

// ── The look: its values are in one place ──────────────────────────────────────────────────────

/// The sizes, radii, weights and colours written by hand: each has a name in `src/design.rs`. A
/// size worked out from another (`px(size * 6. / 22.)`) is no size written by hand.
fn values_by_hand(source: &str) -> Vec<(usize, String)> {
    const SIZES: [&str; 5] = [
        ".text_size(",
        ".line_height(",
        ".mono(",
        ".text_in(",
        ".text_lines(",
    ];
    const COLOURS: [&str; 5] = ["hex(", "rgb(", "rgba(", "hsla(", "hsl("];
    const OTHERS: [&str; 5] = [
        "FontWeight(",
        ".font_weight(FontWeight::MEDIUM",
        ".font_weight(FontWeight::SEMIBOLD",
        ".shadow_",
        "theme::radius",
    ];
    // What follows a call starts with a figure, the pixels' own call left out.
    let figure = |rest: &str| {
        let rest = rest.trim_start_matches("gpui_kit::");
        let (rest, whole) = match rest.strip_prefix("px(") {
            Some(rest) => (
                rest,
                rest.find(')').is_none_or(|end| !rest[..end].contains('*')),
            ),
            None => (rest, true),
        };
        whole && rest.starts_with(|c: char| c.is_ascii_digit())
    };
    let given = |line: &str, call: &str| {
        line.match_indices(call).any(|(at, _)| {
            // `rgba(` is not read again in the name of another function.
            let own = !line[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_');
            own && figure(&line[at + call.len()..])
        })
    };
    let rounded = |line: &str| {
        line.match_indices(".rounded").any(|(at, call)| {
            let rest = &line[at + call.len()..];
            rest.find('(').is_some_and(|open| figure(&rest[open + 1..]))
        })
    };
    code(source)
        .filter(|(_, line)| {
            SIZES.iter().chain(&COLOURS).any(|call| given(line, call))
                || OTHERS.iter().any(|call| line.contains(call))
                || rounded(line)
        })
        .map(|(at, line)| (at, line.to_owned()))
        .collect()
}

#[test]
fn a_size_or_a_colour_written_by_hand_is_found() {
    let sample = ".text_size(px(12.5))\n.line_height(gpui_kit::px(17.))\n.mono(11.)\n\
                  .rounded(px(8.))\n.rounded_tl(px(14.))\n.text_color(hex(0x5a5755))\n\
                  .bg(rgba(0x00000080))\n.font_weight(FontWeight::MEDIUM)\n.shadow_lg()\n\
                  .text_detail()\n.mono_small()\n.rounded(radius::CARD)\n.rounded_full()\n\
                  .rounded(px(size * 6. / 22.))\n.text_size(px(12. * scale))\n\
                  .text_color(p.mute)\nhex(look.colour)\n.w(px(10.))";
    assert_eq!(
        values_by_hand(sample)
            .into_iter()
            .map(|(at, _)| at)
            .collect::<Vec<_>>(),
        [1, 2, 3, 4, 5, 6, 7, 8, 9]
    );
}

#[test]
fn a_new_size_or_colour_written_by_hand_is_refused() {
    // `design.rs` holds the values; a padlock is a drawing of its own, and a test's colours are
    // its sample.
    const ELSEWHERE: [(&str, usize); 3] = [
        ("src/design.rs", usize::MAX),
        ("src/face_maker.rs", 1),
        ("src/session/tests.rs", 5),
    ];
    let found = window()
        .into_iter()
        .flat_map(|(file, text)| {
            let found = values_by_hand(&text);
            let most = ELSEWHERE
                .iter()
                .find(|(own, _)| file.ends_with(own))
                .map_or(0, |(_, most)| *most);
            let file = file.display().to_string().replace('\\', "/");
            let over = found.len() > most;
            found
                .into_iter()
                .filter(move |_| over)
                .map(move |(at, line)| format!("{file}:{at}: {line}"))
        })
        .collect::<Vec<_>>();
    assert!(
        found.is_empty(),
        "a size, a radius, a weight and a colour are taken by their name in `src/design.rs` \
         (`.text_detail()`, `radius::CARD`, `p.mute`):\n{}",
        found.join("\n")
    );
}

// ── The conversation's Markdown is drawn in the palette ────────────────────────────────────────

/// The lines that build a Markdown view of the kit's own, which draws in the kit's light theme
/// (dark ink on a dark window, white chips): Markdown is drawn by `MarkdownPiece`, which takes
/// `markdown_style`.
fn markdown_in_the_kit_theme(source: &str) -> Vec<(usize, String)> {
    code(source)
        .filter(|(_, line)| line.contains("TextView::markdown("))
        .map(|(at, line)| (at, line.to_owned()))
        .collect()
}

#[test]
fn a_markdown_view_in_the_kit_theme_is_found() {
    let sample = "TextView::markdown(id(\"report-markdown\"), text.clone())";
    assert_eq!(markdown_in_the_kit_theme(sample).len(), 1);
    assert!(markdown_in_the_kit_theme("TextView::new(&self.state).style(style)").is_empty());
}

#[test]
fn every_markdown_of_the_window_is_drawn_in_the_palette() {
    let found = offenders(markdown_in_the_kit_theme);
    assert!(
        found.is_empty(),
        "Markdown is a `MarkdownPiece` in `markdown_view` (`markdown_style`: the palette's inks and surfaces):\n{}",
        found.join("\n")
    );
}

// ── A sign is an icon or a mark, never a text character ─────────────────────────────────────────

/// What a font draws that looks like a sign: arrows, crosses, ticks, chevrons, dots.
const SIGNS: &str = "✓✔✗✕✖×●■→←↑↓↗↘⟶➜›‹▸▾▴▶◀▼▲⌄⌃";

/// The lines that draw a sign with a character ([`SIGNS`], or `–` alone in a string), which looks
/// like ASCII next to the icons: a sign is an `Icon`, a state its mark. A line that takes apart what
/// a daemon said draws nothing.
fn text_marks(source: &str) -> Vec<(usize, String)> {
    code(source)
        .filter(|(_, line)| !line.contains("split_once("))
        .filter(|(_, line)| line.chars().any(|c| SIGNS.contains(c)) || line.contains("\"–\""))
        .map(|(at, line)| (at, line.to_owned()))
        .collect()
}

#[test]
fn a_sign_drawn_with_a_character_is_found() {
    for sample in [
        "Ending::Exited(0) => (\"✓\", p.ok),",
        "let mark = if ready { \"✓\" } else { \"✗\" };",
        "Some(_) => (\"●\", p.run, \"checks pending\"),",
        "Ending::Stopped => (\"■\", p.faint),",
        "Ending::Interrupted => (\"–\", p.faint),",
        ".child(\"×\")",
        "format!(\"{from} → {to}\")",
        ".child(\"in the rail ›\")",
    ] {
        assert_eq!(text_marks(sample).len(), 1, "{sample}");
    }
    assert!(text_marks("// a comment about ✓ and ✗").is_empty());
    assert!(text_marks(".child(icon(Icon::Check))").is_empty());
    assert!(text_marks("said.split_once(\" → \")").is_empty());
}

#[test]
fn every_state_mark_of_the_window_is_an_icon() {
    let found = offenders(text_marks);
    assert!(
        found.is_empty(),
        "a sign is an `Icon` drawn with `icon(..)`, a state its mark, never a text character:\n{}",
        found.join("\n")
    );
}

/// The words the window and the phone share, and the phone's own: each line with a sign in it.
/// Their tests, and what an agent reads (`memory_given.rs` takes its digest apart, `words.rs` the
/// `‹+3 more›` of a held call), are left out.
#[test]
fn a_character_in_the_place_of_an_icon_is_refused_in_the_words_of_the_window_and_the_phone() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sentences = fs::read_to_string(root.join("crates/flottille-window/locales/en.yml"));
    let mut found: Vec<String> = sentences
        .unwrap()
        .lines()
        .filter(|line| line.chars().any(|c| SIGNS.contains(c)))
        .map(|line| format!("en.yml: {line}"))
        .collect();
    let mut shared = Vec::new();
    for folder in [
        "crates/flottille-protocol/src",
        "crates/flottille-mobile/src",
    ] {
        sources(&root.join(folder), &mut shared);
    }
    for folder in ["app", "core"] {
        kotlin(
            &root.join("apps/android").join(folder).join("src/main"),
            &mut shared,
        );
    }
    assert!(shared.iter().any(|path| path.ends_with("ui/Icons.kt")));
    for path in shared {
        let source = fs::read_to_string(&path).unwrap();
        let said = source.split("#[cfg(test)]").next().unwrap();
        let read = path.ends_with("flottille-protocol/src/words.rs");
        let marks = text_marks(said).into_iter();
        let marks = marks.filter(|(_, line)| {
            // Kotlin's comments of several lines.
            !line.starts_with(['*', '/']) && !(read && line.contains("strip_"))
        });
        found.extend(marks.map(|(at, line)| format!("{}:{at}: {line}", path.display())));
    }
    assert!(
        found.is_empty(),
        "a sign is an icon of the closed list, never a character:\n{}",
        found.join("\n")
    );
}

fn kotlin(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            kotlin(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "kt") {
            found.push(path);
        }
    }
}

// ── Words: the window never says "extension" ───────────────────────────────────────────────────

/// The string literals of the code that say "extension" in words: a text the window shows. A
/// method or a key the daemon names (`"extension.list"`, `"extensions"`) has no space, and is no
/// sentence.
fn says_extension(source: &str) -> Vec<(usize, String)> {
    code(source)
        .filter(|(_, line)| {
            line.split('"')
                .skip(1)
                .step_by(2)
                .any(|text| text.contains(' ') && text.to_lowercase().contains("extension"))
        })
        .map(|(at, line)| (at, line.to_owned()))
        .collect()
}

#[test]
fn a_text_that_says_extension_is_found() {
    let sample = "Section::new(\"review\", \"Review\").sentence(\"An extension of Flottille.\")";
    assert_eq!(says_extension(sample).len(), 1);
    assert_eq!(
        says_extension("toast(Toast::failure(\"Extensions not read\"), cx)").len(),
        1
    );
    assert!(says_extension("ask(\"extension.list\", json!({}))").is_empty());
    assert!(says_extension("let all = listed[\"extensions\"].as_array();").is_empty());
}

#[test]
fn the_window_never_says_extension() {
    let found = offenders(says_extension);
    assert!(
        found.is_empty(),
        "the word \"extension\" never appears in the window (`docs/extensions.md`):\n{}",
        found.join("\n")
    );
}

// ── A one-line text has a way to shrink ────────────────────────────────────────────────────────

/// The lines that set a text on one line (`whitespace_nowrap`) with nothing near them that lets
/// it give way: `overflow_hidden` (it is clipped, and cut with an ellipsis), `text_ellipsis`, or
/// `flex_none` (a short mark that keeps its room, which its siblings give way to). Such a text
/// leaves its frame as soon as it is long. "Near" is the same builder chain: nine lines around.
fn unshrinkable_lines(source: &str) -> Vec<(usize, String)> {
    let lines: Vec<&str> = source.lines().collect();
    code(source)
        .filter(|(_, line)| line.contains(".whitespace_nowrap()"))
        .filter(|(at, _)| {
            let around = &lines[at.saturating_sub(10)..(*at + 9).min(lines.len())];
            !around.iter().any(|line| {
                [".overflow_hidden()", ".text_ellipsis()", ".flex_none()"]
                    .iter()
                    .any(|way| line.contains(way))
            })
        })
        .map(|(at, line)| (at, line.to_owned()))
        .collect()
}

#[test]
fn a_one_line_text_that_cannot_shrink_is_found() {
    let wrong = "div()\n    .mono(12.)\n    .whitespace_nowrap()\n    .child(path)";
    assert_eq!(unshrinkable_lines(wrong).len(), 1);
    for right in [
        "div()\n    .overflow_hidden()\n    .whitespace_nowrap()\n    .child(path)",
        "div()\n    .whitespace_nowrap()\n    .text_ellipsis()\n    .child(path)",
        "div()\n    .flex_none()\n    .whitespace_nowrap()\n    .child(mark)",
    ] {
        assert!(unshrinkable_lines(right).is_empty(), "{right}");
    }
    assert!(unshrinkable_lines("// .whitespace_nowrap() in a comment").is_empty());
}

#[test]
fn every_one_line_text_of_the_window_can_shrink() {
    let found = offenders(unshrinkable_lines);
    assert!(
        found.is_empty(),
        "a text on one line is clipped (`overflow_hidden`, with `text_ellipsis`) so that it never \
         leaves its frame; a path is a `path_line`:\n{}",
        found.join("\n")
    );
}

// ── The composer's toolbar: Send is its only primary ───────────────────────────────────────────

/// The lines of a `reply-` toggle of the composer's toolbar (`Button::choice`) with no `.ghost()`
/// in its builder chain: a choice fills with the accent when it is the chosen one, and in the
/// composer only Send is filled. "In the chain" is the five lines after it.
fn filled_toolbar_choices(source: &str) -> Vec<(usize, String)> {
    let lines: Vec<&str> = source.lines().collect();
    code(source)
        .filter(|(_, line)| line.contains("Button::choice(\"reply-"))
        .filter(|(at, _)| {
            let chain = &lines[at - 1..(*at + 5).min(lines.len())];
            !chain.iter().any(|line| line.contains(".ghost()"))
        })
        .map(|(at, line)| (at, line.to_owned()))
        .collect()
}

#[test]
fn a_toolbar_toggle_filled_with_the_accent_is_found() {
    let wrong = "Button::choice(\"reply-compact\", COMPACT_CHIP, self.compact)\n    .tooltip(HINT)";
    assert_eq!(filled_toolbar_choices(wrong).len(), 1);
    let right =
        "Button::choice(\"reply-compact\", COMPACT_CHIP, on)\n    .ghost()\n    .tooltip(HINT)";
    assert!(filled_toolbar_choices(right).is_empty());
}

#[test]
fn the_composer_s_toggles_are_never_filled_with_the_accent() {
    let found = offenders(filled_toolbar_choices);
    assert!(
        found.is_empty(),
        "Send is the only primary of the composer: a toggle of its toolbar is `.ghost()`:\n{}",
        found.join("\n")
    );
}

// ── A Save beside a field is a secondary button ────────────────────────────────────────────────

/// The `Save` of a section's own field (`id("save")`) that is a primary button: a primary is the
/// one action of a view, and a tab of the project's settings holds several sections that each
/// save apart, so they are secondary (rule 1). The rules editor is both the global one, whose
/// Save may be primary, and a project's, drawn by the `Some(_)` arm of its match: only that arm
/// is held. A dialog's Save is the one action of its dialog, primary: a Save given to a modal's
/// `.action(`, on its line or the one above, is not held (#1650).
fn primary_saves(source: &str) -> Vec<(usize, String)> {
    let lines: Vec<(usize, &str)> = code(source).collect();
    // Whether each line is a modal's action: `.action(` on it or ending the line above.
    let in_dialog: Vec<bool> = (0..lines.len())
        .map(|at| {
            lines[at].1.contains(".action(") || at > 0 && lines[at - 1].1.ends_with(".action(")
        })
        .collect();
    // The `Some(_)` arm that follows each `match self.project {`: eight lines of it.
    let project_arms: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, (_, line))| line.contains("match self.project {"))
        .filter_map(|(at, _)| {
            (at + 1..lines.len()).find(|next| lines[*next].1.starts_with("Some(_) =>"))
        })
        .collect();
    lines
        .iter()
        .enumerate()
        .filter(|(at, (_, line))| {
            line.contains("Button::primary(id(\"save\")")
                && !in_dialog[*at]
                && (!source.contains("fn save_shown")
                    || project_arms.iter().any(|arm| (*arm..arm + 8).contains(at)))
        })
        .map(|(_, (at, line))| (*at, (*line).to_owned()))
        .collect()
}

#[test]
fn a_primary_save_beside_a_field_is_found() {
    assert_eq!(
        primary_saves("let save = Button::primary(id(\"save\"), \"Save\")").len(),
        1
    );
    assert!(primary_saves("Button::secondary(id(\"save\"), \"Save\")").is_empty());
}

#[test]
fn a_dialog_s_primary_save_is_not_held_and_one_beside_its_field_is() {
    let source = "fn dialog(&mut self) -> Modal {\n    crate::dialogs::modal(id(\"dialog\"), \"Prefix\", open, cx)\n\
                  .child(Button::primary(id(\"save\"), \"Save\"))\n\
                  .action(Button::primary(id(\"save\"), \"Save\"))\n\
                  .action(\n    Button::primary(id(\"save\"), \"Save\"),\n)\n}";
    let found = primary_saves(source);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, 3);
}

#[test]
fn a_primary_save_in_a_project_s_rules_editor_is_found_and_the_global_one_is_not() {
    let editor = "fn save_shown() {}\nmatch self.project {\n    None => Button::primary(id(\"save\"), \"Save\"),\n    Some(_) => Button::primary(id(\"save\"), \"Save\"),\n}";
    assert_eq!(primary_saves(editor).len(), 1);
    assert_eq!(primary_saves(editor)[0].0, 4);
    let right = editor.replace("Some(_) => Button::primary", "Some(_) => Button::secondary");
    assert!(primary_saves(&right).is_empty());
}

#[test]
fn the_saves_of_a_project_s_settings_are_secondary() {
    let sections = [
        "conventions.rs",
        "message_checks.rs",
        "project_settings.rs",
        "rules.rs",
        "workspaces_folder.rs",
    ];
    let found = offenders_in(
        window()
            .into_iter()
            .filter(|(file, _)| sections.iter().any(|name| file.ends_with(name)))
            .collect(),
        primary_saves,
    );
    assert!(
        found.is_empty(),
        "a Save beside a field is `Button::secondary`:\n{}",
        found.join("\n")
    );
}

// ── The kit's rules, held on the window's sources ──────────────────────────────────────────────

/// The lines that draw a black of their own: a shadow is a role of the palette
/// (`Palette::shadow`), lighter in Light.
fn own_blacks(source: &str) -> Vec<(usize, String)> {
    code(source)
        .filter(|(_, line)| line.contains("hsla(0., 0., 0."))
        .map(|(at, line)| (at, line.to_owned()))
        .collect()
}

#[test]
fn a_black_of_its_own_is_found() {
    let found = own_blacks("color: hsla(0., 0., 0., 0.5),\n// hsla(0., 0., 0., 1.)\n");
    assert_eq!(found, vec![(1, "color: hsla(0., 0., 0., 0.5),".to_owned())]);
}

#[test]
fn no_overlay_of_the_window_draws_a_shadow_in_a_black_of_its_own() {
    let found = offenders(own_blacks);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// The lines that open GPUI's own tooltip, which follows the pointer: a tooltip is anchored to its
/// element (`Button::tooltip`, `gpui_design_system::tipped`).
fn pointer_tooltips(source: &str) -> Vec<(usize, String)> {
    code(source)
        .filter(|(_, line)| line.contains(".tooltip(|") || line.contains(".tooltip(move |"))
        .map(|(at, line)| (at, line.to_owned()))
        .collect()
}

#[test]
fn a_tooltip_that_follows_the_pointer_is_found() {
    let found =
        pointer_tooltips(".tooltip(|w, cx| view)\n.tooltip(move |w, cx| view)\n.tooltip(\"x\")");
    assert_eq!(found.len(), 2);
}

#[test]
fn no_source_of_the_window_uses_the_tooltip_that_follows_the_pointer() {
    let found = offenders(pointer_tooltips);
    assert!(
        found.is_empty(),
        "GPUI's tooltip opens under the pointer:\n{}",
        found.join("\n")
    );
}

// ── 15. One way to choose a model ──────────────────────────────────────────────────────────────

/// A `Select` whose block (back to its function, its match arm or its closure) speaks of models,
/// a judge or a compactor: a choice of a model built outside `ModelChoice`.
fn model_selects(source: &str) -> Vec<(usize, String)> {
    let lines: Vec<(usize, &str)> = code(source).collect();
    lines
        .iter()
        .enumerate()
        .filter(|(_, (_, line))| line.contains("Select::new("))
        .filter(|(at, _)| {
            let mut block = Vec::new();
            for (_, line) in lines[..=*at].iter().rev() {
                block.push(*line);
                if without_visibility(line).starts_with("fn ")
                    || line.contains("=> {")
                    || line.contains("= |")
                {
                    break;
                }
            }
            block.iter().any(|line| {
                let line = line.to_lowercase();
                ["model", "judge", "compactor"]
                    .iter()
                    .any(|word| line.contains(word))
            })
        })
        .map(|(_, (at, line))| (*at, (*line).to_owned()))
        .collect()
}

#[test]
fn a_select_of_models_outside_model_choice_is_refused() {
    let sample = "fn judge_section(&self) {\n\
                  let entries = self.judge_entries();\n\
                  let options = entries.iter().map(|e| SelectOption::new(e.0, e.1));\n\
                  Select::new(\"judge-model\", options, chosen)\n\
                  }\n\
                  fn sessions_section(&self) {\n\
                  Select::new(\"sessions-days\", options, chosen)\n\
                  }";
    assert_eq!(model_selects(sample).len(), 1);
    let found = offenders(model_selects);
    assert!(
        found.is_empty(),
        "a model is chosen with `ModelChoice` (rule 15), never a `Select` of its own:\n{}",
        found.join("\n")
    );
}

/// The files that make a choice of a model, each with how many it makes and how many it dresses
/// with what every one offers (`model_choice.rs`).
fn model_choices() -> Vec<(String, usize, usize)> {
    let mut found = Vec::new();
    for (file, source) in window() {
        let count = |what: [&str; 2]| {
            code(&source)
                .map(|(_, line)| what.iter().filter(|what| line.contains(**what)).count())
                .sum::<usize>()
        };
        let made = count(["ModelChoice::new(", "ModelPicker::new("]);
        if made > 0 {
            let file = file.display().to_string().replace('\\', "/");
            let (_, file) = file.rsplit_once("/src/").expect("a source of the window");
            found.push((
                file.to_owned(),
                made,
                count(["dressed(", "dressed_picker("]),
            ));
        }
    }
    found.sort();
    found
}

#[test]
fn each_place_that_chooses_a_model_takes_the_one_choice() {
    let found = model_choices();
    let places: Vec<&str> = found.iter().map(|(path, ..)| path.as_str()).collect();
    assert_eq!(
        places,
        [
            // What every machine may share: new sessions, the judge, the compactor.
            "all_settings.rs",
            // A bot, new or changed, then the list of its sessions' models and its helpers'.
            "bots/form.rs",
            "bots/models.rs",
            // A new session, and a running one.
            "composer.rs",
            // Each of Review's checks, in Settings and in a project.
            "extensions/mod.rs",
            "memory/settings.rs",
            "routines/form.rs",
            "settings/compaction.rs",
            "settings/judge.rs",
            "settings/new_sessions.rs",
        ]
    );
    for (path, made, dressed) in &found {
        assert!(
            dressed >= made,
            "{path}: a choice without the providers' marks and accounts"
        );
    }
}

// ── 4. A switch's label names what it turns on ─────────────────────────────────────────────────

/// The literals of a source, as a person reads them: comments and the tests at the end of a file
/// left out, a continued line (`\` at its end) joined into one, each with the line it starts on.
fn literals(source: &str) -> Vec<(usize, String)> {
    let source = source.split("#[cfg(test)]").next().unwrap_or(source);
    let chars: Vec<char> = source.chars().collect();
    let (mut at, mut line) = (0, 1);
    let mut found = Vec::new();
    while at < chars.len() {
        match chars[at] {
            '\n' => {
                line += 1;
                at += 1;
            }
            '/' if chars.get(at + 1) == Some(&'/') => {
                while at < chars.len() && chars[at] != '\n' {
                    at += 1;
                }
            }
            // A character or a lifetime: never a text.
            '\'' => {
                at += match (chars.get(at + 1), chars.get(at + 2)) {
                    (Some('\\'), _) => 4,
                    (_, Some('\'')) => 3,
                    _ => 1,
                };
            }
            '"' => {
                let (start, mut text) = (line, String::new());
                at += 1;
                while at < chars.len() && chars[at] != '"' {
                    if chars[at] == '\\' {
                        at += 1;
                        if chars.get(at) == Some(&'\n') {
                            while chars.get(at).is_some_and(|c| c.is_whitespace()) {
                                line += usize::from(chars[at] == '\n');
                                at += 1;
                            }
                            continue;
                        }
                        text.push(' ');
                    } else {
                        line += usize::from(chars[at] == '\n');
                        text.push(chars[at]);
                    }
                    at += 1;
                }
                at += 1;
                found.push((start, text));
            }
            _ => at += 1,
        }
    }
    found
}

/// The calls that open with `marker` (`Switch::new(`), each as its own text up to the closing
/// parenthesis, with the line it starts on: what a neighbouring call says is not its own.
fn calls(source: &str, marker: &str) -> Vec<(usize, String)> {
    let source = source.split("#[cfg(test)]").next().unwrap_or(source);
    let mut found = Vec::new();
    for (start, _) in source.match_indices(marker) {
        let line_start = source[..start].rfind('\n').map_or(0, |at| at + 1);
        if source[line_start..start].trim_start().starts_with("//") {
            continue;
        }
        let (mut depth, mut quoted, mut escaped, mut end) = (0, false, false, source.len());
        for (at, c) in source[start..].char_indices() {
            match c {
                _ if escaped => escaped = false,
                '\\' if quoted => escaped = true,
                '"' => quoted = !quoted,
                '(' if !quoted => depth += 1,
                ')' if !quoted => {
                    depth -= 1;
                    if depth == 0 {
                        end = start + at + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        let line = source[..start].matches('\n').count() + 1;
        found.push((line, source[start..end].to_owned()));
    }
    found
}

/// A switch whose label says its state instead of what it turns on: the switch already draws
/// whether it is on.
fn state_labelled_switches(source: &str) -> Vec<(usize, String)> {
    const STATES: [&str; 5] = ["On", "Off", "Enabled", "Disabled", "Use"];
    calls(source, "Switch::new(")
        .into_iter()
        .flat_map(|(at, call)| {
            literals(&call)
                .into_iter()
                .filter(|(_, text)| STATES.contains(&text.as_str()))
                .map(move |(_, text)| (at, format!("Switch labelled {text:?}")))
        })
        .collect()
}

#[test]
fn a_switch_labelled_with_its_state_is_found() {
    let sample = "Switch::new(\n\"task-flag-serve\",\non,\n\"Enabled\",\n)\n\
                  Switch::new(id, on, \"Use\")";
    assert_eq!(state_labelled_switches(sample).len(), 2);
    let right = "Switch::new(\"x\", on, \"Review changes\").hint(\"On a diff\")";
    assert!(state_labelled_switches(right).is_empty());
}

#[test]
fn no_switch_is_labelled_on_enabled_or_use() {
    let found = offenders(state_labelled_switches);
    assert!(
        found.is_empty(),
        "a switch's label names what it turns on, never its state (rule 4):\n{}",
        found.join("\n")
    );
}

// ── 8. Words ───────────────────────────────────────────────────────────────────────────────────

/// The words of how Flottille is built, which the window never says (rule 8).
const INTERNAL: [&str; 15] = [
    "pilot",
    // A session is a child session, or another session (#2631).
    "led",
    "leader",
    "leads",
    "detach",
    "detached",
    "handed",
    "pass",
    "verifier",
    "compactor",
    "daemon",
    "worktree",
    "slot",
    "handoff",
    "providers.toml",
];

/// The texts of a source that read as words (a sentence, or a capitalised label) and hold an
/// internal word, in any case, plural included. Element ids and keys of a message are not words.
fn internal_words(source: &str) -> Vec<(usize, String)> {
    literals(source)
        .into_iter()
        .filter(|(_, text)| text.contains(' ') || text.starts_with(|c: char| c.is_uppercase()))
        .filter(|(_, text)| {
            let lower = text.to_lowercase();
            lower.contains("providers.toml")
                || lower.split(|c: char| !c.is_alphanumeric()).any(|word| {
                    INTERNAL.iter().any(|internal| {
                        word == *internal
                            || word == format!("{internal}s")
                            || word == format!("{internal}es")
                    })
                })
        })
        .collect()
}

#[test]
fn an_internal_word_in_a_text_is_found() {
    let sample = "f(\"Its pilot answers at the end of its turn.\");\n\
                  f(\"cannot reach the daemon\");\n\
                  f(\"A workspace takes a worktree \\\n of it.\");\n\
                  f(\"Reads providers.toml\");\n\
                  f(\"Run the Compactors\");";
    let found = internal_words(sample);
    assert_eq!(found.len(), 5, "{found:?}");
    // Not the words: a key, a longer word, a comment, the tests of the file.
    let right = "f(\"pilot\");\nf(\"The password is kept\");\nf(\"Its parent answers\");\n\
                 // Its pilot answers\n#[cfg(test)]\nmod tests { f(\"the daemon\"); }";
    assert!(
        internal_words(right).is_empty(),
        "{:?}",
        internal_words(right)
    );
}

#[test]
fn no_internal_word_reaches_the_window() {
    let found = offenders(|source| {
        internal_words(source)
            .into_iter()
            .map(|(at, text)| (at, text.chars().take(100).collect()))
            .collect()
    });
    assert!(
        found.is_empty(),
        "the window speaks of what the user sees and does, never of how Flottille is built \
         (rule 8):\n{}",
        found.join("\n")
    );
}

// ── 8. The same gesture has the same verb ──────────────────────────────────────────────────────

/// What the window registers rather than creates: the project, a folder that exists already, a
/// device that exists already and joins the user's list ("Add a device", `docs/remote.md`), an
/// account the user has with its program ("Add an account", `docs/agents.md`), a model a provider
/// offers, which joins those a bot may use ("Add a model", `docs/bots.md`), a key the user has with
/// the service it opens ("Add a key", `docs/vault.md`), a service that is there without Flottille
/// ("Add a service", `docs/extensions.md`).
const ADDS: [&str; 8] = [
    "Add a project",
    "Add this project",
    "Add this folder",
    "Add a device",
    "Add an account",
    "Add a model",
    "Add a key",
    "Add a service",
];

/// A button or a dialog that creates and says "Add …": it says "New …" (a dialog's own button
/// only says "Add", its title says what is new).
fn adding_creators(source: &str) -> Vec<(usize, String)> {
    ["Button::", "Modal::new(", "dialogs::modal(", ".action("]
        .into_iter()
        .flat_map(|marker| calls(source, marker))
        .flat_map(|(at, call)| {
            literals(&call)
                .into_iter()
                .filter(|(_, text)| text.starts_with("Add ") && !ADDS.contains(&text.as_str()))
                .map(move |(_, text)| (at, text))
        })
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

#[test]
fn a_creating_button_that_says_add_is_found() {
    let sample = "Button::secondary(\"add-task\", \"Add task\")\n\
                  Modal::new(\"skill-modal\", \"Add a skill\")\n\
                  Button::primary(\n\"save-entry\",\nif edit { \"Save\" } else { \"Add entry\" },\n)";
    assert_eq!(
        adding_creators(sample).len(),
        3,
        "{:?}",
        adding_creators(sample)
    );
    let right = "Button::secondary(\"add-task\", \"New task\")\n\
                 Button::primary(\"save-task\", \"Add\")\n\
                 Button::primary(\"add-project-next\", \"Add this project\")";
    assert!(adding_creators(right).is_empty());
}

#[test]
fn creating_buttons_say_new() {
    let found = offenders(adding_creators);
    assert!(
        found.is_empty(),
        "the same gesture has the same verb: New step, skill, command, task, entry (rule 8):\n{}",
        found.join("\n")
    );
}

/// What opens a form of the vault, by the name of the section's function that calls `fill`. Each
/// one is reached by the places named; `fill` says whether the entry exists: a form for an entry
/// that exists says Edit, keeps its secret left empty and shows no error for it (#961, #1308). A
/// new opener is added here on purpose, with that rule in mind, and never writes through its own
/// path.
const VAULT_FORM_OPENERS: [(&str, &str); 4] = [
    ("add", "Settings → Vault, New entry"),
    (
        "add_prefilled",
        "a project's Tracker or Vault tab, New entry; an agent's request, New entry; a \
         connection request's New entry…",
    ),
    ("edit_proposed", "an agent's proposed edit, Edit"),
    (
        "edit",
        "a row of Settings → Vault or of a project's Vault tab; a connection review's Edit entry",
    ),
];

/// The functions of `source` (name and body) whose body holds `needle`.
fn functions_holding(source: &str, needle: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut current: Option<(String, bool)> = None;
    for line in source.lines() {
        let code = line.trim_start();
        if (code.starts_with("pub fn ") || code.starts_with("fn ")) && line.len() - code.len() <= 4
        {
            if let Some((name, true)) = current.take() {
                found.push(name);
            }
            let name = code
                .trim_start_matches("pub ")
                .trim_start_matches("fn ")
                .split(['(', '<'])
                .next()
                .unwrap_or_default()
                .to_owned();
            current = Some((name, false));
        } else if let Some((_, holds)) = current.as_mut()
            && !code.starts_with("//")
            && code.contains(needle)
        {
            *holds = true;
        }
    }
    if let Some((name, true)) = current {
        found.push(name);
    }
    found
}

#[test]
fn a_function_that_holds_a_text_is_found() {
    let source = "impl A {\n    pub fn one(&mut self) {\n        self.fill(a);\n    }\n    \
                  fn two(&self) {\n        // self.fill(b);\n    }\n    fn three(&self) {\n        self.fill(c);\n    }\n}";
    assert_eq!(functions_holding(source, "self.fill("), ["one", "three"]);
}

#[test]
fn every_form_of_the_window_that_writes_a_vault_entry_is_listed() {
    let files = window();
    let of = |name: &str| {
        files
            .iter()
            .find(|(file, _)| file.ends_with(name))
            .unwrap_or_else(|| panic!("{name} is a source of the window"))
    };
    // One form writes an entry: the section's Save builds the write, the actions send it.
    let mut writers: Vec<_> = files
        .iter()
        .filter(|(_, text)| code(text).any(|(_, line)| line.contains("VaultWrite::Set {")))
        .map(|(file, _)| file.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    writers.sort();
    assert_eq!(
        writers,
        ["actions.rs", "vault.rs"],
        "an entry is written by the vault's one form (`VaultSection::save`), sent by the \
         actions; another place that builds `VaultWrite::Set` has a form of its own, whose rule \
         for an empty secret is its own: {writers:?}"
    );
    let (_, vault) = of("src/vault.rs");
    assert_eq!(
        functions_holding(vault, "VaultWrite::Set {"),
        ["save"],
        "only Save builds the write of an entry"
    );
    // Every way to open the form goes through `fill`, which says whether the entry exists.
    let mut openers = functions_holding(vault, "self.fill(");
    openers.sort();
    let mut listed: Vec<_> = VAULT_FORM_OPENERS.iter().map(|(name, _)| *name).collect();
    listed.sort();
    assert_eq!(
        openers, listed,
        "a form of the vault opens through `fill` and is listed in VAULT_FORM_OPENERS: for an \
         entry that exists it says Edit, keeps the secret left empty, and asks no secret"
    );
    // Whether the form is an edit is decided in one place, never by an opener.
    assert_eq!(
        functions_holding(vault, "self.form.open("),
        ["fill"],
        "`fill` alone decides if the form edits an entry that exists"
    );
}

/// The labels no accessibility client is told, numbered from 1: GPUI makes a node only of an
/// element that has a role, and drops the label of any other. An element's chain is the calls at
/// the nesting its label is at, from where its expression starts to where it ends: a role given to
/// a child or a parent is not the element's. `.presses(` sets the role of a button.
fn labels_without_a_role(source: &str) -> Vec<(usize, String)> {
    let lines: Vec<&str> = source.lines().collect();
    let code: String = lines
        .iter()
        .map(|line| match line.trim_start().starts_with("//") {
            true => "\n".to_owned(),
            false => format!("{line}\n"),
        })
        .collect();
    code.match_indices(".aria_label(")
        .filter(|(at, _)| {
            let chain = chain(&code, *at);
            !chain.contains(".role(") && !chain.contains(".presses(")
        })
        .map(|(at, _)| {
            let line = code[..at].matches('\n').count();
            (line + 1, lines[line].trim().to_owned())
        })
        .collect()
}

/// The calls of the chain around `at`, what is between their parentheses left out.
fn chain(code: &str, at: usize) -> String {
    let ends = |c: char, depth: i32| depth == 0 && matches!(c, ';' | ',' | '{' | '}' | '=');
    let (mut before, mut depth) = (Vec::new(), 0);
    for c in code[..at].chars().rev() {
        match c {
            ')' | ']' => depth += 1,
            '(' | '[' if depth == 0 => break,
            '(' | '[' => depth -= 1,
            c if ends(c, depth) => break,
            _ => {}
        }
        if depth == 0 {
            before.push(c);
        }
    }
    let mut calls: String = before.into_iter().rev().collect();
    depth = 0;
    for c in code[at..].chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' if depth == 0 => break,
            ')' | ']' => depth -= 1,
            c if ends(c, depth) => break,
            _ => {}
        }
        if depth == 0 || (depth == 1 && c == '(') {
            calls.push(c);
        }
    }
    calls
}

#[test]
fn a_label_with_no_role_is_found() {
    let found = |source| labels_without_a_role(source).len();
    assert_eq!(found("div().id(id).aria_label(name).child(x)"), 1);
    assert_eq!(
        found("div().aria_label(name).child(div().role(Role::Label))"),
        1,
        "the role is the helper's"
    );
    assert_eq!(found("div().aria_label(name).role(Role::Group)"), 0);
    assert_eq!(found("div().aria_label(name(a, b)).presses(f)"), 0);
    assert_eq!(found("div().reads(text)"), 0);
}

#[test]
fn a_label_of_the_window_has_a_role() {
    // `a11y.rs` holds the one that is meant to have none, `noted`.
    let files = window()
        .into_iter()
        .filter(|(file, _)| !file.ends_with("a11y.rs"))
        .collect();
    let found = offenders_in(files, labels_without_a_role);
    assert!(
        found.is_empty(),
        "an accessibility client is told no label without a role: `.reads(..)` for a text, \
         `.presses(..)` for what is clicked, `.role(..)` for a group, `.noted(..)` for what it is \
         not to be told (src/a11y.rs):\n{}",
        found.join("\n")
    );
}

/// The active descendants marked whether or not their group has the keyboard: the mark is in a
/// `.when(..)` that asks the group's `is_focused(..)`, or it is found.
fn active_without_the_focus(source: &str) -> Vec<(usize, String)> {
    let code: String = source
        .lines()
        .map(|line| match line.trim_start().starts_with("//") {
            true => "\n".to_owned(),
            false => format!("{line}\n"),
        })
        .collect();
    code.match_indices(".aria_active_descendant(")
        .filter(|(at, _)| {
            let held = code[..*at].rfind(".when(").is_some_and(|when| {
                let asked = &code[when..*at];
                // Still inside its parentheses.
                asked.matches('(').count() > asked.matches(')').count()
                    && asked.contains("is_focused(")
            });
            !held
        })
        .map(|(at, _)| {
            let line = code[..at].matches('\n').count();
            (
                line + 1,
                source.lines().nth(line).unwrap().trim().to_owned(),
            )
        })
        .collect()
}

#[test]
fn an_active_descendant_marked_without_the_focus_is_found() {
    let found = |source| active_without_the_focus(source).len();
    assert_eq!(found("div().aria_active_descendant()"), 1);
    assert_eq!(found("d.when(on, |d| d.aria_active_descendant())"), 1);
    assert_eq!(
        found("d.when(focus.is_focused(window), |d| d.flex()).aria_active_descendant()"),
        1,
        "the condition is another call's"
    );
    let held =
        "d.when(\n    on && self.focus.is_focused(window),\n    |d| d.aria_active_descendant(),\n)";
    assert_eq!(found(held), 0);
}

#[test]
fn an_active_descendant_is_marked_only_in_the_group_that_has_the_focus() {
    let found = offenders(active_without_the_focus);
    assert!(
        found.is_empty(),
        "a window has one active descendant at most, the option of the group the keyboard is in: \
         `.when(on && focus.is_focused(window), |d| d.aria_active_descendant())`:\n{}",
        found.join("\n")
    );
}

// ── 17. An answer closes the form it was asked from, and no other ──────────────────────────────

/// The writes of `source` that close a form or a dialog by hand: with the line, the function and
/// the code. Those in a `close`, a `cancel` or an `.on_close(..)` are left out: the user's own
/// gesture. An answer closes a form by [`Opened::answered`], which none of these is.
fn closed_by_hand(source: &str) -> Vec<(usize, String)> {
    const HELD: [&str; 7] = [
        "form", "editing", "dialog", "sharing", "copying", "looking", "renaming",
    ];
    let closes = |line: &str| {
        let line = line.trim_end_matches([',', ';']);
        let called = |at: usize| {
            let args = &line[at..];
            args.starts_with("(cx)") || args.starts_with("(window, cx)")
        };
        let gesture = line.match_indices("self.close").any(|(at, close)| {
            let rest = &line[at + close.len()..];
            let name = rest.find('(').unwrap_or(rest.len());
            (name == 0 || rest.starts_with('_')) && called(at + close.len() + name)
        });
        gesture
            || line.ends_with(".close()")
            || line.ends_with("= Form::Closed")
            || (line.ends_with("open = false") && !line.starts_with("let "))
            || line.ends_with("editing = false")
            || HELD
                .iter()
                .any(|field| line.ends_with(&format!(".{field} = None")))
    };
    let mut found = Vec::new();
    let (mut name, mut on_close) = (String::new(), None);
    for (at, whole) in source.lines().enumerate() {
        let line = whole.trim();
        let depth = whole.len() - whole.trim_start().len();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if let Some(rest) = without_visibility(line).strip_prefix("fn ") {
            name = rest.split(['(', '<']).next().unwrap_or_default().to_owned();
            on_close = None;
        }
        if on_close.is_some_and(|opened| depth <= opened) {
            on_close = None;
        }
        if line.contains(".on_close(") {
            on_close = Some(depth);
        }
        let gesture = name == "close" || name.starts_with("close_") || name == "cancel";
        if !gesture && on_close.is_none() && closes(line) {
            found.push((at + 1, format!("{name}: {line}")));
        }
    }
    found
}

#[test]
fn a_form_closed_by_hand_is_found() {
    let sample = |signature: &str, close: &str| format!("    {signature} {{\n        self.{close}");
    // Whatever the answer is given as: a refusal, a number, a word for whether it was kept.
    for signature in [
        "pub fn written(&mut self, refused: Option<String>, cx: &mut Context<Self>)",
        "pub fn saved(&mut self, asked: u64, cx: &mut Context<Self>)",
        "fn answered(&mut self, kept: bool)",
        "pub(super) fn answered(&mut self, kept: bool)",
    ] {
        for close in [
            "form = Form::Closed;",
            "open = false;",
            "keep_open = false;",
            "editing = None;",
            "editing = false;",
            "form.close();",
            "close(cx);",
            "close_share(cx);",
        ] {
            let found = closed_by_hand(&sample(signature, close));
            assert_eq!(found.len(), 1, "{signature}: {close}");
            assert!(
                !found[0].1.starts_with(':'),
                "its function is named: {found:?}"
            );
        }
    }
    // Closed by the user, or by the opening the answer names.
    let close = "pub fn close(&mut self, cx: &mut Context<Self>)";
    assert!(closed_by_hand(&sample(close, "open = false;")).is_empty());
    let dialog = "fn dialog() {\n    modal\n        .on_close(move |_, cx| {\n            \
                  this.form.close();\n        })\n        .child(body);\n    this.form.close();";
    assert_eq!(closed_by_hand(dialog).len(), 1, "after the closure");
    let named = "fn written(&mut self, asked: For, refused: Option<String>) {\n    \
                 let its = self.form.answered(&asked, refused.is_none());";
    assert!(closed_by_hand(named).is_empty());
}

/// The user clicks what closes it, and asks what it was open for.
const CLICKED: &str = "the user's own click";

/// The functions that close by hand and may: the file, the function, the code, and why. Another
/// line of the same function is refused.
const CLOSED_BY_HAND: [(&str, &str, &str, &str); 42] = [
    (
        "services/page.rs",
        "leave_settings",
        "self.close_said(cx);",
        "the settings it slides over are left",
    ),
    (
        "extensions/connection_request.rs",
        "answered",
        "self.open = false;",
        "compares the number of the request",
    ),
    (
        "extensions/connections.rs",
        "answered",
        "self.review_open = false;",
        "compares the name of the connection reviewed",
    ),
    (
        "findings.rs",
        "answered",
        "self.open = false;",
        "compares the finding",
    ),
    (
        "project_removal.rs",
        "answered",
        "self.open = false;",
        "compares the number of the read",
    ),
    (
        "extensions/connection_request.rs",
        "forget",
        "self.close(cx);",
        "the request itself is gone",
    ),
    (
        "run_block.rs",
        "started",
        "self.open = false;",
        "a block that folds, not a form",
    ),
    (
        "run_block.rs",
        "press_run",
        "run.open = false;",
        "a block that folds, not a form",
    ),
    (
        "conversation.rs",
        "fold",
        "review.open = false;",
        "a block that folds, not a form",
    ),
    (
        "session/runs.rs",
        "sync_watches",
        "self.close_command(cx);",
        "the output of a run that is gone, not a form",
    ),
    (
        "session/removal.rs",
        "follow_removal",
        "removal.open = false;",
        "the workspace it asks to remove is gone",
    ),
    (
        "whats_new.rs",
        "open",
        "self.all_open = false;",
        "a fold, as the page opens",
    ),
    (
        "project_settings.rs",
        "open_tracker",
        "self.lend_open = false;",
        "a fold, as it opens",
    ),
    (
        "accounts.rs",
        "open",
        "self.kept_open = false;",
        "a fold, as the form opens",
    ),
    (
        "vault.rs",
        "fill",
        "self.groups_open = false;",
        "a menu, as the form opens",
    ),
    (
        "vault.rs",
        "fill",
        "self.uses_open = false;",
        "a menu, as the form opens",
    ),
    (
        "vault.rs",
        "groups_offered",
        "this.groups_open = false;",
        CLICKED,
    ),
    ("vault.rs", "binding", "this.uses_open = false;", CLICKED),
    (
        "group_name.rs",
        "open",
        "self.renaming = None;",
        "a new group, as the form opens",
    ),
    (
        "memory/forms.rs",
        "open_new",
        "self.editing = None;",
        "a new entry, as the form opens",
    ),
    (
        "routines/form.rs",
        "open_new",
        "self.editing = None;",
        "a new routine, as the form opens",
    ),
    ("bots/settings.rs", "save", "self.close(cx);", CLICKED),
    (
        "browsers.rs",
        "set",
        "self.close_view(cx);",
        "the page watched, not a form",
    ),
    (
        "extensions/connection_request.rs",
        "review",
        "self.open = false;",
        CLICKED,
    ),
    (
        "extensions/connection_request.rs",
        "edit",
        "self.open = false;",
        CLICKED,
    ),
    (
        "extensions/connections.rs",
        "edit_entry",
        "self.review_open = false;",
        CLICKED,
    ),
    (
        "extensions/connections.rs",
        "review_left",
        "self.review_open = false;",
        CLICKED,
    ),
    (
        "machines_page.rs",
        "rename",
        "self.renaming = None;",
        CLICKED,
    ),
    ("rename.rs", "save", "self.close(cx);", CLICKED),
    ("group_name.rs", "save", "self.close(cx);", CLICKED),
    (
        "project_removal.rs",
        "remove",
        "self.open = false;",
        CLICKED,
    ),
    ("run_params.rs", "run", "self.close(cx);", CLICKED),
    ("rules.rs", "leave", "self.editing = false;", CLICKED),
    (
        "session/removal.rs",
        "confirm_removal",
        "removal.open = false;",
        CLICKED,
    ),
    (
        "session/removal.rs",
        "removal_dialog",
        "removal.open = false;",
        CLICKED,
    ),
    (
        "shell/navigation.rs",
        "go",
        "self.close_modal(window, cx);",
        "the user goes to another page",
    ),
    (
        "shell/navigation.rs",
        "open",
        "return self.close_piece(window, cx);",
        "the user asks for the page under the piece, which is no form",
    ),
    ("shell/switcher.rs", "toggle", "self.close(cx);", CLICKED),
    ("shell/switcher.rs", "choose", "self.close(cx);", CLICKED),
    ("tasks.rs", "keep_param", "self.close_param(cx);", CLICKED),
    ("tasks.rs", "remove_param", "self.close_param(cx);", CLICKED),
    ("browsers.rs", "answer", "watching.dialog = None;", CLICKED),
];

#[test]
fn no_answer_closes_a_form_without_saying_its_opening() {
    let mut listed = Vec::new();
    let found: Vec<_> = offenders(closed_by_hand)
        .into_iter()
        // The form's own state, which `answered` closes.
        .filter(|line| !line.contains("/src/opening.rs:"))
        // Paths that are drawn, no form.
        .filter(|line| !line.contains("/src/sea.rs:"))
        .filter(|line| {
            let known = CLOSED_BY_HAND.iter().find(|(file, name, code, _)| {
                line.contains(&format!("/src/{file}:"))
                    && line.ends_with(&format!(": {name}: {code}"))
            });
            listed.extend(known);
            known.is_none()
        })
        .collect();
    assert!(
        found.is_empty(),
        "an answer that comes late closes the form opened since: the form is an `Opened`, the \
         request carries the `For` it gives and the answer brings it back (`opening.rs`). Closed \
         by the user, it is by `close` or listed:\n{}",
        found.join("\n")
    );
    for known in &CLOSED_BY_HAND {
        assert!(
            listed.contains(&known),
            "no longer closes by hand: {known:?}"
        );
    }
}

// ── The pictures of a choice ───────────────────────────────────────────────────────────────────

/// What draws a choice.
const CHOICES: [&str; 7] = [
    "SelectOption::new(",
    "MenuItem::new(",
    "ChoiceRow::new(",
    "ChipOption::new(",
    "RadioChoices::new(",
    "Segmented::new(",
    "Dropdown::new(",
];

/// What draws the picture of a bot, of a project, of a machine or of a brand.
const PICTURES: [&str; 12] = [
    "glyphs::device(",
    "brands::mark(",
    "brands::of_service(",
    "project_picture::drawn(",
    "machines::mark(",
    "machines::tile(",
    "avatar(",
    "bots::face(",
    "bots::still(",
    "one_of_many(",
    "glyphs::GITHUB",
    "glyphs::JIRA",
];

/// The functions that draw a choice and a picture of their own in it, or that make a picture of a
/// choice: what names a bot, a project, a machine or a brand is given the one picture of it
/// (`choice_picture.rs`), which the choice draws.
fn pictures_beside_a_choice(source: &str) -> Vec<String> {
    let holding = |needles: &[&str]| -> Vec<String> {
        let held = needles
            .iter()
            .flat_map(|needle| functions_holding(source, needle));
        held.collect()
    };
    let pictures = holding(&PICTURES);
    let mut found: Vec<String> = holding(&CHOICES)
        .into_iter()
        .filter(|name| pictures.contains(name))
        .chain(holding(&["Picture::new("]))
        .collect();
    found.sort();
    found.dedup();
    found
}

#[test]
fn a_picture_drawn_beside_a_choice_is_found() {
    let source = "fn one() {\n    SelectOption::new(key, name).leading(glyphs::device(icon))\n}\n\
                  fn two() {\n    let mark = project_picture::drawn(&name, side, cx);\n    \
                  div().child(mark).child(ChoiceRow::new(id, name))\n}\n\
                  fn three() {\n    Picture::new(name, draw)\n}\n\
                  fn four() {\n    SelectOption::new(key, name).picture(choice_picture::project(name))\n}\n\
                  fn five() {\n    row.leading(project_picture::drawn(&name, side, cx))\n}";
    assert_eq!(pictures_beside_a_choice(source), ["one", "three", "two"]);
}

#[test]
fn no_screen_draws_a_picture_of_its_own_beside_a_choice() {
    // The machine a bot is on, which its settings say and no one chooses.
    const SAID: (&str, &str) = ("bots/settings.rs", "render");
    let found: Vec<String> = window()
        .into_iter()
        .filter(|(file, _)| !file.ends_with("choice_picture.rs"))
        .flat_map(|(file, text)| {
            let file = file.display().to_string().replace('\\', "/");
            let names = pictures_beside_a_choice(&text);
            names.into_iter().map(move |name| (file.clone(), name))
        })
        .filter(|(file, name)| !(file.ends_with(SAID.0) && name == SAID.1))
        .map(|(file, name)| format!("{file}: {name}"))
        .collect();
    assert!(
        found.is_empty(),
        "the picture of what a choice names is `choice_picture`'s, given to its entry:\n{}",
        found.join("\n")
    );
}
