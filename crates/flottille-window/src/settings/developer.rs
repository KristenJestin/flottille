//! General, the developer mode: the findings, the timings.

use gpui_design_system::{
    Button, EmptyLine, Icon, ListCard, Section, Switch, Toast, palette, presence, presence_of,
    space, toast,
};
use gpui_kit::{
    Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, TestSupportExt as _, div, px,
};

use super::SettingsPage;
use crate::a11y::Told as _;
use crate::actions::Command;
use crate::sentences::say;

/// The developer mode as the daemon says it (`developer.show`).
#[derive(Clone, Debug, PartialEq)]
pub struct Developer {
    /// Whether the daemon logs what it decides.
    pub log: bool,
    /// Where.
    pub file: String,
    /// Whether the daemon and the window record timings (`docs/developer.md`, "Timings").
    pub timings: bool,
    /// Where.
    pub timings_file: String,
}

impl SettingsPage {
    /// The developer mode as the daemon last said it.
    pub fn developer(&self) -> Option<&Developer> {
        self.developer.as_ref()
    }

    /// Whether the developer mode's switch shows it on: what it was asked to become while the
    /// daemon has not answered.
    pub fn developer_on(&self) -> bool {
        self.developer_pending
            .unwrap_or_else(|| self.developer.as_ref().is_some_and(|d| d.log))
    }

    /// Whether the timings' switch shows them recorded.
    pub fn timings_on(&self) -> bool {
        self.timings_pending
            .unwrap_or_else(|| self.developer.as_ref().is_some_and(|d| d.timings))
    }

    /// The summary of the timings as the daemon last said it.
    pub fn timings_said(&self) -> Option<&[String]> {
        self.timings_said.as_deref()
    }

    fn flip_timings(&mut self, cx: &mut Context<Self>) {
        if self.timings_pending.is_some() || self.developer.is_none() {
            return;
        }
        let on = !self.timings_on();
        self.timings_pending = Some(on);
        self.shell.perform(Command::TimingsSet { on }, cx);
        cx.notify();
    }

    /// The daemon's summary of the timings; asked by Copy summary, it goes to the clipboard and a
    /// toast says so.
    pub fn timings_answered(
        &mut self,
        copy: bool,
        said: Result<Vec<String>, String>,
        cx: &mut Context<Self>,
    ) {
        match said {
            Ok(lines) => {
                if copy {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(lines.join("\n")));
                    toast(
                        Toast::success(say!("settings.developer.summary_copied"))
                            .detail(say!("settings.developer.summary_copied_detail")),
                        cx,
                    );
                }
                self.timings_said = Some(lines);
            }
            Err(why) if copy => toast(
                Toast::failure(say!("settings.developer.summary_not_copied")).detail(why),
                cx,
            ),
            Err(_) => {}
        }
        cx.notify();
    }

    fn flip_developer(&mut self, cx: &mut Context<Self>) {
        if self.developer_pending.is_some() || self.developer.is_none() {
            return;
        }
        let log = !self.developer_on();
        self.developer_pending = Some(log);
        self.shell.perform(Command::DeveloperSet { log }, cx);
        cx.notify();
    }

    /// The daemon's answer to a read or a switch: a switch refused goes back, and a toast says
    /// why.
    pub fn developer_answered(
        &mut self,
        shown: Result<Developer, String>,
        written: bool,
        cx: &mut Context<Self>,
    ) {
        if written {
            self.developer_pending = None;
            self.timings_pending = None;
        }
        match shown {
            Ok(developer) => self.developer = Some(developer),
            Err(why) if written => toast(
                Toast::failure(say!("settings.developer.not_switched")).detail(why),
                cx,
            ),
            Err(_) => {}
        }
        cx.notify();
    }

    /// The daemon's list of the findings: the rows that came unfold, those that left fold away.
    pub fn findings_answered(
        &mut self,
        listed: Result<Vec<crate::findings::Finding>, String>,
        cx: &mut Context<Self>,
    ) {
        let Ok(listed) = listed else { return };
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        self.finding_rows.sync(
            listed
                .iter()
                .map(|finding| (finding.id.to_string(), finding.clone())),
            now,
            reduce,
        );
        self.findings = Some(listed);
        cx.notify();
    }

    /// The forge's word on the issues of the filed findings: each state fades in beside its row.
    pub fn finding_states_answered(
        &mut self,
        states: Result<Vec<(u64, String)>, String>,
        cx: &mut Context<Self>,
    ) {
        // A forge that could not be reached says nothing, and the rows keep the address alone.
        let Ok(states) = states else { return };
        self.finding_states = states
            .into_iter()
            .map(|(id, state)| (id, SharedString::from(state)))
            .collect();
        cx.notify();
    }

    /// The word on the issue of finding `id`, once read.
    pub fn finding_state(&self, id: u64) -> Option<&str> {
        self.finding_states.get(&id).map(SharedString::as_ref)
    }

    /// The Memory tab.
    pub fn memory(&self) -> &Entity<crate::memory::MemorySettings> {
        &self.memory
    }

    /// The Usage tab.
    pub fn usage(&self) -> &Entity<crate::usage::UsageSection> {
        &self.usage
    }

    /// The Check Flottille section.
    pub fn check(&self) -> &Entity<crate::check::CheckSection> {
        &self.check
    }

    /// The dialog that marks a finding filed.
    pub fn filing(&self) -> &Entity<crate::findings::Filing> {
        &self.filing
    }

    /// The findings as they are listed.
    pub fn findings(&self) -> &[crate::findings::Finding] {
        self.findings.as_deref().unwrap_or_default()
    }

    /// Whether an export was asked and the daemon has not answered.
    pub fn exporting(&self) -> bool {
        self.exporting
    }

    fn export_findings(&mut self, cx: &mut Context<Self>) {
        if self.exporting {
            return;
        }
        self.exporting = true;
        self.shell.perform(Command::FindingsExport, cx);
        cx.notify();
    }

    /// Opens the folder that holds `file` with the system's default handler: Flottille's state
    /// folder, whose `developer.log` and `findings.json` the daemon said the path of.
    fn open_folder_of(&self, file: &str, cx: &mut Context<Self>) {
        let Some(folder) = std::path::Path::new(file).parent() else {
            return;
        };
        let folder = folder.to_owned();
        self.shell
            .update(cx, |shell, _| shell.open_local(&folder))
            .ok();
    }

    /// Where the findings were written, or why they were not: a toast says it.
    pub fn findings_exported(&mut self, done: Result<String, String>, cx: &mut Context<Self>) {
        self.exporting = false;
        match done {
            Ok(file) => {
                let mut said =
                    Toast::success(say!("settings.findings.exported")).detail(file.clone());
                // The file is on the machine shown: only this machine's folder opens here.
                if self.of.is_none() {
                    let this = cx.entity().downgrade();
                    said = said.action(say!("common.open_folder"), move |_, cx| {
                        this.update(cx, |this, cx| this.open_folder_of(&file, cx))
                            .ok();
                    });
                }
                toast(said, cx)
            }
            Err(why) => toast(
                Toast::failure(say!("settings.findings.not_exported")).detail(why),
                cx,
            ),
        }
        cx.notify();
    }

    /// What the findings add under the developer mode's switch: the list, and the export that
    /// writes it for the lead agent. It comes with the switch and folds away with it.
    fn findings_block(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let mut list = ListCard::new("findings-list");
        let drawn: Vec<_> = self
            .finding_rows
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let open: Vec<u64> = drawn
            .iter()
            .filter(|(_, _, finding)| finding.filed.is_none())
            .map(|(_, _, finding)| finding.id)
            .collect();
        self.finding_menus.retain(|id, _| open.contains(id));
        for id in open {
            if !self.finding_menus.contains_key(&id) {
                let menu = crate::findings::menu(id, self.filing.downgrade(), cx);
                self.finding_menus.insert(id, menu);
            }
        }
        for (key, placement, finding) in drawn {
            let menu = self.finding_menus.get(&finding.id).cloned();
            let state = self.finding_states.get(&finding.id).cloned();
            let row = crate::findings::row(&finding, state, menu, cx);
            list = list.item(
                ElementId::Name(format!("findings-item-{key}").into()),
                placement,
                row,
            );
        }
        let count = self.finding_rows.len();
        // The export is the open ones: the agent that files the issues has nothing to do with
        // the others.
        let open = self
            .findings
            .iter()
            .flatten()
            .filter(|finding| finding.filed.is_none())
            .count();
        let empty = self.findings.as_ref().is_some_and(Vec::is_empty);
        let said_open = say!("settings.findings.open", count = open);
        div()
            .id("findings")
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(space::MD)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .gap(space::SM)
                                    .text_size(px(13.))
                                    .child(say!("settings.findings.count", count = count))
                                    .child(
                                        div()
                                            .id("findings-open")
                                            .reads(SharedString::from(said_open.clone()))
                                            .text_color(p.mute)
                                            .child(said_open)
                                            .test_support(),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(p.mute)
                                    .child(say!("settings.findings.hint")),
                            ),
                    )
                    .child(
                        div().flex_none().child(
                            Button::secondary("findings-export", say!("settings.findings.export"))
                                .leading(Icon::File)
                                .disabled(open == 0 || self.exporting)
                                .on_click(cx.listener(|this, _, _, cx| this.export_findings(cx))),
                        ),
                    ),
            )
            .child(presence("findings-list-block", count > 0, list).space(space::MD))
            .child(self.filing.clone())
            .child(
                presence(
                    "no-findings-block",
                    empty,
                    EmptyLine::new("no-findings", Icon::Warning, say!("settings.findings.none")),
                )
                .space(space::MD),
            )
    }

    pub(super) fn developer_section(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let switch = Switch::new(
            "developer-switch",
            self.developer_on(),
            say!("settings.developer.switch"),
        )
        .hint(say!("settings.developer.hint"))
        .disabled(self.developer.is_none() || self.developer_pending.is_some())
        .on_click(cx.listener(|this, _, _, cx| this.flip_developer(cx)));
        let timings = Switch::new(
            "timings-switch",
            self.timings_on(),
            say!("settings.developer.timings"),
        )
        .hint(say!("settings.developer.timings_hint"))
        .disabled(self.developer.is_none() || self.timings_pending.is_some())
        .on_click(cx.listener(|this, _, _, cx| this.flip_timings(cx)));
        // The path is the log's: it comes with the switch, folds away with it.
        let file = self
            .developer
            .as_ref()
            .filter(|_| self.developer_on())
            .map(|d| SharedString::from(d.file.clone()));
        // The folder is a path of this computer's file system: another machine's path opens
        // nothing here, so only this machine's own Developer mode has the button, as the path
        // line of this machine is the one that can be opened.
        let own = self.of.is_none();
        let this = cx.entity().downgrade();
        let card = div()
            .id("developer")
            .p(space::LG)
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(switch)
            .child(
                presence_of("developer-file-line", file, move |file| {
                    let open = file.clone();
                    let this = this.clone();
                    div()
                        .id("developer-file")
                        .reads(file.clone())
                        .flex()
                        .items_center()
                        .gap(space::SM)
                        .text_size(px(12.5))
                        .child(
                            div()
                                .flex_none()
                                .text_color(p.mute)
                                .child(say!("settings.developer.log")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_family(gpui_design_system::typography::MONO)
                                .text_color(p.faint)
                                .child(file),
                        )
                        .children(own.then(|| {
                            div().flex_none().child(
                                Button::secondary(
                                    "developer-open-folder",
                                    say!("common.open_folder"),
                                )
                                .leading(Icon::Folder)
                                .on_click(move |_, _, cx| {
                                    this.update(cx, |this, cx| this.open_folder_of(&open, cx))
                                        .ok();
                                }),
                            )
                        }))
                        .test_support()
                        .into_any_element()
                })
                .space(space::MD),
            )
            .child(
                presence(
                    "developer-findings-block",
                    self.developer_on(),
                    self.findings_block(cx),
                )
                .space(space::MD),
            )
            .child(div().pt(space::MD).child(timings))
            .child(
                presence("timings-block", self.timings_on(), self.timings_block(cx))
                    .space(space::MD),
            )
            .test_support();
        self.scoped(
            Section::new("developer", say!("settings.developer.title")),
            "developer",
            cx,
        )
        .child(card)
    }

    /// What comes under the timings' switch: the summary, where the file is, and Copy summary.
    fn timings_block(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let file = self
            .developer
            .as_ref()
            .map(|d| d.timings_file.clone())
            .unwrap_or_default();
        let lines = self.timings_said.clone().unwrap_or_default();
        div()
            .id("timings-summary")
            .flex()
            .flex_col()
            .gap(space::SM)
            .text_size(px(12.5))
            .child(
                div()
                    .id("timings-summary-lines")
                    .flex()
                    .flex_col()
                    .font_family(gpui_design_system::typography::MONO)
                    .text_color(p.faint)
                    .children(lines.into_iter().map(|line| div().child(line)))
                    .test_support(),
            )
            .child(
                div()
                    .id("timings-file")
                    .reads(SharedString::from(file.clone()))
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .child(
                        div()
                            .flex_none()
                            .text_color(p.mute)
                            .child(say!("settings.developer.file")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(gpui_design_system::typography::MONO)
                            .text_color(p.faint)
                            .child(file),
                    )
                    .child(
                        div().flex_none().child(
                            Button::secondary(
                                "timings-copy",
                                say!("settings.developer.copy_summary"),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.shell
                                    .perform(Command::TimingsSummary { copy: true }, cx);
                            })),
                        ),
                    )
                    .test_support(),
            )
            .test_support()
    }
}
