//! The services in the page of the settings (#2704): one line each, which says in plain words where
//! it stands and has the one thing to do beside it; what stops it, as its server said it, waits
//! under "Details".
//!
//! What moves: the services unfold with their switch, a line as it comes and goes; its words fade to
//! the next ones, and the one thing to do and the details unfold under it or come in beside it.

use gpui_design_system::{
    Block, Button, Card, Disclosure, EmptyLine, Icon, Item, SettingRow, Switch, enter, icon, look,
    palette, presence, space,
};
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Role, SharedString, StatefulInteractiveElement as _, Styled,
    TestSupportExt as _, div,
};

use super::{ConnectionsSection, NAME, Server};
use crate::a11y::Told as _;
use crate::commands::problem_line;
use crate::design::{self, Scale as _, radius, step};
use crate::extensions::Registry;
use crate::glyphs;
use crate::sentences::{say, say_count};

fn id(part: &str, of: &str) -> ElementId {
    ElementId::Name(format!("connection-{part}-{of}").into())
}

/// A card of the settings under its title and a sentence.
pub(crate) fn titled(
    key: &str,
    title: &'static str,
    sentence: Option<&'static str>,
    card: Card,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let part = |part: &str| ElementId::Name(format!("{key}-{part}").into());
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(step::SNUG)
        .child(
            div()
                .px(space::LG)
                .flex()
                .flex_col()
                .gap(step::HAIR)
                .child(
                    div()
                        .id(part("title"))
                        .role(Role::Heading)
                        .aria_label(title)
                        .aria_level(2)
                        .text_heading()
                        .text_color(p.text)
                        .child(title)
                        .test_support(),
                )
                .children(sentence.map(|said| {
                    div()
                        .id(part("sentence"))
                        .reads(said)
                        .text_detail()
                        .text_color(p.mute)
                        .child(said)
                        .test_support()
                })),
        )
        .child(card)
        .into_any_element()
}

/// The rule between two lines of a card: it starts and ends with what they say.
pub(crate) fn rule(cx: &App) -> Div {
    div()
        .flex_none()
        .mx(step::WIDE)
        .h(look().border)
        .bg(palette(cx).line)
}

/// The logo of the service `name`, when its name says whose it is and Flottille has it; else the
/// plug. Its address is not read: any host may have a known name in its own.
fn picture(name: &str) -> Icon {
    let name = name.to_lowercase();
    let mut words = name.split(|c: char| !c.is_ascii_alphanumeric());
    let logo = words.find_map(|word| match word {
        "github" => Some(glyphs::GITHUB),
        "gitlab" => Some(glyphs::GITLAB),
        "jira" => Some(glyphs::JIRA),
        "bitbucket" => Some(glyphs::BITBUCKET),
        word => crate::brands::mark(word),
    });
    logo.unwrap_or(glyphs::PLUG)
}

/// The one thing a service waits for, when something stops it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Waits {
    /// It changed, or was never accepted: what it may do is looked at.
    Look,
    SignIn,
    /// It does not answer.
    Again,
    /// Its address cannot be used.
    Address,
}

/// Where a service stands, and what it waits for.
fn standing(server: &Server) -> (String, Option<Waits>) {
    let said = |said: &'static str, waits| (said.to_owned(), waits);
    if server.state == "off" {
        return said(say!("common.is_off"), None);
    }
    if server.url_fault.is_some() {
        return said(
            say!("settings.subjects.connections.service.address"),
            Some(Waits::Address),
        );
    }
    if server.cut_off.is_some() {
        return said(
            say!("settings.subjects.connections.service.changed"),
            Some(Waits::Look),
        );
    }
    if server.signed_out.is_some() {
        return said(
            say!("settings.subjects.connections.service.signed_out"),
            Some(Waits::SignIn),
        );
    }
    if let Some(failing) = &server.failing {
        return match flottille_core::vault::asks_sign_in(failing) {
            true => said(
                say!("settings.subjects.connections.service.signed_out"),
                Some(Waits::SignIn),
            ),
            false => said(
                say!("settings.subjects.connections.service.silent"),
                Some(Waits::Again),
            ),
        };
    }
    if !server.is_on() {
        return match server.version {
            Some(_) => said(
                say!("settings.subjects.connections.service.changed"),
                Some(Waits::Look),
            ),
            None => said(
                say!("settings.subjects.connections.service.first"),
                Some(Waits::Look),
            ),
        };
    }
    let set = |to: fn(&str) -> bool| {
        let actions = server.actions.iter();
        actions.filter(|(_, setting)| to(setting)).count() as u64
    };
    let (on, asks) = (
        set(|setting| setting != "off"),
        set(|setting| setting == "asked"),
    );
    let actions = match asks {
        0 => say_count!("settings.subjects.connections.service.actions", on),
        1 => say_count!("settings.subjects.connections.service.actions_one_asks", on),
        _ => say!(
            "settings.subjects.connections.service.actions_asking",
            count = on,
            asks = asks
        ),
    };
    (actions, None)
}

impl ConnectionsSection {
    /// How many services wait for the user: they changed, or no longer answer.
    pub(crate) fn waiting(&self) -> u64 {
        let listed = self.listed.iter().flatten();
        let waiting = listed.filter(|server| standing(server).1.is_some());
        waiting.count() as u64
    }

    /// Whether the services are used, once the daemon said it.
    pub(crate) fn is_used(&self, cx: &App) -> Option<bool> {
        let shell = self.shell.upgrade()?;
        let registry = shell.read(cx).extensions().read(cx);
        registry.is_known().then(|| registry.switch_on(NAME, None))
    }

    /// Its page's switch is the registry's: drawn again as that changes.
    pub(crate) fn follow(&mut self, registry: &Entity<Registry>, cx: &mut Context<Self>) {
        self.registry = Some(cx.observe(registry, |_, _, cx| cx.notify()));
    }

    /// The card of the services, for the page of the settings.
    pub(super) fn services(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let used = self.is_used(cx).unwrap_or_default();
        let shell = self.shell.clone();
        let switch = Switch::new(
            "connections-switch",
            used,
            say!("settings.subjects.connections.use"),
        )
        .unlabelled()
        .on_click(move |_, _, cx| {
            let registry = shell.read_with(cx, |shell, _| shell.extensions().clone());
            if let Ok(registry) = registry {
                registry.update(cx, |registry, cx| registry.flip(NAME, None, cx));
            }
        });
        let used_row =
            SettingRow::new("connections-use", say!("settings.subjects.connections.use"))
                .control(switch);

        if let Some(listed) = self.listed.clone() {
            let (now, reduce) = (cx.background_executor().now(), cx.reduce_motion());
            self.rows
                .sync(listed.into_iter().map(|s| (s.name.clone(), s)), now, reduce);
        }
        let drawn: Vec<_> = self
            .rows
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        // One orange button at a time: the others wait for their turn.
        let first = drawn
            .iter()
            .find(|(_, _, server)| standing(server).1 == Some(Waits::Look))
            .map(|(name, ..)| name.clone());
        let mut list = div().flex().flex_col();
        for (name, placement, server) in drawn {
            let row = self.service(&server, first.as_ref() == Some(&name), cx);
            let row = div().flex().flex_col().child(rule(cx)).child(row);
            list = list.child(Item::new(id("item", &name), placement, row));
        }
        let add = || {
            Button::secondary("new-connection", say!("settings.subjects.connections.new"))
                .leading(Icon::Plus)
                .on_click(cx.listener(|this, _, window, cx| this.add(window, cx)))
        };
        let empty = self.listed.as_ref().is_some_and(Vec::is_empty);
        let known = self.listed.is_some();
        // The button of the empty line is the same one, elsewhere: one of the two is there.
        let end = match empty {
            true => {
                let none = EmptyLine::new(
                    "no-connection",
                    glyphs::PLUG,
                    say!("settings.subjects.connections.none"),
                )
                .in_card()
                .action(add());
                let end = div().flex().flex_col().child(rule(cx)).child(none);
                end.into_any_element()
            }
            false => div()
                .px(step::WIDE)
                .py(space::SM)
                .flex()
                .child(add())
                .into_any_element(),
        };
        let problem = problem_line("connection-problem", self.problem.clone(), space::SM, cx);
        // One block: the lines part themselves, from where their words start.
        let card = Card::new().id("connections").block(
            Block::new()
                .child(used_row)
                .child(problem)
                .child(presence(
                    "connection-list-block",
                    used && !self.rows.is_empty(),
                    list,
                ))
                .child(presence("connection-add-block", used && known, end)),
        );
        div()
            .child(titled(
                "connection-services",
                say!("settings.subjects.connections.services"),
                Some(say!("settings.subjects.connections.services_line")),
                card,
                cx,
            ))
            .child(self.confirm(cx))
            .into_any_element()
    }

    /// The line of a service: `main` when what it waits for has the page's orange button.
    fn service(&mut self, server: &Server, main: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let name = server.name.clone();
        let menu = self.menu(server, cx);
        let signing = self.signing.contains(&name);
        let (said, waits) = standing(server);
        let said = match signing {
            true => say!("settings.subjects.connections.service.signing_in").to_owned(),
            false => said,
        };
        let of = name.clone();
        let button = waits.map(|waits| {
            let label = match waits {
                Waits::Look => say!("settings.subjects.connections.look"),
                Waits::SignIn => say!("settings.subjects.connections.sign_in"),
                Waits::Again => say!("settings.subjects.connections.again"),
                Waits::Address => say!("settings.subjects.connections.change_address"),
            };
            let button = match main {
                true => Button::primary(id("waits", &of), label),
                false => Button::secondary(id("waits", &of), label),
            };
            let button = button.disabled(signing).on_click(cx.listener(
                move |this, _, window, cx| match waits {
                    Waits::Look | Waits::Again => this.open_review(&of, cx),
                    Waits::SignIn => this.sign_in(&of, cx),
                    Waits::Address => this.edit(&of, window, cx),
                },
            ));
            enter(id("waits-enter", &name), 0, button)
        });
        let of = name.clone();
        // What it was asked to become, until the daemon says it is.
        let on = self.switching.get(&name).copied();
        let switch = Switch::new(
            id("switch", &name),
            on.unwrap_or(server.enabled),
            name.clone(),
        )
        .unlabelled()
        .disabled(on.is_some())
        .on_click(cx.listener(move |this, _, _, cx| this.switch(&of, cx)));
        let mut row = SettingRow::new(id("row", &name), name.clone())
            .leading(
                div()
                    .size(design::SERVICE)
                    .rounded(radius::CONTROL)
                    .bg(p.text.opacity(0.18))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        icon(picture(&name))
                            .size(design::SERVICE_PICTURE)
                            .text_color(p.text),
                    ),
            )
            .line(said);
        if let Some(button) = button {
            row = row.control(button);
        }
        let row = row.control(menu).control(switch);
        let why = server.failing.clone().filter(|_| waits.is_some());
        let open = self.explained.contains(&name);
        let of = name.clone();
        let details = Disclosure::new(
            id("details", &name),
            say!("settings.subjects.connections.details"),
            open,
        )
        .body(
            div()
                .id(id("why", &name))
                .reads(SharedString::from(why.clone().unwrap_or_default()))
                .text_detail()
                .text_color(p.mute)
                .child(SharedString::from(why.clone().unwrap_or_default()))
                .test_support(),
        )
        .on_toggle(cx.processor(move |this, open, _, cx| {
            match open {
                true => this.explained.insert(of.clone()),
                false => this.explained.remove(&of),
            };
            cx.notify();
        }));
        div()
            .flex()
            .flex_col()
            .child(row)
            .child(
                div()
                    // Under the words of its line, past its picture.
                    .pl(design::SERVICE + step::WIDE + space::MD)
                    .pr(step::WIDE)
                    .flex()
                    .flex_col()
                    .child(self.under(server, cx))
                    .child(presence(
                        id("details-block", &name),
                        why.is_some(),
                        // Its chevron is before its name, which stands under the service's.
                        div().ml(-space::LG).pb(space::SM).child(details),
                    )),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn server(state: &str, more: Value) -> Server {
        let mut said = json!({"name": "almanac", "about": "Notes.", "state": state,
            "server": {"version": "1.0.0"}, "actions": [
                {"name": "search", "setting": "passes"}, {"name": "write", "setting": "asked"},
                {"name": "purge", "setting": "off"}]});
        for (key, value) in more.as_object().unwrap() {
            said[key] = value.clone();
        }
        Server::of(&said)
    }

    #[test]
    fn a_service_says_where_it_stands_and_the_one_thing_to_do() {
        for (server, said, waits) in [
            (
                server("ready", json!({})),
                "2 actions, 1 asks you first",
                None,
            ),
            (server("off", json!({"failing": "gone"})), "Off", None),
            (
                server("cut off", json!({"cut_off": "the action link is new"})),
                "Paused: what it offers changed",
                Some(Waits::Look),
            ),
            (
                server("awaiting review", json!({"server": null})),
                "Waits for your yes before it is used",
                Some(Waits::Look),
            ),
            (
                server("ready", json!({"failing": "No such file or directory"})),
                "It does not answer",
                Some(Waits::Again),
            ),
            (
                server("signed out", json!({"signed_out": "refused"})),
                "Signed out",
                Some(Waits::SignIn),
            ),
            (
                server(
                    "ready",
                    json!({"url_fault": "url: a secret in it", "failing": "url"}),
                ),
                "Its address cannot be used",
                Some(Waits::Address),
            ),
        ] {
            assert_eq!(standing(&server), (said.to_owned(), waits), "{server:?}");
        }
        let asks = |settings: &[&str]| {
            let actions: Vec<Value> = settings
                .iter()
                .map(|setting| json!({"name": "one", "setting": setting}))
                .collect();
            standing(&server("ready", json!({"actions": actions}))).0
        };
        assert_eq!(asks(&["asked"]), "1 action, which asks you first");
        assert_eq!(
            asks(&["asked", "asked", "passes"]),
            "3 actions, 2 ask you first"
        );
    }

    #[test]
    fn a_service_has_its_logo_when_its_name_says_it() {
        assert_eq!(picture("github"), glyphs::GITHUB);
        assert_eq!(picture("work_Jira"), glyphs::JIRA);
        assert_eq!(picture("notes"), glyphs::PLUG);
        assert_eq!(picture("nogithubhere"), glyphs::PLUG);
    }
}
