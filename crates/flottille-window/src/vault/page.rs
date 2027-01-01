//! The vault as a subject of the page of the settings: one "Add a key" for the page, the keys of
//! every project, those of one, and at the bottom the ones Flottille uses itself. It draws what
//! the section holds ([`super::VaultSection`]), whose form, menus and writes it shares: nothing
//! here ever reads a secret, which no field, row nor sentence is given.

use gpui_design_system::{
    Button, EmptyLine, Field, Icon, ListCard, ListRow, Modal, palette, presence, presence_of, space,
};
use gpui_kit::base::input::Input;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, TestSupportExt as _, Window,
    div, px,
};

use super::{Place, PlaceOrder, PlaceRows, VaultEntry, VaultSection, place_of};
use crate::a11y::Told as _;
use crate::commands::{boxed, boxed_short, problem_line, spaced};
use crate::design::{Scale as _, step};
use crate::glyphs;
use crate::opening::said_opening;
use crate::sentences::say;
use crate::settings::subject::place;

/// A card of a subject under its heading, as the settings are drawn: the `title` and what it is for
/// start where the words of the card do, and what adds to it is at their right. The parts are
/// `<id>-title` and `<id>-sentence`.
pub(crate) fn headed(
    id: &str,
    title: Option<&'static str>,
    line: Option<&'static str>,
    action: Option<Button>,
    content: impl IntoElement,
    cx: &App,
) -> Div {
    let p = palette(cx);
    let part = |name: &str| ElementId::Name(format!("{id}-{name}").into());
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_end()
                .gap(space::LG)
                .pl(space::LG)
                .pb(step::SNUG)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(step::HAIR)
                        .children(title.map(|title| {
                            div()
                                .id(part("title"))
                                .reads(title)
                                .text_heading()
                                .text_color(p.text)
                                .child(title)
                                .test_support()
                        }))
                        .children(line.map(|line| {
                            div()
                                .id(part("sentence"))
                                .reads(line)
                                .text_detail()
                                .text_color(p.mute)
                                .child(line)
                                .test_support()
                        })),
                )
                .children(action),
        )
        .child(content)
}

/// Where a key is listed on the page: among every project's (`None`) or those of one, whichever
/// it is, then in the user's group.
fn page_place(entry: &VaultEntry) -> Place {
    let (project, group) = place_of(entry);
    (project.map(|_| String::new()), group)
}

/// The order of the places of the page: in each part, the keys of no group first.
fn page_order(place: &Place) -> PlaceOrder {
    (place.0.clone(), place.1.is_some(), place.1.clone())
}

/// What a key is for, where it goes and what it is kept for: the line under its name.
pub(crate) fn line_of(entry: &VaultEntry) -> SharedString {
    let address = entry.url.as_deref().map(|url| {
        let url = url.trim_start_matches("https://");
        match entry.more_urls.len() {
            0 => url.to_owned(),
            more => format!("{url} +{more}"),
        }
    });
    let uses = flottille_core::vault::uses_said(&entry.bound);
    let kept = (!uses.is_empty()).then(|| say!("settings.subjects.vault.kept_for", uses = uses));
    let said: Vec<String> = [entry.description.clone(), address, kept]
        .into_iter()
        .flatten()
        .collect();
    match (said.is_empty(), &entry.username) {
        (false, _) => said.join(" · ").into(),
        (true, Some(username)) => username.clone().into(),
        (true, None) => say!("settings.subjects.vault.no_word").into(),
    }
}

impl VaultSection {
    /// The page, drawn by the section's own view.
    pub(super) fn page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        self.sync_rows(page_place, page_order, cx);
        let (every, some): (Vec<_>, Vec<_>) = self
            .drawn(page_place)
            .into_iter()
            .map(|((project, group), count, rows)| (project, (group, count, rows)))
            .partition(|(project, _)| project.is_none());
        let every = self.part(
            "every",
            say!("settings.subjects.vault.every"),
            every.into_iter().map(|(_, rows)| rows).collect(),
            cx,
        );
        let some = self.part(
            "some",
            say!("settings.subjects.vault.some"),
            some.into_iter().map(|(_, rows)| rows).collect(),
            cx,
        );
        let count: usize = self.rows.groups().map(|group| group.len()).sum();
        let empty = self.listed.as_ref().is_some_and(Vec::is_empty);
        let quiet = |id: &'static str, said: &'static str| {
            div()
                .id(id)
                .reads(said)
                .text_interface()
                .text_color(p.mute)
                .child(said)
                .test_support()
        };
        let top = div()
            .flex()
            .items_center()
            .gap(space::LG)
            .pl(space::LG)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(quiet("vault-told", say!("settings.subjects.vault.told")))
                    .child(quiet("vault-full", say!("settings.subjects.vault.full"))),
            )
            .child(
                Button::primary("add-vault-entry", say!("settings.subjects.vault.add"))
                    .leading(Icon::Plus)
                    .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
            );
        let none = EmptyLine::new(
            "no-vault",
            glyphs::LOCK,
            say!("settings.subjects.vault.none"),
        )
        .action(
            Button::secondary("add-first-vault-entry", say!("settings.subjects.vault.add"))
                .leading(Icon::Plus)
                .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
        );
        let keys = self.own_keys(cx);
        div()
            .id("vault-page")
            .flex()
            .flex_col()
            .text_color(p.text)
            .child(place(
                "vault",
                div()
                    .flex()
                    .flex_col()
                    .child(presence("vault-top-block", count > 0, top))
                    .child(presence("no-vault-block", empty, none)),
            ))
            .child(problem_line(
                "vault-problem",
                self.problem.clone(),
                space::MD,
                cx,
            ))
            .child(every)
            .child(some)
            .child(keys)
            .child(self.confirm(cx))
            .test_support()
            .into_any_element()
    }

    /// The keys of every project, or those of one: the ones of no group, then a fold for each
    /// group.
    fn part(
        &mut self,
        key: &'static str,
        title: &'static str,
        groups: Vec<PlaceRows>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let held: usize = groups.iter().map(|(_, count, _)| count).sum();
        let mut lists = div().flex().flex_col().gap(space::SM);
        for (group, count, rows) in groups {
            // Titled by the first spelling met, as the daemon orders them.
            let title = rows.iter().find_map(|(_, _, entry)| entry.group.clone());
            let mut list = ListCard::new(ElementId::Name(
                format!("vault-list-{key}-{}", group.as_deref().unwrap_or_default()).into(),
            ));
            for (id, placement, entry) in rows {
                list = list.item(id, placement, self.key_row(&entry, cx));
            }
            lists = match (group, title) {
                (Some(group), Some(title)) => lists.child(
                    self.fold(format!("vault-group-{key}-{group}"), title, count, cx)
                        .child(list),
                ),
                _ => lists.child(presence(
                    ElementId::Name(format!("vault-ungrouped-{key}").into()),
                    count > 0,
                    list,
                )),
            };
        }
        presence(
            ElementId::Name(format!("vault-part-{key}-block").into()),
            held > 0,
            headed(
                &format!("vault-part-{key}"),
                Some(title),
                None,
                None,
                lists,
                cx,
            ),
        )
        .space(space::XXL)
        .into_any_element()
    }

    /// A key's row: its name, what it is for, the project that alone uses it, and its "⋯".
    fn key_row(&mut self, entry: &VaultEntry, cx: &mut Context<Self>) -> ListRow {
        let p = palette(cx);
        let name = entry.name.clone();
        let menu = self.menu(&name, cx);
        let waits = self.unread.is_awaited(&name, cx);
        let shared = presence_of(
            ElementId::Name(format!("vault-shared-block-{name}").into()),
            entry.shared_from.as_ref().map(|machine| {
                SharedString::from(say!("settings.subjects.vault.shared", machine = machine))
            }),
            {
                let name = name.clone();
                move |said| {
                    div()
                        .id(ElementId::Name(format!("vault-shared-{name}").into()))
                        .reads(said.clone())
                        .text_detail()
                        .text_color(p.mute)
                        .child(said)
                        .test_support()
                        .into_any_element()
                }
            },
        );
        let row = ListRow::new(
            ElementId::Name(format!("vault-{name}").into()),
            SharedString::from(name.clone()),
        )
        .line(line_of(entry))
        .below(shared)
        .more(menu)
        .on_click(cx.listener(move |this, _, window, cx| this.replace(&name, window, cx)));
        let row = match &entry.project {
            Some(project) => row.meta(SharedString::from(project.clone())),
            None => row,
        };
        said_opening(row, waits)
    }

    /// The keys Flottille uses itself, each set where it serves: nothing here shows, changes or
    /// removes one.
    fn own_keys(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let list = self.key_list(cx);
        let held = self.keys.as_ref().is_some_and(|keys| !keys.is_empty());
        presence(
            "vault-keys-block",
            held,
            headed(
                "vault-keys",
                Some(say!("settings.subjects.vault.own")),
                Some(say!("settings.subjects.vault.own_line")),
                None,
                list,
                cx,
            ),
        )
        .space(space::XXL)
        .into_any_element()
    }

    /// What the form says at its top: a new key, or the one changed.
    pub(super) fn key_title(&self) -> SharedString {
        match self.form.on() {
            Some(Some(name)) => say!("settings.subjects.vault.change", name = name).into(),
            _ => say!("settings.subjects.vault.add").into(),
        }
    }

    /// The form of a key over the page: its name, the key and who may use it first, the rest is
    /// optional. The fields are the section's, and so is what Save writes.
    pub(super) fn key_form(
        this: &Entity<Self>,
        modal: Modal,
        window: &mut Window,
        cx: &mut App,
    ) -> Modal {
        let p = palette(cx);
        let urls = Self::urls_block(
            this,
            say!("settings.subjects.vault.form.sent").into(),
            window,
            cx,
        );
        let s = this.read(cx);
        let (Some(original), Some(fields)) = (s.form.on().cloned(), s.fields.as_ref()) else {
            return modal;
        };
        let changed = original.is_some();
        let name_hint = match changed {
            true => say!("settings.subjects.vault.form.name_hint_changed"),
            false => say!("settings.subjects.vault.form.name_hint"),
        };
        let (key, key_hint) = match changed {
            true => (
                say!("settings.subjects.vault.form.new_value"),
                say!("settings.subjects.vault.form.keep"),
            ),
            false => (
                say!("settings.subjects.vault.form.key"),
                say!("settings.subjects.vault.form.key_hint"),
            ),
        };
        let note = |id: &'static str, said: Option<&'static str>| {
            presence_of(
                ElementId::Name(format!("{id}-block").into()),
                said.map(SharedString::from),
                move |said| {
                    div()
                        .id(id)
                        .reads(said.clone())
                        .text_detail()
                        .text_color(p.mute)
                        .child(said)
                        .test_support()
                        .into_any_element()
                },
            )
            .space(space::XS)
        };
        let who = div()
            .flex()
            .flex_col()
            .child(Field::new(
                "vault-project-field",
                say!("settings.subjects.vault.form.who"),
                s.project_select(this.downgrade(), cx),
            ))
            .child(note(
                "vault-connection-note",
                s.connection
                    .is_some()
                    .then(|| say!("settings.subjects.vault.form.connection")),
            ))
            .child(note(
                "vault-every-project-note",
                (s.every_project && s.project.is_none())
                    .then(|| say!("settings.subjects.vault.form.every")),
            ));
        let description = Field::new(
            "vault-description-field",
            say!("settings.subjects.vault.form.purpose"),
            boxed("vault-description", Input::new(&fields.description), cx),
        )
        .optional();
        let description = match &s.why {
            Some(why) => description.hint(SharedString::from(say!(
                "settings.subjects.vault.form.why",
                why = why
            ))),
            None => description,
        };
        let group = div()
            .flex()
            .flex_col()
            .child(
                Field::new(
                    "vault-group-field",
                    say!("settings.subjects.vault.form.group"),
                    boxed_short("vault-group", Input::new(&fields.group), cx),
                )
                .optional(),
            )
            .child(s.groups_offered(this.downgrade(), cx));
        let body = div()
            .id("vault-form")
            .max_h(window.viewport_size().height - px(240.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .child(
                Field::new(
                    "vault-name-field",
                    say!("settings.subjects.vault.form.name"),
                    boxed_short("vault-name", Input::new(&fields.name), cx),
                )
                .hint(name_hint),
            )
            .child(spaced(
                space::LG,
                Field::new(
                    "vault-secret-field",
                    key,
                    boxed("vault-secret", Input::new(&fields.secret), cx),
                )
                .hint(key_hint),
            ))
            .child(spaced(space::LG, who))
            .child(spaced(
                space::LG,
                Field::new(
                    "vault-username-field",
                    say!("settings.subjects.vault.form.user"),
                    boxed_short("vault-username", Input::new(&fields.username), cx),
                )
                .optional(),
            ))
            .child(spaced(space::LG, description))
            .child(spaced(space::LG, urls))
            .child(s.binding(
                this.downgrade(),
                say!("settings.subjects.vault.form.kept").into(),
                cx,
            ))
            .child(spaced(space::LG, group))
            .test_support();
        let error =
            problem_line("vault-error", s.form_error.clone(), space::LG, cx).into_any_element();
        let saving = s.form.is_waiting();
        let body = crate::dialogs::following("vault-form", body, window, cx);
        modal
            .sentence(say!("settings.subjects.vault.form.seen"))
            .child(div().flex().flex_col().child(body).child(error))
            .action(
                Button::primary(
                    "save-vault-entry",
                    match changed {
                        true => say!("common.save"),
                        false => say!("settings.subjects.vault.form.add"),
                    },
                )
                .disabled(saving)
                .on_click(window.listener_for(this, |this, _, window, cx| this.save(window, cx))),
            )
    }
}
