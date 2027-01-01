//! Which machine the page is of, what is that machine's alone, and the way to a new project.

use gpui_design_system::{Button, Icon, Section, palette, presence_of, space};
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, TestSupportExt as _, Window, div,
};

use super::{MACHINE_ONLY, SettingsPage, part_of};
use crate::a11y::Told as _;
use crate::all_settings::Scope;
use crate::design::Scale as _;
use crate::sentences::say;

/// Whether Settings shows All machines (`docs/remote.md`, "Settings for all machines"): the values
/// every machine uses, which this machine's daemon keeps and shares. Chosen in the picker, it
/// stays chosen while the window runs, until a machine is.
#[derive(Clone, Copy, Debug, Default)]
pub struct SettingsOfAll(pub bool);

impl gpui_kit::Global for SettingsOfAll {}

/// Whether Settings shows All machines now.
pub fn of_all(cx: &gpui_kit::App) -> bool {
    cx.try_global::<SettingsOfAll>().is_some_and(|all| all.0)
}

impl SettingsPage {
    /// What all machines have to do with the section `part` of this page: none on All machines,
    /// nor for the version section of another machine's page (it is this window's machine's).
    pub(super) fn scope(&self, part: &'static str, cx: &gpui_kit::App) -> Option<Scope> {
        if self.is_of_all(cx) || (part == "version" && self.of.is_some()) {
            return None;
        }
        if MACHINE_ONLY.contains(&part) {
            return Some(Scope::machine_only(
                &self.all_settings,
                part,
                self.has_hub(cx),
            ));
        }
        Scope::of_part(
            &self.all_settings,
            part_of(part),
            self.has_hub(cx),
            self.of.as_deref(),
        )
    }

    /// The projects, whose own settings are elsewhere: from here, one is added.
    pub(super) fn projects_section(&self) -> impl IntoElement + use<> {
        let shell = self.shell.clone();
        Section::new("settings-projects", say!("settings.projects.title"))
            .sentence(say!("settings.projects.sentence"))
            .action(
                Button::secondary("settings-new-project", say!("new_project.from_form"))
                    .leading(Icon::Plus)
                    .on_click(move |_, window, cx| {
                        shell
                            .update(cx, |shell, cx| shell.add_project(window, cx))
                            .ok();
                    }),
            )
    }

    /// `section`, the section `part`, with its scope beside its heading and under it.
    pub(super) fn scoped(
        &self,
        section: Section,
        part: &'static str,
        cx: &gpui_kit::App,
    ) -> Section {
        crate::all_settings::scoped(section, self.scope(part, cx).as_ref(), cx)
    }

    /// `block`, a card of the page, under where its values come from when all machines share some: the
    /// block `part` of the dialog of before.
    pub(super) fn marked(&self, part: &'static str, block: AnyElement, cx: &App) -> AnyElement {
        crate::all_settings::around(
            &self.all_settings,
            part,
            self.has_hub(cx),
            self.of.as_deref(),
            block,
            cx,
        )
    }

    /// Whether changes are reviewed; none until the daemon said it.
    pub(super) fn reviews(&self, cx: &App) -> Option<bool> {
        let registry = self.registry(cx)?;
        let registry = registry.read(cx);
        registry.listed("review")?;
        Some(registry.switch_on("review", None))
    }

    /// Whether this machine has a hub, the member of a list with another machine: the picker
    /// offers All machines, and a machine's own blocks say so.
    pub(super) fn has_hub(&self, cx: &gpui_kit::App) -> bool {
        self.machines
            .read(cx)
            .machines()
            .is_some_and(|read| crate::machines::choices(read).len() >= 2)
    }

    /// Whose settings these are, on the title's line: this machine, then the other machines
    /// that run agents, each with its state; choosing one shows it (`Shell::choose_machine`), as
    /// opening one of its sessions does. None while this machine is in no member list or knows no
    /// other runner.
    /// The machine's picker, in the modal's header beside its title, which is its label. Made
    /// with the page read: the main area draws it and writes nothing of the page (#2016).
    pub fn machine_chooser(
        this: &Entity<Self>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let (machines, shell, machine_menu) = {
            let page = this.read(cx);
            (page.machines.clone(), page.shell.clone(), page.machine_menu)
        };
        let (choices, present) = crate::machines::kept(
            "settings-machine-kept",
            machines
                .read(cx)
                .machines()
                .map(crate::machines::choices)
                .unwrap_or_default(),
            window,
            cx,
        );
        let shown = crate::machines::shown_machine(cx);
        let chosen = choices
            .iter()
            .position(|choice| choice.name == shown)
            .unwrap_or(0);
        let page = this.downgrade();
        let toggle = page.clone();
        let (all_page, all_shell) = (page.clone(), shell.clone());
        let all = crate::machines::AllMachines {
            chosen: of_all(cx),
            on_choose: Box::new(move |window, cx| {
                all_page
                    .update(cx, |page, cx| {
                        page.machine_menu = false;
                        cx.notify();
                    })
                    .ok();
                // This machine is brought at once (`Shell::reach_then`), which chooses no All
                // machines: chosen after it.
                all_shell
                    .update(cx, |shell, cx| shell.choose_machine(None, window, cx))
                    .ok();
                cx.set_global(SettingsOfAll(true));
            }),
        };
        let picker = (!choices.is_empty()).then(|| {
            crate::machines::picker_of(
                "settings-machine",
                "settings-machine",
                &choices,
                chosen,
                Some(all),
                machine_menu,
                move |_, cx| {
                    toggle
                        .update(cx, |page, cx| {
                            page.machine_menu = !page.machine_menu;
                            cx.notify();
                        })
                        .ok();
                },
                move |name, window, cx| {
                    cx.set_global(SettingsOfAll(false));
                    page.update(cx, |page, cx| {
                        page.machine_menu = false;
                        cx.notify();
                    })
                    .ok();
                    shell
                        .update(cx, |shell, cx| shell.choose_machine(name, window, cx))
                        .ok();
                },
            )
        });
        // The title is its visible label; a reader hears whose settings these are. Its gap is
        // inside it, so that it narrows away with it.
        let picker = div()
            .id("settings-machine-field")
            .reads(say!("settings.machine.of"))
            .flex_none()
            .pl(space::LG)
            .children(picker)
            .test_support();
        // It narrows and fades away on the title's line once there is no other machine to choose,
        // and widens in when one comes: built on every frame, also while there is none.
        crate::machines::narrowing(
            "settings-machine-fold",
            present,
            picker.into_any_element(),
            window,
            cx,
        )
    }

    /// One line at the top of what scrolls, under the tabs, while another machine is shown,
    /// whichever tab: the appearance and the version are this window's, and stay this machine's.
    /// It scrolls with the sections, never a fixed line that they could pass under.
    pub(super) fn own_line(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = palette(cx);
        let this = self
            .machines
            .read(cx)
            .machines()
            .and_then(|read| read.this.clone())
            .unwrap_or_else(|| say!("settings.machine.this").to_owned());
        let said = crate::machines::shown_machine(cx)
            .map(|_| SharedString::from(say!("settings.machine.window_stays", machine = this)));
        // Its gap to the first section is inside it, so that it folds away with it.
        presence_of("settings-own-block", said, move |said| {
            div()
                .pb(space::XL)
                .child(
                    div()
                        .id("settings-own")
                        .reads(said.clone())
                        .text_detail()
                        .text_color(p.mute)
                        .child(said)
                        .test_support(),
                )
                .into_any_element()
        })
    }
}
