//! The form of a service in the page of the settings (#2704, #2833), in the order one thinks of it:
//! its name, how it is reached, its address, what it is for, its key and who may use it. All that
//! only someone who knows its server can fill is under "Details", with the rows of the dialog of
//! before. Add is dim until there is enough to add.
//!
//! What moves: the address or the command unfolds under the choice, the variable of a program's key
//! under the key, the details with their line; Add fades as it can be pressed.

use gpui_design_system::{
    Button, Disclosure, Field, Modal, Palette, Segmented, Select, SelectOption, palette, presence,
    space,
};
use gpui_kit::base::input::{Input, InputState};
use gpui_kit::{
    App, Context, Entity, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt as _, Window, div, px,
};
use serde_json::{Value, json};

use super::{
    ConnectionsSection, FORM_MODAL, FormFields, KEY_HEADER, KEY_PREFIX, Reach, ServerSecret,
    VaultEntry, drives_a_browser,
};
use crate::choice_picture;
use crate::commands::{problem_line, spaced};
use crate::design::{self, Scale as _, radius};
use crate::sentences::say;

/// What each field is filled with for example: the name, what it is for, the command, the address.
pub(super) fn examples() -> [&'static str; 4] {
    [
        say!("settings.subjects.connections.form.name_example"),
        say!("settings.subjects.connections.form.about_example"),
        say!("settings.subjects.connections.form.command_example"),
        say!("settings.subjects.connections.form.address_example"),
    ]
}

/// A field of the form, in the face of the texts: nothing here is code.
fn typed(id: &'static str, input: &Entity<InputState>, p: &Palette) -> impl IntoElement + use<> {
    div()
        .id(id)
        .h(design::LARGE_FIELD)
        .px(space::MD)
        .rounded(radius::CARD)
        .bg(p.field)
        .border_1()
        .border_color(p.field_line)
        .flex()
        .items_center()
        .text_reading()
        .child(Input::new(input))
        .test_support()
}

/// The scheme and the host of an address, where its key goes.
fn origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    (!host.is_empty()).then(|| format!("{scheme}://{host}"))
}

/// The projects left out once the user chose `who` among `projects`, none of them being every one.
/// One that was left out and is not among them stays so.
fn except(was: &[String], projects: &[String], who: &[String]) -> Vec<String> {
    if who.is_empty() {
        return Vec::new();
    }
    let gone = was.iter().filter(|project| !projects.contains(project));
    let others = projects.iter().filter(|project| !who.contains(project));
    others.chain(gone).cloned().collect()
}

impl ConnectionsSection {
    /// The projects of the machine these connections are of, by the names it gives them: a hidden
    /// one too, which would be let in without a word.
    fn projects(&self, cx: &App) -> Vec<String> {
        let Some(shell) = self.shell.upgrade() else {
            return Vec::new();
        };
        let projects = &shell.read(cx).snapshot().projects;
        let here = |project: &crate::model::Project| {
            if project.homes.is_empty() {
                return Some(project.name.clone());
            }
            let home = project
                .homes
                .iter()
                .find(|home| match self.shell.machine() {
                    None => home.here,
                    Some(machine) => home.machine == machine,
                })?;
            Some(match home.project.is_empty() {
                true => project.name.clone(),
                false => home.project.clone(),
            })
        };
        projects.iter().filter_map(here).collect()
    }

    /// What the user chose of who may use it, as the daemon takes it. Nothing is said of a choice
    /// they did not touch, but for what an agent proposed of a service that is added.
    pub(super) fn left_out(&self, editing: bool, params: &mut Value, cx: &App) {
        let left = match &self.who {
            Some(who) => except(&self.except, &self.projects(cx), who),
            None if editing => return,
            None => self.except.clone(),
        };
        if editing || !left.is_empty() {
            params["except"] = json!(left);
        }
    }

    /// Whether there is enough to add it, or to save it.
    fn is_ready(&self, fields: &FormFields, cx: &App) -> bool {
        let given = |field: &Entity<InputState>| !field.read(cx).value().trim().is_empty();
        let reached = match self.reach {
            Reach::Url => &fields.url,
            Reach::Command => &fields.command,
        };
        given(&fields.name) && given(&fields.about) && given(reached)
    }

    /// The vault's entries its requests or its program are given, one for each line.
    fn keys(&self) -> Vec<Option<&String>> {
        match self.reach {
            Reach::Url => self
                .secrets
                .iter()
                .map(|line| line.entry.as_ref())
                .collect(),
            Reach::Command => self
                .variables
                .iter()
                .map(|line| line.entry.as_ref())
                .collect(),
        }
    }

    /// Gives it `entry` as its one key, or none: to an address as most services ask for one, to a
    /// program in the variable the user names.
    fn set_key(&mut self, entry: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        match (self.reach, entry) {
            (Reach::Url, None) => self.secrets.clear(),
            (Reach::Command, None) => self.variables.clear(),
            (Reach::Url, Some(entry)) => match self.secrets.first_mut() {
                Some(line) => line.entry = Some(entry),
                None => {
                    let secret = ServerSecret {
                        place: "header".into(),
                        name: KEY_HEADER.into(),
                        prefix: KEY_PREFIX.into(),
                        entry,
                    };
                    self.new_secret(Some(secret), window, cx);
                }
            },
            (Reach::Command, Some(entry)) => match self.variables.first_mut() {
                Some(line) => line.entry = Some(entry),
                None => self.new_variable(Some((String::new(), entry)), window, cx),
            },
        }
        self.form_error = None;
        cx.notify();
    }

    /// "A new key…": the vault's own form, over this one, which takes the key once it is saved.
    fn ask_new_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fields) = self.fields.clone() else {
            return;
        };
        let url = match self.reach {
            Reach::Url => origin(&fields.url.read(cx).value()),
            Reach::Command => None,
        };
        let offered = self.offered(&self.form_name(), cx);
        self.new_key = Some(offered.into_iter().map(|entry| entry.name).collect());
        let entry = VaultEntry {
            url,
            ..VaultEntry::default()
        };
        self.vault.update(cx, |vault, cx| {
            vault.add_prefilled(&entry, None, window, cx)
        });
    }

    /// The vault changed: the key that was asked for may be there.
    pub(super) fn key_made(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.form.is_open() {
            return;
        }
        let Some(before) = &self.new_key else {
            return;
        };
        let offered = self.offered(&self.form_name(), cx);
        let new = offered.into_iter().find(|e| !before.contains(&e.name));
        if let Some(new) = new {
            self.new_key = None;
            self.set_key(Some(new.name), window, cx);
        }
    }

    /// The name of the one that is changed, nothing for a new one.
    fn form_name(&self) -> String {
        self.form.on().cloned().flatten().unwrap_or_default()
    }

    /// Its key: none, one of the vault's, or a new one.
    fn key_choice(this: &Entity<Self>, fields: &FormFields, cx: &App) -> Select {
        let s = this.read(cx);
        let mut entries: Vec<String> = s
            .offered(&s.form_name(), cx)
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        let keys = s.keys();
        let own = keys.first().copied().flatten();
        // One it names that is no longer offered is still its own.
        if let Some(own) = own
            && !entries.contains(own)
        {
            entries.push(own.clone());
        }
        let chosen = own.and_then(|own| entries.iter().position(|entry| entry == own));
        let none = match s.reach {
            Reach::Url => say!("settings.subjects.connections.form.signs_in"),
            Reach::Command => say!("settings.subjects.connections.form.no_key"),
        };
        // Once the vault is read: a new one is told from those there were.
        let read = s.vault.read(cx).entries().is_some();
        let new = read.then(|| {
            let said = say!("settings.subjects.connections.form.new_key");
            SelectOption::new("new", said)
        });
        let options = [SelectOption::new("none", none)]
            .into_iter()
            .chain(entries.iter().map(|entry| {
                SelectOption::new(
                    SharedString::from(format!("entry-{entry}")),
                    SharedString::from(entry.clone()),
                )
            }))
            .chain(new);
        let select = Select::new("connection-key", options, chosen.map_or(0, |at| at + 1))
            .fit()
            .track_focus(&fields.key);
        // Each is changed where all of them are.
        if keys.len() > 1 {
            return select
                .mixed(say!("settings.subjects.connections.form.several_keys"))
                .disabled(true);
        }
        let this = this.downgrade();
        select.on_choose(move |at, window, cx| {
            this.update(cx, |this, cx| match at.checked_sub(1) {
                None => this.set_key(None, window, cx),
                Some(at) => match entries.get(at) {
                    Some(entry) => this.set_key(Some(entry.clone()), window, cx),
                    None => this.ask_new_key(window, cx),
                },
            })
            .ok();
        })
    }

    /// Who may use it: every project, or those that are ticked.
    fn who_choice(this: &Entity<Self>, fields: &FormFields, cx: &App) -> Select {
        let s = this.read(cx);
        let projects = s.projects(cx);
        let left = projects.iter().any(|project| s.except.contains(project));
        let ticked: Vec<usize> = match &s.who {
            Some(who) => who
                .iter()
                .filter_map(|name| projects.iter().position(|project| project == name))
                .collect(),
            None if left => (0..projects.len())
                .filter(|at| !s.except.contains(&projects[*at]))
                .collect(),
            None => Vec::new(),
        };
        let nobody = s.who.is_none() && left && ticked.is_empty();
        let options: Vec<SelectOption> = projects
            .iter()
            .map(|name| {
                SelectOption::new(
                    SharedString::from(name.clone()),
                    SharedString::from(name.clone()),
                )
                .picture(choice_picture::project(name))
            })
            .collect();
        let every = say!("settings.subjects.connections.form.every_project");
        let select = Select::several("connection-who", every, options, ticked)
            .fit()
            .track_focus(&fields.who);
        let select = match nobody {
            true => select.mixed(say!("settings.subjects.connections.form.no_project")),
            false => select,
        };
        let this = this.downgrade();
        select.on_change(move |chosen, _, cx| {
            let who = chosen
                .into_iter()
                .filter_map(|at| projects.get(at).cloned())
                .collect();
            this.update(cx, |this, cx| {
                this.who = Some(who);
                this.form_error = None;
                cx.notify();
            })
            .ok();
        })
    }
}

/// How it is reached: what is under it is the way's.
fn way_choice(this: &Entity<ConnectionsSection>, is_url: bool) -> impl IntoElement + use<> {
    let this = this.downgrade();
    let words = [
        ("url", say!("settings.subjects.connections.form.online")),
        (
            "command",
            say!("settings.subjects.connections.form.program"),
        ),
    ];
    let label = say!("settings.subjects.connections.form.where");
    let chosen = if is_url { 0 } else { 1 };
    let ways =
        Segmented::new("connection-reach", label, words, chosen).on_choose(move |at, _, cx| {
            this.update(cx, |this, cx| {
                this.reach = match at {
                    0 => Reach::Url,
                    _ => Reach::Command,
                };
                this.form_error = None;
                cx.notify();
            })
            .ok();
        });
    div().flex().child(ways)
}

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
    // One that answers a request says so, and what saving and closing do to it.
    let sentence = s.request.map(|number| {
        say!(
            "settings.subjects.connections.form.request",
            number = number
        )
    });
    let open = s.form.is_open();
    let closed = this.downgrade();
    let modal = crate::dialogs::modal_of(FORM_MODAL, title, open, this, cx)
        .crossed()
        .on_close(move |_, cx| {
            closed.update(cx, |this, cx| this.close(cx)).ok();
        });
    let s = this.read(cx);
    let (Some(original), Some(fields)) = (s.form.on().cloned(), s.fields.clone()) else {
        return modal;
    };
    let p = palette(cx);
    let more = s.form_more(this, &original, &fields, window, cx);
    // The name of one that is there never changes: the title says it.
    let name = original.is_none().then(|| {
        Field::new(
            "connection-name-field",
            say!("settings.subjects.connections.form.name"),
            typed("connection-name", &fields.name, &p),
        )
        .hint(say!("settings.subjects.connections.form.name_hint"))
    });
    let about = Field::new(
        "connection-about-field",
        say!("settings.subjects.connections.form.about"),
        typed("connection-about", &fields.about, &p),
    )
    .hint(say!("settings.subjects.connections.form.about_hint"));
    let is_url = s.reach == Reach::Url;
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
        typed("connection-url", &fields.url, &p),
    )
    .error(fault);
    let command = Field::new(
        "connection-command-field",
        say!("settings.subjects.connections.form.command"),
        typed("connection-command", &fields.command, &p),
    )
    .hint(say!("settings.subjects.connections.form.command_hint"));
    let browser = !is_url && drives_a_browser(&fields.command.read(cx).value());
    let key = Field::new(
        "connection-key-field",
        say!("settings.subjects.connections.form.key"),
        ConnectionsSection::key_choice(this, &fields, cx),
    );
    // A program is given its key in a variable, which only its own page names. The details have
    // the same field.
    let named = match s.variables.as_slice() {
        [line] => {
            *s.key_variable.borrow_mut() = Some(line.name.clone());
            !is_url && line.entry.is_some() && !s.form_details
        }
        _ => false,
    };
    let variable = s.key_variable.borrow().clone().map(|name| {
        Field::new(
            "connection-key-variable-field",
            say!("settings.subjects.connections.form.variable"),
            typed("connection-key-variable", &name, &p),
        )
        .hint(say!("settings.subjects.connections.form.variable_hint"))
    });
    let who = Field::new(
        "connection-who-field",
        say!("settings.subjects.connections.form.who"),
        ConnectionsSection::who_choice(this, &fields, cx),
    )
    .hint(say!("settings.subjects.connections.form.who_hint"));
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
        .child(Field::new(
            "connection-reach-field",
            say!("settings.subjects.connections.form.where"),
            way_choice(this, is_url),
        ))
        .child(presence("connection-url-block", is_url, url).space(space::LG))
        .child(presence("connection-command-block", !is_url, command).space(space::LG))
        .child(spaced(space::LG, about))
        .child(spaced(space::LG, key))
        .child(
            presence(
                "connection-key-variable-block",
                named,
                div().children(variable),
            )
            .space(space::MD),
        )
        .child(spaced(space::LG, who))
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
    let ready = s.is_ready(&fields, cx);
    let modal = match sentence {
        Some(sentence) => modal.sentence(sentence),
        None => modal,
    };
    modal.child(body).kept(error).action(
        Button::primary("save-connection", label)
            .disabled(waiting || !ready)
            .on_click(window.listener_for(this, |this, _, _, cx| this.save(cx))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn the_projects_that_are_not_chosen_are_left_out() {
        let projects = names(&["atlas", "garden", "recipes"]);
        assert_eq!(
            except(&[], &projects, &names(&["garden"])),
            names(&["atlas", "recipes"])
        );
        assert!(except(&names(&["atlas"]), &projects, &[]).is_empty());
        // One this window does not know of was left out by the user: it stays so.
        assert_eq!(
            except(
                &names(&["harbour"]),
                &projects,
                &names(&["atlas", "garden"])
            ),
            names(&["recipes", "harbour"])
        );
    }

    #[test]
    fn a_new_key_is_for_the_host_of_the_address() {
        let host = Some("https://notes.example.com".to_owned());
        assert_eq!(origin(" https://notes.example.com/mcp?a=1"), host);
        assert_eq!(origin("notes.example.com"), None);
        assert_eq!(origin("https://"), None);
    }
}
