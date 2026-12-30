//! The findings in the Developer section of Settings (`docs/developer.md`, "The findings"): what
//! the agents reported about Flottille itself, one row each with its count, its first and last
//! time and whether it is filed. The daemon says them (`developer.reports`); an export writes
//! them to a file for the lead agent.

use gpui_design_system::{
    Button, Field, Icon, ListRow, Menu, Toast, icon, palette, presence_of, space, toast,
};
use gpui_kit::base::input::InputState;
use gpui_kit::{
    App, AppContext as _, Context, ElementId, Entity, Focusable as _, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Styled, TestSupportExt as _, WeakEntity,
    Window, div, px,
};
use serde_json::{Value, json};

use crate::a11y::Told as _;
use crate::commands::{perform_later, problem_line};
use crate::design::Scale as _;
use crate::extensions::Then as Asked;
use crate::project_settings::field_frame;
use crate::sentences::{say, say_count};
use crate::session::said_at;

/// A finding as the window lists it: its occurrences stay in the export.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub id: u64,
    /// `Bug`, `Friction` or `Idea`, as its chip says it.
    pub kind: &'static str,
    pub title: String,
    pub count: usize,
    pub first_at: u64,
    pub last_at: u64,
    /// The address of the issue it became, once filed.
    pub filed: Option<String>,
}

impl Finding {
    /// The findings `developer.reports` answers, the open ones first, the newest first.
    pub fn all(said: &Value) -> Vec<Finding> {
        let mut all: Vec<Finding> = said["findings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|finding| {
                Some(Finding {
                    id: finding["id"].as_u64()?,
                    // A daemon of before the kinds names none: its findings are bugs.
                    kind: match finding["kind"].as_str() {
                        Some("friction") => say!("settings.findings.kinds.friction"),
                        Some("idea") => say!("settings.findings.kinds.idea"),
                        _ => say!("settings.findings.kinds.bug"),
                    },
                    title: finding["title"].as_str()?.to_owned(),
                    count: finding["count"].as_u64()? as usize,
                    first_at: finding["first_at"].as_u64().unwrap_or_default(),
                    last_at: finding["last_at"].as_u64().unwrap_or_default(),
                    filed: finding["filed"].as_str().map(str::to_owned),
                })
            })
            .collect();
        // The open ones first, the newest first.
        all.sort_by_key(|finding| (finding.filed.is_some(), std::cmp::Reverse(finding.id)));
        all
    }
}

/// What the forge said of a filed finding's issue, as the row says it: `open`, `closed` or `fixed
/// in 0.4.5`. Nothing when it could not say.
pub fn state_said(said: &Value) -> Option<String> {
    match (said["state"].as_str()?, said["fixed_in"].as_str()) {
        (_, Some(version)) => Some(say!("settings.findings.fixed_in", version = version)),
        (state, None) => Some(state.to_owned()),
    }
}

/// An issue as its address names it: `#1540` for a GitHub issue, `ABC-12` for a Jira work item,
/// the whole address for what is neither.
pub fn issue_named(address: &str) -> String {
    let last = address
        .split(['?', '#'])
        .next()
        .unwrap_or(address)
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default();
    let number = !last.is_empty() && last.chars().all(|c| c.is_ascii_digit());
    let key = last.split_once('-').is_some_and(|(project, number)| {
        project.starts_with(|c: char| c.is_ascii_uppercase())
            && project.chars().all(|c| c.is_ascii_alphanumeric())
            && !number.is_empty()
            && number.chars().all(|c| c.is_ascii_digit())
    });
    if number {
        format!("#{last}")
    } else if key {
        last.to_owned()
    } else {
        address.to_owned()
    }
}

/// `1 occurrence`, `2 occurrences`.
pub fn count_said(count: usize) -> String {
    say_count!("settings.findings.occurrences", count as u64)
}

/// One finding's row: its title, then each fact under a label, and its "⋯" while it is open.
pub fn row(
    finding: &Finding,
    state: Option<SharedString>,
    menu: Option<Entity<Menu>>,
    cx: &App,
) -> ListRow {
    let p = palette(cx);
    let id = finding.id;
    let said = |suffix: &str, text: String| {
        div()
            .id(ElementId::Name(format!("finding-{id}-{suffix}").into()))
            .reads(SharedString::from(text.clone()))
            .child(text)
            .test_support()
    };
    let filed = match &finding.filed {
        Some(issue) => say!("settings.findings.filed_as", issue = issue_named(issue)),
        None => say!("settings.findings.not_filed").to_owned(),
    };
    let facts = div()
        .flex()
        .flex_wrap()
        .gap_x(space::MD)
        .text_detail()
        .text_color(p.mute)
        .child(said("count", count_said(finding.count)))
        .child(said(
            "first",
            say!("settings.findings.first", at = said_at(finding.first_at)),
        ))
        .child(said(
            "last",
            say!("settings.findings.last", at = said_at(finding.last_at)),
        ))
        .child(said("filed", filed))
        // The forge's word on the issue comes once it is read: it unfolds and fades in.
        .child(presence_of(
            ElementId::Name(format!("finding-{id}-state-line").into()),
            state,
            move |state| {
                div()
                    .id(ElementId::Name(format!("finding-{id}-state").into()))
                    .reads(state.clone())
                    .child(SharedString::from(format!("· {state}")))
                    .test_support()
                    .into_any_element()
            },
        ));
    let row = ListRow::new(
        ElementId::Name(format!("finding-{id}").into()),
        SharedString::from(finding.title.clone()),
    )
    .leading(icon(Icon::Warning).size(px(14.)).text_color(p.faint))
    .tag(finding.kind)
    .below(facts);
    match menu {
        Some(menu) => row.more(menu),
        None => row,
    }
}

/// What to do with the daemon's answer to a request of the findings.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// `developer.report_filed` of the finding.
    Filed { id: u64 },
}

/// The "⋯" of a finding that is not filed: **Mark filed…**, which asks where it went.
pub fn menu(id: u64, filing: WeakEntity<Filing>, cx: &mut App) -> Entity<Menu> {
    cx.new(|cx| {
        Menu::new(
            ElementId::Name(format!("finding-{id}-more").into()),
            say!("common.more"),
            cx,
        )
        .entry(
            format!("finding-{id}-mark-filed"),
            say!("settings.findings.mark_filed_menu"),
            Some(Icon::Check),
            move |window, cx| {
                filing
                    .update(cx, |filing, cx| filing.open_for(id, window, cx))
                    .ok();
            },
        )
    })
}

/// The dialog that marks a finding filed: the address of the issue it became.
pub struct Filing {
    shell: crate::commands::ShellOf,
    /// The finding the dialog is open on.
    finding: Option<u64>,
    open: bool,
    address: Entity<InputState>,
    /// Why the address was not taken, under its field.
    error: Option<SharedString>,
    saving: bool,
}

impl Filing {
    pub fn new(
        shell: crate::commands::ShellOf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let address = cx.new(|cx| {
            crate::project_settings::styled_input(
                "https://example.com/acme/app/issues/12",
                window,
                cx,
            )
        });
        Self {
            shell,
            finding: None,
            open: false,
            address,
            error: None,
            saving: false,
        }
    }

    /// The field that takes the address.
    pub fn address(&self) -> &Entity<InputState> {
        &self.address
    }

    /// Opens the dialog on finding `id`, its field empty and focused.
    pub fn open_for(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.finding = Some(id);
        self.open = true;
        self.error = None;
        self.saving = false;
        self.address
            .update(cx, |field, cx| field.set_value("", window, cx));
        let focus = self.address.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.finding.filter(|_| !self.saving) else {
            return;
        };
        let address = self.address.read(cx).value().trim().to_owned();
        if address.is_empty() {
            self.error = Some(say!("settings.findings.address_missing").into());
            return cx.notify();
        }
        self.saving = true;
        self.error = None;
        perform_later(
            &self.shell,
            crate::actions::Command::Ask {
                method: "developer.report_filed".to_owned(),
                params: json!({"id": id, "issue": address}),
                then: Asked::Findings(Then::Filed { id }),
            },
            cx,
        );
        cx.notify();
    }

    /// The daemon's answer: the dialog closes with a toast, or says why under its field.
    pub fn answered(&mut self, id: u64, answer: Result<Value, String>, cx: &mut Context<Self>) {
        if self.finding != Some(id) {
            return;
        }
        self.saving = false;
        match answer {
            Ok(_) => {
                self.open = false;
                toast(
                    Toast::success(say!("settings.findings.marked_filed", id = id)),
                    cx,
                );
            }
            Err(why) => self.error = Some(why.into()),
        }
        cx.notify();
    }
}

impl Render for Filing {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let id = self.finding.unwrap_or_default();
        let field = Field::new(
            "finding-filed-address-field",
            say!("settings.findings.address"),
            field_frame("finding-filed-address", &self.address, cx),
        )
        .hint(say!("settings.findings.address_hint"));
        let modal = crate::dialogs::modal(
            "finding-filed-modal",
            say!("settings.findings.mark_filed_title", id = id),
            self.open,
            cx,
        );
        let error = problem_line("finding-filed-error", self.error.clone(), px(0.), cx);
        modal
            .sentence(say!("settings.findings.mark_filed_sentence"))
            .on_close({
                let this = this.clone();
                move |_, cx| {
                    this.update(cx, |this, cx| this.close(cx)).ok();
                }
            })
            .action(
                Button::primary("finding-filed-save", say!("settings.findings.mark_filed"))
                    .disabled(self.saving)
                    .on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| this.save(cx)).ok();
                    }),
            )
            .child(field)
            .kept(error)
    }
}
