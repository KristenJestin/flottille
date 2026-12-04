//! The rail's Subscriptions section: what the session's agents wait for outside Flottille (the
//! next event of a pull request or a ticket, `docs/design.md` §5.6): the pull request or the
//! ticket, a run the agent started and follows (`Run #43 of api`), or a wake the agent asked for,
//! each on one line with a Cancel that the daemon carries out (`subscription.cancel`); the events,
//! since when and until when (`until merged or closed`, or the deadline the agent gave) are in the
//! line's tooltip. They are the agents' business more than the user's: the section is folded at
//! first under its heading and its count, and its list stops at [`RAIL_LIST_MAX`] and scrolls
//! inside, so the sections under it stay in sight (#1640). Nothing is drawn while the session waits for
//! nothing; a row unfolds when a subscription opens and folds away when it ends, whatever ended it.

use std::time::Duration;

use flottille_core::subscription::NO_DEADLINE;
use gpui_design_system::{
    Button, Group, Icon, Item, Listing, Palette, ScrollArea, Type, changing, icon, palette,
    presence, presence_of, space, tipped,
};
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Render,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Task, TestSupportExt as _,
    WeakEntity, Window, div, px,
};
use serde_json::Value;

use crate::project::repository_label;
use crate::session::{RAIL_LINE, RAIL_LIST_MAX, SessionPage, clock, said_at};
use crate::shell::now_ms;

/// A subscription of the session, as `subscription.list` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct SubscriptionRow {
    pub id: String,
    /// The agent it wakes.
    pub agent: String,
    /// The pull request in a few words: `#12 of api` (the project's own name for its folder);
    /// `Ticket #5 of api` or `Ticket ABC-1` for a ticket; `Wake: <why>` for a wake.
    pub pull: String,
    /// A wake the agent asked for (the source `timer`), not a pull request's events.
    pub wake: bool,
    /// The following of a session the agent started (the source `session`), or of a run it
    /// started (the source `run`): no end of its own.
    pub following: bool,
    /// A following paused because the two sessions wrote to each other without the user.
    pub paused: bool,
    /// What the session followed waits for the user, a request each: `request #12, a call held
    /// for approval: fs_read: …` (#1305).
    pub waits: Vec<String>,
    pub events: Vec<String>,
    pub created_at: u64,
    pub expires_at: u64,
    /// What ends a subscription the agent gave no deadline: `until merged or closed`.
    pub until: Option<&'static str>,
}

/// A run in a few words, from what names it (a run's subscription's `target`, or the `run` of a
/// tree's line): `Run 43 of api` on GitHub, `Run #43 of api` elsewhere.
pub fn run_named(run: &Value) -> String {
    format!(
        "Run {}{} of {}",
        if run["forge"] == "github" { "" } else { "#" },
        run["run"].as_u64().unwrap_or_default(),
        repository_label(
            run["project"].as_str().unwrap_or_default(),
            run["repository"].as_str().unwrap_or_default()
        )
    )
}

impl SubscriptionRow {
    pub fn of(value: &Value) -> SubscriptionRow {
        let target = &value["target"];
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let wake = value["source"] == "timer";
        let run = value["source"] == "run";
        let following = value["source"] == "session" || run;
        let expires_at = value["expires_at"].as_u64().unwrap_or(0);
        let until = match value["source"].as_str() {
            _ if wake || following || expires_at < NO_DEADLINE => None,
            Some("tickets") => Some("until closed"),
            _ => Some("until merged or closed"),
        };
        SubscriptionRow {
            id: text(&value["id"]),
            agent: text(&value["agent"]),
            pull: match (wake, value["source"] == "tickets") {
                (true, _) => format!("Wake: {}", text(&target["why"])),
                _ if run => run_named(target),
                _ if following => format!("Following {}", text(&target["title"])),
                (false, true) => match text(&target["repository"]).as_str() {
                    "" => format!("Ticket {}", text(&target["key"])),
                    repository => format!(
                        "Ticket #{} of {}",
                        text(&target["key"]),
                        repository_label(
                            target["project"].as_str().unwrap_or_default(),
                            repository
                        )
                    ),
                },
                (false, false) => format!(
                    "#{} of {}",
                    target["number"].as_u64().unwrap_or_default(),
                    repository_label(
                        target["project"].as_str().unwrap_or_default(),
                        target["repository"].as_str().unwrap_or_default()
                    )
                ),
            },
            wake,
            following,
            paused: value["paused"] == true,
            waits: value["waits"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|wait| {
                    format!(
                        "request #{}, {}",
                        wait["number"].as_u64().unwrap_or_default(),
                        text(&wait["what"])
                    )
                })
                .collect(),
            events: value["events"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|event| event.as_str().map(str::to_owned))
                .collect(),
            created_at: value["created_at"].as_u64().unwrap_or(0),
            expires_at,
            until,
        }
    }

    /// What the session followed waits for the user, said once: `Waits for you: request #12, …`;
    /// none when it waits for nothing of theirs.
    pub fn waits_said(&self) -> Option<String> {
        (!self.waits.is_empty()).then(|| format!("Waits for you: {}", self.waits.join("; ")))
    }

    /// What its tooltip says: the events waited for, since when and until when; when it is due
    /// for a wake.
    pub fn details(&self, now: u64) -> String {
        match self.wake {
            true => self.times(now),
            false => format!("{} · {}", self.events.join(", "), self.times(now)),
        }
    }

    /// Whether its time left is drawn, and drawn again as it passes.
    fn timed(&self) -> bool {
        !self.following && self.until.is_none()
    }

    /// `since 14:05 · until merged or closed`; `since 14:05 · expires in 30 min` with a deadline;
    /// `at 10:42` for a wake.
    pub fn times(&self, now: u64) -> String {
        if self.wake {
            return format!("at {}", clock(self.expires_at));
        }
        let since = said_at(self.created_at);
        let since = since.rsplit(", ").next().unwrap_or(&since);
        // A following has no end of its own.
        if self.following {
            return format!("since {since}");
        }
        if let Some(until) = self.until {
            return format!("since {since} · {until}");
        }
        let left = self.expires_at.saturating_sub(now).div_ceil(60_000);
        let left = match left {
            0..=119 => format!("{left} min"),
            _ => format!("{} h", left.div_ceil(60)),
        };
        format!("since {since} · expires in {left}")
    }
}

/// What a paused following says, above its Resume.
pub const PAUSED: &str = "Paused: the two sessions wrote to each other fifty times without you. \
    Resume, or write to either, to go on.";

/// The rail's Subscriptions section.
pub struct SubscriptionList {
    page: WeakEntity<SessionPage>,
    rows: Vec<SubscriptionRow>,
    /// The rows as drawn: one that ends folds away before it is gone.
    list: Listing<SubscriptionRow>,
    error: Option<SharedString>,
    /// Draws the time left again each half minute, while a subscription is open.
    ticker: Option<Task<()>>,
    /// Whether the user unfolded the section, as the rail's other folds are kept: with the page.
    open: bool,
    /// How far the list is scrolled within its height.
    scroll: ScrollHandle,
}

impl SubscriptionList {
    pub fn new(page: WeakEntity<SessionPage>) -> Self {
        Self {
            page,
            rows: Vec::new(),
            list: Listing::default(),
            error: None,
            ticker: None,
            open: false,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn rows(&self) -> &[SubscriptionRow] {
        &self.rows
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// What the daemon listed; nothing is drawn again when it is what was drawn.
    pub fn set(&mut self, rows: Vec<SubscriptionRow>, cx: &mut Context<Self>) {
        if self.rows == rows {
            return;
        }
        // A following, or a subscription with no deadline, has no time left to draw again.
        if !rows.iter().any(SubscriptionRow::timed) {
            self.ticker = None;
        } else if self.ticker.is_none() {
            self.ticker = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_secs(30))
                        .await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }));
        }
        self.rows = rows;
        cx.notify();
    }

    /// The daemon refused to cancel one, and why; none clears it.
    pub fn failed(&mut self, why: Option<String>, cx: &mut Context<Self>) {
        self.error = why.map(Into::into);
        cx.notify();
    }

    /// One subscription on one line: its icon, its title and its Cancel, the events waited for,
    /// since when and until when in the title's tooltip. What its followed session waits for the
    /// user, and a pause, unfold under the line.
    fn row(
        &self,
        row: &SubscriptionRow,
        now: u64,
        p: Palette,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let id = |part: &str| ElementId::Name(format!("subscription-{part}-{}", row.id).into());
        let paused = presence(
            id("paused-block"),
            row.following && row.paused,
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(space::XS)
                .pt(space::XS)
                .child(
                    div()
                        .id(id("paused"))
                        .text_size(px(11.5))
                        .text_color(p.faint)
                        .aria_label(PAUSED)
                        .child(PAUSED)
                        .test_support(),
                )
                .child({
                    let (page, subscription) = (self.page.clone(), row.id.clone());
                    Button::quiet(id("resume"), "Resume").on_click(move |_, _, cx| {
                        page.update(cx, |page, cx| page.resume_following(&subscription, cx))
                            .ok();
                    })
                }),
        );
        // What the session followed waits for the user unfolds under it, its words fading into
        // the next when a request comes or goes, and folds away once nothing of theirs waits.
        let waits = {
            let (fade, line_id) = (id("waits-fade"), id("waits"));
            presence_of(
                id("waits-block"),
                row.waits_said().map(SharedString::from),
                move |said| {
                    changing(fade, said, move |said| {
                        div()
                            .id(line_id)
                            .pt(space::XS)
                            .text_size(px(11.5))
                            .text_color(p.faint)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .aria_label(said.clone())
                            .child(said)
                            .test_support()
                            .into_any_element()
                    })
                    .into_any_element()
                },
            )
        };
        let cancel = {
            let (page, subscription) = (self.page.clone(), row.id.clone());
            Button::icon(id("cancel"), Icon::Close, "Cancel").on_click(move |_, _, cx| {
                page.update(cx, |page, cx| page.cancel_subscription(&subscription, cx))
                    .ok();
            })
        };
        let title = div()
            .id(id("pull"))
            .flex_1()
            .min_w_0()
            .text_size(px(13.))
            .medium()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .aria_label(SharedString::from(row.pull.clone()))
            .child(SharedString::from(row.pull.clone()));
        let title = tipped(title, row.details(now), RAIL_LINE, window, cx);
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .id(id("row"))
                    .h(px(RAIL_LINE))
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .px(space::SM)
                    .child(
                        icon(Icon::Clock)
                            .flex_none()
                            .size(px(14.))
                            .text_color(p.faint),
                    )
                    .child(title)
                    .child(cancel)
                    .test_support(),
            )
            .child(
                div()
                    .px(space::SM)
                    .flex()
                    .flex_col()
                    .child(waits)
                    .child(paused),
            )
            .into_any_element()
    }
}

impl Render for SubscriptionList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entries: Vec<(String, SubscriptionRow)> = self
            .rows
            .iter()
            .map(|row| (row.id.clone(), row.clone()))
            .collect();
        let at = cx.background_executor().now();
        self.list.sync(entries, at, cx.reduce_motion());
        let p = palette(cx);
        let now = now_ms();
        let present = !self.list.is_empty();
        let listed: Vec<(String, SubscriptionRow, gpui_design_system::Placement)> = self
            .list
            .rows()
            .map(|listed| {
                (
                    listed.key.to_owned(),
                    listed.value.clone(),
                    listed.placement,
                )
            })
            .collect();
        let rows: Vec<AnyElement> = listed
            .into_iter()
            .map(|(key, row, placement)| {
                let content = self.row(&row, now, p, window, cx);
                Item::new(
                    ElementId::Name(format!("subscription-item-{key}").into()),
                    placement,
                    content,
                )
                .into_any_element()
            })
            .collect();
        // What is open now: a row that ended is no longer counted while it folds away.
        let count = self.rows.len();
        let this = cx.entity().downgrade();
        let section = div()
            .id("rail-subscriptions")
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(p.line)
            .pt(space::SM)
            .pb(space::MD)
            .child(
                Group::new("rail-subscriptions-heading", "Subscriptions", count)
                    // As tall as the rail's other headings (`rail_label`).
                    .header_height(px(32.))
                    .open(self.open)
                    .on_toggle(move |open, _, cx| {
                        this.update(cx, |list, cx| {
                            list.open = open;
                            cx.notify();
                        })
                        .ok();
                    })
                    .child(
                        ScrollArea::new("rail-subscriptions-list", &self.scroll, px(RAIL_LIST_MAX))
                            .children(rows),
                    ),
            )
            .child(presence_of(
                "rail-subscriptions-error-block",
                self.error.clone(),
                move |error| {
                    div()
                        .id("rail-subscriptions-error")
                        .px(space::SM)
                        .py(space::XS)
                        .text_size(px(11.5))
                        .text_color(p.fail)
                        .aria_label(error.clone())
                        .child(error)
                        .test_support()
                        .into_any_element()
                },
            ))
            .test_support();
        presence("rail-subscriptions-presence", present, section)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(expires_at: u64) -> SubscriptionRow {
        SubscriptionRow::of(&json!({
            "id": "sub-1",
            "target": {"project": "app", "workspace": "login", "repository": ".", "number": 12},
            "events": ["checks", "review"],
            "created_at": 0,
            "expires_at": expires_at,
        }))
    }

    #[test]
    fn the_pause_says_the_number_of_exchanges_in_words() {
        assert_eq!(flottille_core::subscription::EXCHANGES, 50);
        assert!(PAUSED.contains("fifty times"), "{PAUSED}");
    }

    #[test]
    fn a_repository_that_is_the_project_folder_is_named_by_the_project() {
        assert_eq!(row(0).pull, "#12 of app");
    }

    #[test]
    fn a_wake_is_named_by_its_why_and_says_when_it_is_due() {
        let wake = SubscriptionRow::of(&json!({
            "id": "sub-2", "agent": "a1", "source": "timer",
            "target": {"why": "the deploy of api"}, "events": ["wake"],
            "created_at": 0, "expires_at": 20 * 60_000,
        }));
        assert!(wake.wake);
        assert_eq!(wake.pull, "Wake: the deploy of api");
        assert_eq!(wake.times(0), format!("at {}", clock(20 * 60_000)));
        assert!(!row(0).wake);
    }

    #[test]
    fn a_ticket_is_named_by_its_reference_and_its_repository_when_github() {
        let ticket = |repository: &str, key: &str| {
            SubscriptionRow::of(&json!({
                "id": "sub-3", "agent": "a1", "source": "tickets",
                "target": {"project": "app", "repository": repository, "key": key},
                "events": ["commented"], "created_at": 0, "expires_at": 60_000,
            }))
            .pull
        };
        assert_eq!(ticket("api", "5"), "Ticket #5 of api");
        assert_eq!(ticket(".", "5"), "Ticket #5 of app");
        assert_eq!(ticket("", "ABC-1"), "Ticket ABC-1");
    }

    #[test]
    fn a_following_is_named_by_the_session_and_has_no_end() {
        let following = |paused: bool| {
            SubscriptionRow::of(&json!({
                "id": "sub-4", "agent": "a1", "source": "session",
                "target": {"session": "a2", "title": "Fix login"}, "events": ["turn-ended"],
                "created_at": 0, "expires_at": 5 * 60_000, "paused": paused,
            }))
        };
        assert!(following(false).following && !following(false).paused);
        assert!(following(true).paused);
        assert_eq!(following(false).pull, "Following Fix login");
        // Its source says it, not its time: a following never expires.
        let times = following(false).times(0);
        assert!(
            times.starts_with("since") && !times.contains("expires"),
            "{times}"
        );
        assert!(!row(5 * 60_000).following);
    }

    #[test]
    fn a_following_says_once_what_its_session_waits_for_you() {
        let following = |waits: Value| {
            SubscriptionRow::of(&json!({
                "id": "sub-6", "agent": "a1", "source": "session",
                "target": {"session": "a2", "title": "Staging"}, "events": ["asked"],
                "created_at": 0, "expires_at": 5 * 60_000, "waits": waits,
            }))
        };
        assert_eq!(following(json!([])).waits_said(), None);
        assert_eq!(
            following(json!([
                {"kind": "vault", "number": 345, "what": "a vault entry asked: staging-login: to sign in"},
                {"kind": "call", "number": 31, "what": "a call held for approval: fs_read: .env"}
            ]))
            .waits_said()
            .unwrap(),
            "Waits for you: request #345, a vault entry asked: staging-login: to sign in; \
             request #31, a call held for approval: fs_read: .env"
        );
    }

    #[test]
    fn a_followed_run_is_named_by_its_number_and_repository_and_has_no_end() {
        let run = |forge: &str| {
            SubscriptionRow::of(&json!({
                "id": "sub-5", "agent": "a1", "source": "run",
                "target": {"project": "app", "repository": "api", "forge": forge, "run": 43,
                    "pipeline": "custom: nightly", "branch": "app/login"},
                "events": ["ended"], "created_at": 0, "expires_at": u64::MAX,
            }))
        };
        assert_eq!(run("bitbucket").pull, "Run #43 of api");
        assert_eq!(run("github").pull, "Run 43 of api");
        assert!(run("bitbucket").following && !run("bitbucket").wake);
        let times = run("bitbucket").times(0);
        assert!(
            times.starts_with("since") && !times.contains("expires"),
            "{times}"
        );
    }

    #[test]
    fn a_subscription_without_a_deadline_says_until_merged_or_closed() {
        let lasting = row(i64::MAX as u64);
        assert_eq!(lasting.until, Some("until merged or closed"));
        let times = lasting.times(0);
        assert!(
            times.starts_with("since") && times.ends_with(" · until merged or closed"),
            "{times}"
        );
        let ticket = SubscriptionRow::of(&json!({
            "id": "sub-6", "agent": "a1", "source": "tickets",
            "target": {"project": "app", "repository": "", "key": "ABC-1"},
            "events": ["commented"], "created_at": 0, "expires_at": i64::MAX as u64,
        }));
        assert!(ticket.times(0).ends_with(" · until closed"));
        // A deadline the agent gave is said as before.
        assert_eq!(row(30 * 60_000).until, None);
        assert!(row(30 * 60_000).times(0).ends_with("expires in 30 min"));
    }

    #[test]
    fn the_time_left_is_said_in_minutes_then_in_hours() {
        assert!(row(30 * 60_000).times(0).ends_with("expires in 30 min"));
        assert!(row(29 * 60_000 + 1).times(0).ends_with("expires in 30 min"));
        assert!(row(3 * 3_600_000).times(0).ends_with("expires in 3 h"));
        assert!(row(0).times(5).ends_with("expires in 0 min"));
    }
}
