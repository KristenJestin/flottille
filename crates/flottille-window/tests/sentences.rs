//! Every sentence the user reads comes from `locales/en.yml` (`docs/reference/gpui.md`, "The
//! sentences"): none is written in the code of a screen. The scan reads the window's sources as
//! syntax trees; the pages not moved yet are `NOT_MOVED`, a list that only shrinks. The other
//! tests hold the file and what a sentence costs.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use flottille_window::sentences;
use proc_macro2::{TokenStream, TokenTree};
use syn::visit::Visit;

/// The pages whose sentences are still in their code, each with how many it holds. A page that is
/// moved leaves the list, one that loses a sentence has its number lowered; a page is never added
/// and a number never raised: the new sentence goes into the file instead.
const NOT_MOVED: &[(&str, usize)] = &[
    ("about.rs", 36),
    ("accounts.rs", 33),
    ("actions.rs", 52),
    ("add_project.rs", 27),
    ("all_settings.rs", 87),
    ("ask_dock.rs", 4),
    ("attachments.rs", 30),
    ("bot_tasks.rs", 6),
    ("bots.rs", 22),
    ("bots/form.rs", 13),
    ("bots/header.rs", 2),
    ("bots/list.rs", 2),
    ("bots/look.rs", 27),
    ("bots/new.rs", 22),
    ("bots/notebook.rs", 4),
    ("bots/settings.rs", 42),
    ("browsers.rs", 16),
    ("chart.rs", 28),
    ("claude.rs", 9),
    ("commands.rs", 35),
    ("commit_checks.rs", 26),
    ("composer.rs", 18),
    ("connection_review.rs", 4),
    ("conventions.rs", 45),
    ("conversation.rs", 149),
    ("device.rs", 2),
    ("diagram.rs", 7),
    ("done.rs", 58),
    ("drawn_blocks.rs", 13),
    ("end_led.rs", 8),
    ("exceptions.rs", 13),
    ("extensions/connection_request.rs", 75),
    ("extensions/connections.rs", 246),
    ("extensions/mod.rs", 17),
    ("extensions/review.rs", 26),
    ("face/sheet.rs", 3),
    ("face_maker.rs", 11),
    ("group_name.rs", 12),
    ("inline_paths.rs", 4),
    ("inline_pictures.rs", 5),
    ("instance.rs", 1),
    ("items.rs", 62),
    ("leads.rs", 1),
    ("leaves.rs", 6),
    ("limit_bar.rs", 5),
    ("link.rs", 20),
    ("links_card.rs", 10),
    ("listens.rs", 13),
    ("live_view.rs", 19),
    ("loading.rs", 7),
    ("machines.rs", 58),
    ("machines_page.rs", 83),
    ("memory/forms.rs", 25),
    ("memory/mod.rs", 9),
    ("memory/project.rs", 5),
    ("memory/session.rs", 5),
    ("memory/settings.rs", 90),
    ("memory/tab.rs", 84),
    ("message_checks.rs", 15),
    ("mode.rs", 7),
    ("model.rs", 60),
    ("open.rs", 1),
    ("opening.rs", 1),
    ("page.rs", 8),
    ("picture_viewer.rs", 8),
    ("programs.rs", 19),
    ("progress.rs", 32),
    ("project.rs", 37),
    ("project/ended.rs", 3),
    ("project/place.rs", 37),
    ("project_removal.rs", 30),
    ("project_settings.rs", 169),
    ("providers.rs", 20),
    ("question_card.rs", 32),
    ("queued.rs", 11),
    ("quotes.rs", 1),
    ("rename.rs", 7),
    ("repositories.rs", 12),
    ("routines.rs", 71),
    ("routines/form.rs", 59),
    ("routines/tab.rs", 57),
    ("rules.rs", 64),
    ("run_block.rs", 12),
    ("run_line.rs", 7),
    ("run_params.rs", 6),
    ("runs.rs", 46),
    ("services.rs", 70),
    ("session.rs", 4),
    ("session/about.rs", 2),
    ("session/bot.rs", 3),
    ("session/browser.rs", 2),
    ("session/conversation.rs", 7),
    ("session/conversation/drawn.rs", 7),
    ("session/ending.rs", 6),
    ("session/follow.rs", 5),
    ("session/held.rs", 2),
    ("session/launched.rs", 11),
    ("session/markdown.rs", 3),
    ("session/memory.rs", 1),
    ("session/menu.rs", 17),
    ("session/pictures.rs", 1),
    ("session/quoting.rs", 3),
    ("session/rail.rs", 7),
    ("session/rail/agents.rs", 8),
    ("session/rail/drawn.rs", 37),
    ("session/rail/tie.rs", 1),
    ("session/rail/workspace.rs", 7),
    ("session/removal.rs", 17),
    ("session/reply.rs", 10),
    ("session/reply/slash.rs", 3),
    ("session/requests.rs", 1),
    ("session/row.rs", 29),
    ("session/row/drawn.rs", 17),
    ("session/row/parts.rs", 12),
    ("session/runs.rs", 4),
    ("session/sending.rs", 6),
    ("session/waiting.rs", 1),
    ("session/words.rs", 25),
    ("session_link.rs", 24),
    ("session_options.rs", 6),
    ("settings.rs", 11),
    ("setup.rs", 107),
    ("shared_mark.rs", 2),
    ("shell.rs", 3),
    ("shell/answers.rs", 27),
    ("shell/bell.rs", 11),
    ("shell/bots.rs", 13),
    ("shell/elsewhere.rs", 9),
    ("shell/folds.rs", 2),
    ("shell/groups.rs", 3),
    ("shell/navigation.rs", 4),
    ("shell/opener.rs", 4),
    ("shell/pages.rs", 1),
    ("shell/project.rs", 3),
    ("shell/rows.rs", 1),
    ("shell/sessions.rs", 1),
    ("shell/settings.rs", 7),
    ("shell/snapshot.rs", 9),
    ("shell/switcher.rs", 32),
    ("shell/top_bar.rs", 13),
    ("shown_files.rs", 11),
    ("sign_in.rs", 35),
    ("skills.rs", 38),
    ("state.rs", 1),
    ("subscriptions.rs", 18),
    ("tasks.rs", 160),
    ("teardown.rs", 7),
    ("text_viewer.rs", 4),
    ("to_end.rs", 1),
    ("tokens.rs", 5),
    ("travelled_folder.rs", 14),
    ("tree.rs", 34),
    ("tunnels.rs", 9),
    ("update_bar.rs", 2),
    ("usage.rs", 105),
    ("vault.rs", 99),
    ("vault_ask.rs", 33),
    ("version.rs", 63),
    ("waiting.rs", 34),
    ("whats_new.rs", 13),
    ("workspaces_folder.rs", 29),
];

/// The sources whose texts with a space are for a program, or for us: a drawing and its errors on
/// the command line, a query of a grammar, the window's log.
const NO_SCREEN: [&str; 5] = [
    "design.rs",
    "face/still.rs",
    "glyphs.rs",
    "highlight.rs",
    "window_log.rs",
];

/// The names of programs and of a thing's own, the same in every language.
const NAMES: [&str; 4] = ["Brave Search", "DuckDuckGo", "Flottille", "Omarchy"];

/// The macros whose words are for who works on Flottille, never for the user.
const FOR_US: [&str; 10] = [
    "assert",
    "assert_eq",
    "assert_ne",
    "debug_assert",
    "debug_assert_eq",
    "eprintln",
    "panic",
    "todo",
    "unimplemented",
    "unreachable",
];

/// The methods whose words are for us too: a panic's, and a line of the window's log.
const TOLD_US: [&str; 3] = ["expect", "info", "debug"];

/// The methods that show their text as it is: a word alone, in lower case, is one there and an id
/// anywhere else.
const SHOWS: [&str; 9] = [
    "aria_label",
    "child",
    "detail",
    "hint",
    "line",
    "placeholder",
    "reads",
    "sentence",
    "tooltip",
];

/// The text without the holes of `format!`.
fn without_holes(text: &str) -> String {
    let mut depth = 0;
    text.chars()
        .filter(|c| {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => return depth <= 0,
            }
            false
        })
        .collect()
}

/// Whether a text reads as words: several, or a label with its capital. An id, a key of a message
/// or a method of the daemon is neither.
fn is_said(text: &str) -> bool {
    if NAMES.contains(&text) {
        return false;
    }
    let text = without_holes(text);
    let words = text.contains(char::is_whitespace) && text.contains(char::is_alphabetic);
    let mut first = text.chars();
    let label = first.next().is_some_and(char::is_uppercase)
        && first.next().is_some_and(char::is_lowercase);
    words || label
}

/// Whether a text shown as it is says a word.
fn is_a_word(text: &str) -> bool {
    !NAMES.contains(&text)
        && without_holes(text)
            .chars()
            .filter(|c| c.is_alphabetic())
            .count()
            > 1
}

/// The sentences written in a source, and the keys it says, by the macro that says them.
#[derive(Default)]
struct Scan {
    written: Vec<String>,
    said: BTreeSet<Said>,
}

/// One `say!` or `say_count!`: its key, whether it counts, and the names of its holes.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Said {
    key: String,
    counts: bool,
    holes: BTreeSet<String>,
}

fn for_the_tests(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && attr
                .parse_args::<syn::Path>()
                .is_ok_and(|path| path.is_ident("test"))
    })
}

impl Scan {
    /// The texts of a macro's tokens, which syn leaves as they are.
    fn tokens(&mut self, tokens: TokenStream) {
        let mut attribute = false;
        for token in tokens {
            // A comment on what the macro declares is `#[doc = ".."]` there.
            let commented = attribute;
            attribute = matches!(&token, TokenTree::Punct(mark) if mark.as_char() == '#');
            match token {
                TokenTree::Group(_) if commented => {}
                TokenTree::Group(group) => self.tokens(group.stream()),
                TokenTree::Literal(literal) => {
                    if let syn::Lit::Str(text) = syn::Lit::new(literal) {
                        self.visit_lit_str(&text);
                    }
                }
                _ => {}
            }
        }
    }

    /// What a `say!` or a `say_count!` says: its key, then `name = value` for each hole.
    fn say(&mut self, counts: bool, tokens: TokenStream) {
        let mut arguments = vec![Vec::new()];
        for token in tokens {
            match &token {
                TokenTree::Punct(comma) if comma.as_char() == ',' => arguments.push(Vec::new()),
                _ => arguments.last_mut().unwrap().push(token),
            }
        }
        let mut arguments = arguments.into_iter();
        let key = match arguments.next().as_deref() {
            Some([TokenTree::Literal(key)]) => match syn::Lit::new(key.clone()) {
                syn::Lit::Str(key) => key.value(),
                _ => panic!("a key is a text"),
            },
            _ => panic!("a key is written whole, so that the scan finds it"),
        };
        let mut holes = BTreeSet::new();
        for (at, argument) in arguments.enumerate() {
            // The first argument of `say_count!` is the count, which has no name.
            if !(counts && at == 0)
                && let Some(TokenTree::Ident(name)) = argument.first()
            {
                holes.insert(name.to_string());
            }
            self.tokens(argument.into_iter().collect());
        }
        self.said.insert(Said { key, counts, holes });
    }
}

impl<'ast> Visit<'ast> for Scan {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        let attrs = match item {
            syn::Item::Fn(item) => &item.attrs,
            syn::Item::Impl(item) => &item.attrs,
            syn::Item::Mod(item) => &item.attrs,
            _ => return syn::visit::visit_item(self, item),
        };
        if !for_the_tests(attrs) {
            syn::visit::visit_item(self, item);
        }
    }

    // A comment, a derive or a condition: never a text of the window.
    fn visit_attribute(&mut self, _: &'ast syn::Attribute) {}

    fn visit_lit_str(&mut self, text: &'ast syn::LitStr) {
        let text = text.value();
        if is_said(&text) {
            self.written.push(text);
        }
    }

    fn visit_macro(&mut self, called: &'ast syn::Macro) {
        let name = called.path.segments.last().unwrap().ident.to_string();
        match name.as_str() {
            "say" => self.say(false, called.tokens.clone()),
            "say_count" => self.say(true, called.tokens.clone()),
            name if FOR_US.contains(&name) => {}
            _ => self.tokens(called.tokens.clone()),
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let method = call.method.to_string();
        if TOLD_US.contains(&method.as_str()) {
            return self.visit_expr(&call.receiver);
        }
        if SHOWS.contains(&method.as_str()) {
            for shown in &call.args {
                if let syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(text),
                    ..
                }) = shown
                    && !is_said(&text.value())
                    && is_a_word(&text.value())
                {
                    self.written.push(text.value());
                }
            }
        }
        syn::visit::visit_expr_method_call(self, call);
    }
}

fn scan(source: &str) -> Scan {
    let mut found = Scan::default();
    found.visit_file(&syn::parse_file(source).expect("a source parses"));
    found
}

fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs")
            // The tests of a page, in a file of their own.
            && path.file_name().is_some_and(|name| name != "tests.rs")
        {
            found.push(path);
        }
    }
}

/// Every source of the window by its name from `src`, with what the scan found in it.
fn window() -> BTreeMap<String, Scan> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root, &mut files);
    assert!(files.len() > 20, "the sources were found: {}", files.len());
    files
        .into_iter()
        .map(|file| {
            let name = file.strip_prefix(&root).unwrap().display().to_string();
            // The list names its files with `/`, whatever the system writes.
            let name = name.replace('\\', "/");
            (name, scan(&fs::read_to_string(&file).unwrap()))
        })
        .collect()
}

/// What the rule refuses in `found` (each file's sentences), with `not_moved` the pages left.
fn refused(found: &BTreeMap<String, Vec<String>>, not_moved: &[(&str, usize)]) -> Vec<String> {
    let mut refused = Vec::new();
    for (file, written) in found {
        let kept = not_moved
            .iter()
            .find(|(name, _)| name == file)
            .map_or(0, |(_, kept)| *kept);
        if written.len() > kept {
            refused.push(format!(
                "{file}: {} sentences in its code, {kept} at most: {written:?}",
                written.len()
            ));
        }
    }
    for (file, kept) in not_moved {
        let left = found.get(*file).map_or(0, Vec::len);
        if left < *kept {
            refused.push(format!("{file}: {left} left, lower its number ({kept})"));
        }
    }
    refused
}

#[test]
fn a_sentence_written_in_a_screen_is_found() {
    for sample in [
        "Button::primary(\"save\", \"Save\")",
        "toast(Toast::failure(\"the key was not kept\"), cx)",
        "div().child(format!(\"{count} on\"))",
        "div().child(\"on\")",
        "div().child(say!(\"a.key\", name = \"This machine\"))",
        "json!({\"text\": \"Go on\"})",
    ] {
        let found = scan(&format!("fn f() {{ {sample}; }}")).written;
        assert_eq!(found.len(), 1, "{sample}: {found:?}");
    }
    for right in [
        "Button::primary(\"save\", say!(\"a.key\"))",
        "div().id(format!(\"row-{id}\")).child(\"·\").child(\"Flottille\")",
        "ask(\"extension.list\", json!({\"state\": \"open\"}))",
        "list.first().expect(\"a tab of the page\")",
        "eprintln!(\"the window cannot open: {error}\")",
        "log.info(format!(\"window {full} started\"))",
        "thread_local! { /// The log of the window.\n static LOG: u8 = 0; }",
    ] {
        let found = scan(&format!("/// A comment.\nfn f() {{ {right}; }}")).written;
        assert!(found.is_empty(), "{right}: {found:?}");
    }
    let tests = "#[cfg(test)]\nmod tests { fn f() { g(\"A sentence of a test\"); } }";
    assert!(scan(tests).written.is_empty());
}

#[test]
fn the_list_of_the_pages_not_moved_only_shrinks() {
    let found = BTreeMap::from([("page.rs".to_owned(), vec!["Save".to_owned(); 2])]);
    assert!(refused(&found, &[("page.rs", 2)]).is_empty());
    // One more sentence, in a page of the list or in another.
    assert_eq!(refused(&found, &[("page.rs", 1)]).len(), 1);
    assert_eq!(refused(&found, &[]).len(), 1);
    // One less: its number goes down with it, and a page wholly moved leaves the list.
    assert_eq!(refused(&found, &[("page.rs", 3)]).len(), 1);
    assert_eq!(refused(&found, &[("page.rs", 2), ("gone.rs", 1)]).len(), 1);
    assert!(NOT_MOVED.iter().all(|(_, kept)| *kept > 0));
}

#[test]
fn no_sentence_is_written_in_the_code_of_a_screen() {
    let found = window()
        .into_iter()
        .filter(|(file, _)| !NO_SCREEN.contains(&file.as_str()))
        .map(|(file, scan)| (file, scan.written))
        .collect();
    let refused = refused(&found, NOT_MOVED);
    assert!(
        refused.is_empty(),
        "a sentence the user reads is in `locales/en.yml`, said with `say!` \
         (docs/reference/gpui.md, \"The sentences\"):\n{}",
        refused.join("\n")
    );
}

/// The names of the holes of a sentence of the file: `%{name}`.
fn holes(sentence: &str) -> BTreeSet<String> {
    sentence
        .split("%{")
        .skip(1)
        .map(|rest| rest.split_once('}').expect("a hole is closed").0.to_owned())
        .collect()
}

#[test]
fn a_key_with_no_sentence_is_never_shown_as_a_key() {
    assert_eq!(sentences::said("no.such.key"), "");
    assert_eq!(sentences::filled("no.such.key", &[("name", &"x")]), "");
    // Nor is one said at all: each key of the code has its sentence, with the same holes, and
    // each sentence of the file is said somewhere.
    let file = sentences::english();
    let mut wrong = Vec::new();
    let mut used = BTreeSet::new();
    for (source, scan) in window() {
        for said in scan.said {
            let keys = match said.counts {
                true => vec![format!("{}.one", said.key), format!("{}.other", said.key)],
                false => vec![said.key],
            };
            for key in keys {
                match file.get(&key) {
                    None => wrong.push(format!("{source}: `{key}` has no sentence")),
                    Some(sentence) => {
                        let mut holes = holes(sentence);
                        // A form may say its count in words (`an hour`), or not at all.
                        if said.counts {
                            holes.remove("count");
                        }
                        if holes != said.holes {
                            wrong.push(format!(
                                "{source}: `{key}` is given {:?}, and says {sentence:?}",
                                said.holes
                            ));
                        }
                    }
                }
                used.insert(key);
            }
        }
    }
    for (key, sentence) in &file {
        if !used.contains(key) {
            wrong.push(format!("`{key}` is said nowhere"));
        }
        if sentence.is_empty() || sentence.contains("  ") {
            wrong.push(format!("`{key}` is empty or has a run of spaces"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_sentence_is_said_with_its_values() {
    assert_eq!(
        sentences::filled("settings.providers.not_checked", &[("title", &"Codex")]),
        "Codex was not checked"
    );
}

/// The allocations of each thread, counted: what a sentence costs is measured, not supposed.
struct Counting;

thread_local! {
    static ALLOCATED: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: every call goes to the system's allocator as it came.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATED.try_with(|count| count.set(count.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        unsafe { System.dealloc(at, layout) }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let _ = ALLOCATED.try_with(|count| count.set(count.get() + 1));
        unsafe { System.realloc(at, layout, size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn allocations(what: impl Fn()) -> usize {
    let before = ALLOCATED.with(Cell::get);
    for _ in 0..100 {
        what();
    }
    ALLOCATED.with(Cell::get) - before
}

/// GPUI draws a view again at each change, and each draw looks its sentences up again.
#[test]
fn a_sentence_costs_no_more_than_its_text_in_the_code() {
    // The table is made once, at the first sentence.
    sentences::said("settings.judge.title");
    let looked_up = allocations(|| {
        std::hint::black_box(sentences::said("settings.judge.title"));
    });
    assert_eq!(looked_up, 0, "a sentence is lent by the table");
    let title = "Codex".to_owned();
    let written = allocations(|| {
        std::hint::black_box(format!("{title} was not checked"));
    });
    let filled = allocations(|| {
        std::hint::black_box(sentences::filled(
            "settings.providers.not_checked",
            &[("title", &title)],
        ));
    });
    assert!(filled <= written, "{filled} for {written} with `format!`");
    let start = std::time::Instant::now();
    for _ in 0..100_000 {
        std::hint::black_box(sentences::said("settings.judge.title"));
    }
    println!("a sentence is looked up in {:?}", start.elapsed() / 100_000);
}
