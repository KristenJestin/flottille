//! The form of a service in the page of the settings (#2704): its name, what it is for and where it
//! is; all that only someone who knows its server can fill is under "Details", with the rows of
//! the dialog of before.
//!
//! What moves: the address or the command unfolds under the choice, the details with their line.

use gpui_design_system::{Button, Disclosure, Field, Modal, RadioChoices, presence, space};
use gpui_kit::base::input::Input;
use gpui_kit::{
    App, Entity, InteractiveElement, ParentElement, SharedString, Styled, TestSupportExt as _,
    Window, div, px,
};

use super::{ConnectionsSection, FORM_MODAL, Reach, drives_a_browser};
use crate::commands::{boxed, boxed_short, problem_line, spaced};
use crate::sentences::say;

pub(super) fn dialog(
    this: &Entity<ConnectionsSection>,
    window: &mut Window,
    cx: &mut App,
) -> Modal {
    let s = this.read(cx);
    let title = match s.form.on() {
        Some(Some(name)) => say!("settings.subjects.connections.form.change", name = name),
        _ => say!("settings.subjects.connections.form.title").to_owned(),
    };
    // One that answers a request says so, and what Save and Cancel do to it.
    let sentence = match s.request {
        Some(number) => say!(
            "settings.subjects.connections.form.request",
            number = number
        ),
        None => say!("settings.subjects.connections.form.sentence").to_owned(),
    };
    let open = s.form.is_open();
    let closed = this.downgrade();
    let modal = crate::dialogs::modal_of(FORM_MODAL, title, open, this, cx)
        .wide()
        .on_close(move |_, cx| {
            closed.update(cx, |this, cx| this.close(cx)).ok();
        });
    let s = this.read(cx);
    let (Some(original), Some(fields)) = (s.form.on().cloned(), s.fields.clone()) else {
        return modal;
    };
    let more = s.form_more(this, &original, &fields, window, cx);
    // The name of one that is there never changes: the title says it.
    let name = original.is_none().then(|| {
        Field::new(
            "connection-name-field",
            say!("settings.subjects.connections.form.name"),
            boxed_short("connection-name", Input::new(&fields.name), cx),
        )
        .hint(say!("settings.subjects.connections.form.name_hint"))
    });
    let about = Field::new(
        "connection-about-field",
        say!("settings.subjects.connections.form.about"),
        boxed("connection-about", Input::new(&fields.about), cx),
    )
    .hint(say!("settings.subjects.connections.form.about_hint"));
    let is_url = s.reach == Reach::Url;
    let reach = {
        let this = this.downgrade();
        RadioChoices::new(
            "connection-reach",
            say!("settings.subjects.connections.form.where"),
        )
        .choice(
            "url",
            say!("settings.subjects.connections.form.online"),
            say!("settings.subjects.connections.form.online_line"),
        )
        .choice(
            "command",
            say!("settings.subjects.connections.form.program"),
            say!("settings.subjects.connections.form.program_line"),
        )
        .chosen(if is_url { 0 } else { 1 })
        .on_choose(move |at, _, cx| {
            this.update(cx, |this, cx| {
                this.reach = match at {
                    0 => Reach::Url,
                    _ => Reach::Command,
                };
                this.form_error = None;
                cx.notify();
            })
            .ok();
        })
    };
    let fault = s
        .url_fault
        .clone()
        .filter(|_| fields.url.read(cx).value().trim().is_empty())
        .map(|fault| {
            let why = fault
                .strip_prefix("url:")
                .unwrap_or(&fault)
                .trim()
                .to_owned();
            SharedString::from(say!(
                "settings.subjects.connections.form.address_fault",
                why = why
            ))
        });
    let url = Field::new(
        "connection-url-field",
        say!("settings.subjects.connections.form.address"),
        boxed("connection-url", Input::new(&fields.url), cx),
    )
    .hint(say!("settings.subjects.connections.form.address_hint"))
    .error(fault);
    let command = Field::new(
        "connection-command-field",
        say!("settings.subjects.connections.form.command"),
        boxed("connection-command", Input::new(&fields.command), cx),
    )
    .hint(say!("settings.subjects.connections.form.command_hint"));
    let browser = !is_url && drives_a_browser(&fields.command.read(cx).value());
    let details = {
        let this = this.downgrade();
        Disclosure::new(
            "connection-form-details",
            say!("settings.subjects.connections.details"),
            s.form_details,
        )
        .summary(say!("settings.subjects.connections.form.details"))
        .body(
            div()
                .flex()
                .flex_col()
                .child(
                    presence("connection-variables-block", !is_url, more.variables)
                        .space(space::MD),
                )
                .child(presence("connection-secrets-block", is_url, more.secrets).space(space::MD))
                .child(
                    presence("connection-idle-minutes-block", browser, more.idle_minutes)
                        .space(space::LG),
                )
                .child(
                    presence("connection-client-id-block", is_url, more.client_id).space(space::LG),
                )
                .child(spaced(space::LG, more.limits)),
        )
        .on_toggle(move |open, _, cx| {
            this.update(cx, |this, cx| {
                this.form_details = open;
                cx.notify();
            })
            .ok();
        })
    };
    let body = div()
        .id("connection-form")
        .flex()
        .flex_col()
        .children(name.map(|name| div().pb(space::LG).child(name)))
        .child(about)
        .child(spaced(
            space::LG,
            Field::new(
                "connection-reach-field",
                say!("settings.subjects.connections.form.where"),
                reach,
            ),
        ))
        .child(presence("connection-url-block", is_url, url).space(space::LG))
        .child(presence("connection-command-block", !is_url, command).space(space::LG))
        .child(spaced(space::LG, details))
        .test_support();
    let error = problem_line("connection-error", s.form_error.clone(), px(0.), cx);
    let waiting = s.form.is_waiting();
    let label = match (waiting, original.is_some()) {
        (true, true) => say!("settings.subjects.connections.form.saving"),
        (true, false) => say!("settings.subjects.connections.form.adding"),
        (false, true) => say!("common.save"),
        (false, false) => say!("settings.subjects.connections.add"),
    };
    modal.sentence(sentence).child(body).kept(error).action(
        Button::primary("save-connection", label)
            .disabled(waiting)
            .on_click(window.listener_for(this, |this, _, _, cx| this.save(cx))),
    )
}
