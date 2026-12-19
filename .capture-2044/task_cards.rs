//! Throwaway capture of a bot's task list and task cards (#2044), never committed: invented data.

use std::time::Duration;

use flottille_window::bot_tasks::{CardParts, Task, TaskList, Tasks, card};
use flottille_window::glyphs::Assets;
use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, IntoElement, ParentElement, Render, Styled,
    WeakEntity, Window, WindowBounds, WindowOptions, div, px, size,
};
use serde_json::{Value, json};

fn session(id: &str, title: &str, state: &str, extra: Value) -> Value {
    let mut s = json!({"id": id, "title": title, "state": state, "project": "atlas",
        "model": "Opus 4.8", "needs_you": false});
    for (k, v) in extra.as_object().unwrap() {
        s[k] = v.clone();
    }
    s
}

fn pr(n: u32, state: &str) -> Value {
    json!({"key": format!("#{n}"), "state": state, "url": format!("https://forge.example/atlas/pull/{n}")})
}

struct Page {
    list: Entity<TaskList>,
    cards: Vec<(Task, CardParts)>,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = gpui_design_system::palette(cx);
        let mut column = div()
            .w(px(780.))
            .mx_auto()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(self.list.clone());
        for (task, parts) in &mut self.cards {
            let id = task.id;
            column = column.child(div().px(px(24.)).child(card(
                Some(task),
                &task.title.clone(),
                parts,
                WeakEntity::new_invalid(),
                None,
                Some("Dev".into()),
                id,
                cx,
            )));
        }
        div()
            .size_full()
            .bg(p.bg)
            .text_color(p.text)
            .pt(px(12.))
            .child(column)
    }
}

fn main() {
    let long_session = "Rewrite the published history of the export so that no commit names the tool that wrote it, then check every tag and say which ones moved";
    let tasks = Tasks::of(&json!({"open": [
        {"id": 1, "title": "Rewrite the published history (drop the tool's mention)", "state": "in_progress",
         "sessions": [session("s9", long_session, "working", json!({}))]},
        {"id": 2, "title": "Fix the flaky export test", "state": "waiting_for_you", "sessions": []}
    ], "history": []}));
    let short = Task::of(&json!({"id": 10, "title": "Fix the login redirect", "state": "in_progress",
        "pull": "#412",
        "sessions": [
            session("s1", "Fix the login redirect", "working", json!({"ticket": {"key": "atlas#231", "url": "https://forge.example/atlas/issues/231"}})),
            session("s2", "Fix the flaky export test", "idle", json!({"needs_you": true, "model": "Sonnet 5.5", "ticket": {"key": "atlas#244", "url": "https://forge.example/atlas/issues/244"}})),
            session("s3", "Review the export of every report before the release and say which columns moved since the last one", "ended", json!({"pull_request": pr(412, "open")})),
            session("s4", "Speed up the search index", "failed", json!({"project": "kit", "model": "Sonnet 5.5", "pull_request": pr(88, "draft")})),
            session("s5", "Read the release notes", "idle", json!({"machine": "server"}))
        ]}));
    let long = Task::of(&json!({"id": 11,
        "title": "Rewrite the published history of the export so that no commit names the tool that wrote it, and check every tag of the repository",
        "state": "waiting_for_you",
        "sessions": [session("s6", "Rewrite the history", "working", json!({}))]}));
    gpui_kit::application().with_assets(Assets).run(move |cx| {
        flottille_window::init(cx);
        let bounds = Bounds::centered(None, size(px(900.), px(1100.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        let tasks = tasks.clone();
        gpui_kit::open_window(options, cx, move |_, cx| {
            let list = cx.new(|cx| {
                let mut list = TaskList::new(WeakEntity::new_invalid());
                list.set(tasks, cx);
                list.toggle(1, cx);
                list
            });
            cx.new(|_| Page {
                list,
                cards: vec![(short, CardParts::default()), (long, CardParts::default())],
            })
        })
        .expect("a window");
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(30)).await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
