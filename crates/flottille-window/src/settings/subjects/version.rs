//! Version: the version of this computer, those it gets, and what to do when something is wrong.
//! The version is this window's machine's, whichever one is chosen; what is checked, the log and
//! the timings are the chosen one's.
//!
//! What moves: the name of the card and its sentence fade to the next ones; what an update brings
//! (its download, its restart), a refusal, what was found and the details unfold and fold away.

use gpui_design_system::{
    Button, Icon, Switch, changing, icon, palette, presence, presence_of, space,
};
use gpui_kit::{
    AnyElement, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, Subscription, TestSupportExt as _, WeakEntity, Window, div, px,
};

use super::groups;
use crate::a11y::Told as _;
use crate::check::{CheckSection, Found};
use crate::design::{Scale as _, step};
use crate::sentences::{say, say_count};
use crate::settings::SettingsPage;
use crate::settings::card::{SettingsCard, folded, line, part, setting};
use crate::settings::subject::{Line, Subject, place};
use crate::version::{Shown, VersionSection};

pub static SUBJECT: Subject<SettingsPage> = Subject::new(
    "version",
    groups::flottille,
    Icon::Clock,
    || say!("settings.subjects.version.title"),
    LINES,
)
.shown(|page, cx| !page.is_of_all(cx))
.draw(draw);

const LINES: &[Line<SettingsPage>] = &[
    Line::new("version", || say!("settings.subjects.version.channel"))
        .also(|| say!("settings.subjects.version.words.channel")),
    Line::new("version", || say!("settings.subjects.version.updates"))
        .also(|| say!("settings.subjects.version.words.updates")),
    Line::new("version", || say!("settings.subjects.version.install"))
        .also(|| say!("settings.subjects.version.words.install")),
    Line::new("version", || say!("settings.subjects.version.build"))
        .also(|| say!("settings.subjects.version.words.changed"))
        .unfold(|page, cx| {
            page.version.update(cx, |section, cx| {
                section.details = true;
                cx.notify();
            })
        }),
    Line::new("check", || say!("settings.subjects.version.check"))
        .also(|| say!("settings.subjects.version.words.check")),
    Line::new("developer", || say!("settings.subjects.version.working"))
        .also(|| say!("settings.subjects.version.words.working"))
        .unfold(unfold_working),
    Line::new("developer", || say!("settings.subjects.version.log"))
        .also(|| say!("settings.subjects.version.words.log"))
        .unfold(unfold_working),
    Line::new("developer", || say!("settings.subjects.version.timings"))
        .also(|| say!("settings.subjects.version.words.timings"))
        .unfold(unfold_working),
    Line::new("developer", || say!("settings.subjects.version.export"))
        .also(|| say!("settings.subjects.version.words.export"))
        .unfold(unfold_working),
];

fn unfold_working(page: &mut SettingsPage, cx: &mut Context<SettingsPage>) {
    page.version.update(cx, |section, cx| {
        section.working_on_it = true;
        cx.notify();
    });
}

/// The page is drawn again as what it says of the version and of the checks changes.
struct Follows {
    _version: Subscription,
    _check: Subscription,
}

fn draw(
    page: &mut SettingsPage,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> Vec<AnyElement> {
    let (this, version, check) = (cx.weak_entity(), page.version.clone(), page.check.clone());
    window.use_keyed_state("settings-version-follows", cx, |_, cx| {
        let again = |this: WeakEntity<SettingsPage>| {
            move |cx: &mut gpui_kit::App| {
                this.update(cx, |_, cx| cx.notify()).ok();
            }
        };
        let (on_version, on_check) = (again(this.clone()), again(this));
        Follows {
            _version: cx.observe(&version, move |_, _, cx| on_version(cx)),
            _check: cx.observe(&check, move |_, _, cx| on_check(cx)),
        }
    });
    vec![
        place("version", version_card(page, window, cx)).into_any_element(),
        wrong_card(page, window, cx),
    ]
}

/// The version one has, or the one that is there to take.
fn version_card(
    page: &SettingsPage,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> AnyElement {
    let p = palette(cx);
    let entity = page.version.clone();
    let section = entity.read(cx);
    let open = section.details;
    let build = section.shown().map(Shown::build_line).unwrap_or_default();
    let failed = section.shown().and_then(|shown| shown.failed.clone());
    let details = details(&entity, (build, failed), open, window, cx);
    let section = entity.read(cx);
    let known = section.shown().is_some();
    let shown = section.shown().cloned().unwrap_or_default();
    let busy = section.is_asking() || shown.downloading.is_some();
    let asking = section.is_asking() || !known;
    let to = entity.downgrade();
    let does = move |act: fn(&mut VersionSection, &mut Window, &mut Context<VersionSection>)| {
        let to = to.clone();
        move |window: &mut Window, cx: &mut gpui_kit::App| {
            to.update(cx, |section, cx| act(section, window, cx)).ok();
        }
    };
    let title = match (&shown.staged, &shown.latest) {
        _ if !known => say!("settings.subjects.version.title").to_owned(),
        (Some(staged), _) => say!("settings.subjects.version.ready", version = staged),
        (None, Some(latest)) => say!("settings.subjects.version.out", version = latest),
        (None, None) => say!(
            "settings.subjects.version.flottille",
            version = shown.version
        ),
    };
    let act = does(match (&shown.staged, &shown.latest) {
        (Some(_), _) => |section, _, cx| section.restart(cx),
        (None, Some(_)) => |section, _, cx| section.download(cx),
        (None, None) => |section, _, cx| section.check_now(cx),
    });
    let button = match (&shown.staged, &shown.latest) {
        (Some(_), _) => Button::primary(
            "version-restart-button",
            say!("settings.subjects.version.restart"),
        ),
        (None, Some(_)) => Button::primary(
            "version-download",
            say!("settings.subjects.version.download"),
        ),
        (None, None) => {
            Button::secondary("version-check-now", say!("settings.subjects.version.look"))
                .disabled(shown.checking)
        }
    };
    let button = match busy || shown.checking || !known {
        true => button.disabled(true),
        false => button.on_click(move |_, window, cx| act(window, cx)),
    };
    // One refusal at a time, the most recent cause first. Why it could not look is in the details.
    let wrong = (shown.refused.clone()).or(shown.download_failed.clone());
    let wrong = presence_of(
        "version-message-line",
        wrong.map(SharedString::from),
        move |why| {
            div()
                .px(space::LG)
                .pb(space::MD)
                .child(
                    div()
                        .id("version-message")
                        .reads(why.clone())
                        .text_detail()
                        .text_color(p.fail)
                        .child(why)
                        .test_support(),
                )
                .into_any_element()
        },
    );
    let stops = match shown.stops.len() as u64 {
        0 => say!("settings.subjects.version.stops.none").to_owned(),
        n => say_count!("settings.subjects.version.stops.some", n),
    };
    let stops = SharedString::from(stops);
    let stops = line().child(
        div()
            .id("version-stops")
            .reads(stops.clone())
            .text_interface()
            .text_color(p.mute)
            .child(stops)
            .test_support(),
    );
    let idle = does(|section, _, cx| section.restart_when_idle(cx));
    // Asked, it is not taken back: the daemon restarts once nothing runs, or now.
    let idle = Switch::new(
        "version-restart-idle-switch",
        shown.when_idle,
        say!("settings.subjects.version.when_idle"),
    )
    .unlabelled()
    .disabled(busy || shown.when_idle)
    .on_click(move |_, window, cx| idle(window, cx));
    let looks = shown.automatically || shown.install;
    let look = does(match looks {
        true => |section, _, cx| section.set_check("never", cx),
        false => |section, _, cx| section.set_check("automatically", cx),
    });
    let look = Switch::new(
        "version-check",
        looks && known,
        say!("settings.subjects.version.updates"),
    )
    .unlabelled()
    .disabled(asking)
    .on_click(move |_, window, cx| look(window, cx));
    let install = does(match shown.install {
        true => |section, _, cx| section.set_check("automatically", cx),
        false => |section, _, cx| section.set_check("install", cx),
    });
    let install = Switch::new(
        "version-install",
        shown.install,
        say!("settings.subjects.version.install"),
    )
    .unlabelled()
    .disabled(asking)
    .on_click(move |_, window, cx| install(window, cx));
    let news = does(|section, window, cx| section.open_whats_new(window, cx));
    let news = Button::quiet(
        "version-whats-new-open",
        say!("settings.subjects.version.read"),
    )
    .on_click(move |_, window, cx| news(window, cx));
    let channel = VersionSection::channel_control(entity.downgrade(), &shown, asking);
    let channel_line = match shown.choice() {
        Some(_) => say!("settings.subjects.version.channel_line").to_owned(),
        None => say!(
            "settings.subjects.version.channel_other",
            channel = shown.channel_line()
        ),
    };
    let row = |id: &str, name: &'static str, hint: Option<SharedString>, control: AnyElement| {
        setting(id, name, hint, control, cx)
    };
    let card = SettingsCard::new("version")
        .title(title)
        .sentence(state_line(&shown, known))
        .trailing(button)
        .under(wrong)
        .line_while("version-stops-line", shown.staged.is_some(), stops)
        .line_while(
            "version-idle-line",
            shown.staged.is_some(),
            row(
                "version-idle",
                say!("settings.subjects.version.when_idle"),
                None,
                idle.into_any_element(),
            ),
        )
        .line_while(
            "version-download-line",
            shown.downloading.is_some() || section.finishing(),
            download(section, does(|section, _, cx| section.cancel_download(cx))),
        )
        .line(row(
            "version-channel-line",
            say!("settings.subjects.version.channel"),
            known.then(|| channel_line.into()),
            channel,
        ))
        .line(row(
            "version-updates",
            say!("settings.subjects.version.updates"),
            None,
            look.into_any_element(),
        ))
        .line_while(
            "version-install-line",
            looks && known,
            row(
                "version-installs",
                say!("settings.subjects.version.install"),
                Some(say!("settings.subjects.version.install_line").into()),
                install.into_any_element(),
            ),
        )
        .line_while(
            "version-whats-new-line",
            section.whats_new().is_some(),
            setting(
                "version-whats-new",
                say!("settings.subjects.version.changed", version = shown.version),
                None,
                news,
                cx,
            ),
        )
        .line(details);
    if page.of.is_some() {
        return card.into_any_element();
    }
    // Whether it looks for updates may be what every machine does.
    crate::all_settings::around(
        &page.all_settings,
        "version",
        page.has_hub(cx),
        None,
        card.into_any_element(),
        cx,
    )
}

/// The sentence under the version: what one has while another is there, else how it stands.
fn state_line(shown: &Shown, known: bool) -> String {
    if !known {
        return say!("settings.subjects.version.state.looking").to_owned();
    }
    if shown.when_idle {
        return say!("settings.subjects.version.state.waits").to_owned();
    }
    if shown.downloading.is_some() {
        return say!("settings.subjects.version.state.downloading").to_owned();
    }
    if shown.staged.is_some() || shown.latest.is_some() {
        return say!("settings.subjects.version.have", version = shown.version);
    }
    match (&shown.ahead_of, &shown.no_next) {
        _ if shown.checking => say!("settings.subjects.version.state.looking").to_owned(),
        _ if shown.failed.is_some() => {
            say!("settings.subjects.version.state.not_looked").to_owned()
        }
        (Some(_), _) => say!(
            "settings.subjects.version.state.ahead",
            channel = shown.channel
        ),
        (None, Some(_)) => say!("settings.subjects.version.state.no_next").to_owned(),
        (None, None) => say!("settings.subjects.version.state.up_to_date").to_owned(),
    }
}

/// A download under way: its bar, how much came, and Cancel.
fn download(
    section: &VersionSection,
    cancel: impl Fn(&mut Window, &mut gpui_kit::App) + 'static,
) -> gpui_kit::Div {
    let Some((bar, amount)) = section.download_bar("version-page-bar") else {
        return line();
    };
    let waits = section.is_asking() || section.finishing();
    line()
        .child(div().flex_1().min_w_0().child(bar))
        .child(
            div()
                .id("version-download-amount")
                .reads(amount.clone())
                .flex_none()
                .text_detail()
                .child(amount)
                .test_support(),
        )
        .child(
            Button::quiet(
                "version-download-cancel",
                say!("settings.subjects.version.cancel"),
            )
            .disabled(waits)
            .on_click(move |_, window, cx| cancel(window, cx)),
        )
}

/// This build, for a question or a report.
fn details(
    section: &Entity<VersionSection>,
    (build, failed): (String, Option<String>),
    open: bool,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> AnyElement {
    let p = palette(cx);
    let build = SharedString::from(build);
    let to = section.downgrade();
    let build = div()
        .flex()
        .gap(space::MD)
        .text_detail()
        .child(
            div()
                .flex_none()
                .text_color(p.mute)
                .child(say!("settings.subjects.version.build")),
        )
        .child(
            div()
                .id("version-build-text")
                .reads(build.clone())
                .min_w_0()
                .mono_code()
                .text_color(p.text)
                .child(build)
                .test_support(),
        );
    let failed = presence_of(
        "version-failed-block",
        failed.map(SharedString::from),
        move |why| {
            div()
                .id("version-failed")
                .reads(why.clone())
                .pt(space::SM)
                .text_detail()
                .text_color(p.mute)
                .child(why)
                .test_support()
                .into_any_element()
        },
    );
    let body = div().flex().flex_col().child(build).child(failed);
    folded(
        "version-details",
        say!("settings.subjects.version.details"),
        open,
        body,
        move |open, _, cx| {
            to.update(cx, |section, cx| {
                section.details = open;
                cx.notify();
            })
            .ok();
        },
        window,
        cx,
    )
}

/// What to do when something does not work: a check, and what who works on Flottille needs.
fn wrong_card(
    page: &mut SettingsPage,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> AnyElement {
    SettingsCard::new("something-wrong")
        .title(say!("settings.subjects.version.wrong"))
        .line(place("check", checks(page, cx)))
        .line(place("developer", working(page, window, cx)))
        .into_any_element()
}

/// The check, made when it is asked, and what it found under it.
fn checks(page: &SettingsPage, cx: &mut Context<SettingsPage>) -> AnyElement {
    let section = page.check.read(cx);
    let checking = section.is_checking();
    let found = section.found();
    let to = page.check.downgrade();
    let again = to.clone();
    let button = Button::secondary(
        "check-flottille-again",
        say!("settings.subjects.version.check_button"),
    )
    .disabled(checking)
    .on_click(move |_, _, cx| {
        again.update(cx, |check, cx| check.check_again(cx)).ok();
    });
    let some = found.is_some();
    let rows = (found.unwrap_or_default().into_iter()).map(|found| check_row(found, &to, cx));
    let rows: Vec<AnyElement> = rows.collect();
    div()
        .flex()
        .flex_col()
        .child(setting(
            "check-flottille",
            say!("settings.subjects.version.check"),
            Some(say!("settings.subjects.version.check_line").into()),
            button,
            cx,
        ))
        .child(presence(
            "check-flottille-found",
            some,
            div()
                .id("check-flottille-list")
                .flex()
                .flex_col()
                .gap(space::SM)
                .pb(space::MD)
                .children(rows)
                .test_support(),
        ))
        .into_any_element()
}

/// One thing checked: its mark, its name, what is wrong with it, and what mends it.
fn check_row(
    found: Found,
    to: &WeakEntity<CheckSection>,
    cx: &mut Context<SettingsPage>,
) -> AnyElement {
    let p = palette(cx);
    let id = format!("check-flottille-{}", found.id);
    let (glyph, ink) = match found.well {
        Some(true) => (Icon::Check, p.ok),
        Some(false) => (crate::glyphs::FAILED, p.fail),
        None => (crate::glyphs::RESTS, p.faint),
    };
    let state = match found.well {
        Some(true) => "well",
        Some(false) => "wrong",
        None => "off",
    };
    let mark = changing(part(&id, "mark-change"), state, move |_| {
        icon(glyph).size(px(16.)).text_color(ink).into_any_element()
    });
    let said = found.said.map(SharedString::from);
    let (said_id, to) = (part(&id, "said"), to.clone());
    let fix = found.turn_on.map(|name| {
        Button::quiet(part(&id, "fix"), say!("settings.check.turn_on")).on_click(move |_, _, cx| {
            to.update(cx, |check, cx| check.turn_on(&name, cx)).ok();
        })
    });
    div()
        .id(ElementId::Name(id.clone().into()))
        .flex()
        .items_start()
        .gap(step::SNUG)
        .child(div().flex_none().pt(step::HAIR).child(mark))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .id(part(&id, "name"))
                        .reads(found.name.clone())
                        .text_interface()
                        .text_color(p.mute)
                        .child(found.name)
                        .test_support(),
                )
                .child(presence_of(part(&id, "said-block"), said, move |said| {
                    div()
                        .id(said_id)
                        .reads(said.clone())
                        .text_detail()
                        .text_color(p.mute)
                        .child(said)
                        .test_support()
                        .into_any_element()
                })),
        )
        .children(fix.map(|fix| div().flex_none().child(fix)))
        .test_support()
        .into_any_element()
}

/// For who works on Flottille: the log, the timings, and what its sessions reported of it.
fn working(
    page: &mut SettingsPage,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> AnyElement {
    let p = palette(cx);
    let open = page.version.read(cx).working_on_it;
    let known = page.developer.is_some();
    let log = Switch::new(
        "developer-switch",
        page.developer_on(),
        say!("settings.subjects.version.log"),
    )
    .unlabelled()
    .disabled(!known || page.developer_pending.is_some())
    .on_click(cx.listener(|page, _, _, cx| page.flip_developer(cx)));
    let timings = Switch::new(
        "timings-switch",
        page.timings_on(),
        say!("settings.subjects.version.timings"),
    )
    .unlabelled()
    .disabled(!known || page.timings_pending.is_some())
    .on_click(cx.listener(|page, _, _, cx| page.flip_timings(cx)));
    let (list, count, unfiled) = page.findings_list(cx);
    let export = Button::secondary(
        "findings-export",
        say!("settings.subjects.version.export_button"),
    )
    .disabled(unfiled == 0 || page.exporting)
    .on_click(cx.listener(|page, _, _, cx| page.export_findings(cx)));
    let (file, summary) = (page.log_file(cx), page.timings_block(cx).into_any_element());
    let timed = page.timings_on();
    let rule = || div().border_t_1().border_color(p.line);
    let body = div()
        .flex()
        .flex_col()
        .child(setting(
            "developer-log",
            say!("settings.subjects.version.log"),
            Some(say!("settings.subjects.version.log_line").into()),
            log,
            cx,
        ))
        .child(file)
        .child(rule().child(setting(
            "developer-timings",
            say!("settings.subjects.version.timings"),
            Some(say!("settings.subjects.version.timings_line").into()),
            timings,
            cx,
        )))
        .child(presence(
            "timings-block",
            timed,
            div().pb(space::MD).child(summary),
        ))
        .child(rule().child(setting(
            "developer-findings",
            say!("settings.subjects.version.export"),
            Some(say!("settings.subjects.version.export_line").into()),
            export,
            cx,
        )))
        .child(presence(
            "findings-list-block",
            count > 0,
            div().pb(space::MD).child(list),
        ))
        .child(page.filing.clone());
    let to = page.version.downgrade();
    folded(
        "working-on-flottille",
        say!("settings.subjects.version.working"),
        open,
        body,
        move |open, _, cx| {
            to.update(cx, |section, cx| {
                section.working_on_it = open;
                cx.notify();
            })
            .ok();
        },
        window,
        cx,
    )
}
