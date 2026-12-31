//! Features, Web search: its key and what it says.

use gpui_design_system::{Button, Field, enter, palette, presence, space};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, TestSupportExt as _, Window, div,
};

use super::SettingsPage;
use crate::a11y::Told as _;
use crate::actions::{Command, KeyTyped};
use crate::design::{Scale as _, radius};
use crate::sentences::say;

/// The feature whose key is the web search's (`docs/vault.md`, "Feature keys").
pub const WEB_KEY: &str = "web:brave";

/// The row of Features that is the web tool's (`docs/tools.md`, "The web"), after Connections:
/// where the web search's key is set.
pub const WEB: &str = "web";
pub(super) const WEB_ORDER: u64 = 7;

/// What the web's page says under its title.
pub fn web_sentence() -> &'static str {
    say!("settings.web.sentence")
}

impl SettingsPage {
    /// The state of the web search's key as the vault lists it: `set`, `missing` or `refused`.
    pub fn web_key_state(&self, cx: &gpui_kit::App) -> &'static str {
        let keys = self.vault.read(cx).keys().unwrap_or_default();
        match keys.iter().find(|key| key.feature == WEB_KEY) {
            None => "missing",
            Some(key) if key.state == "refused" => "refused",
            Some(_) => "set",
        }
    }

    /// The web search's masked key field, once its page was drawn.
    pub fn web_key_input(&self) -> Option<&Entity<gpui_kit::base::input::InputState>> {
        self.web_key.as_ref()
    }

    /// Save on the web's page: the key typed goes to the daemon and leaves the field.
    pub fn save_web_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.web_key.clone() else {
            return;
        };
        let secret = field.read(cx).value().to_string();
        if secret.is_empty() || self.web_saving {
            return;
        }
        field.update(cx, |field, cx| field.set_value("", window, cx));
        self.web_saving = true;
        self.web_refused = None;
        crate::commands::perform_later(
            &self.shell,
            Command::SetFeatureKey {
                feature: WEB_KEY.to_owned(),
                secret: KeyTyped(secret),
            },
            cx,
        );
        cx.notify();
    }

    /// The daemon's answer to a key set from a page of Features: the page says that it is set, the
    /// refusal is under the field.
    pub fn feature_key_answered(
        &mut self,
        feature: &str,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if feature != WEB_KEY {
            return;
        }
        self.web_saving = false;
        if let Some(why) = refused {
            self.web_refused = Some(why);
        }
        cx.notify();
    }

    /// The masked field of the key, made with the first page that draws it.
    pub(super) fn web_field(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<gpui_kit::base::input::InputState> {
        match &self.web_key {
            Some(field) => field.clone(),
            None => {
                let field = cx.new(|cx| {
                    let mut field = gpui_kit::base::input::InputState::new(window, cx).masked(true);
                    gpui_design_system::follow_theme(&mut field, cx);
                    field
                });
                cx.subscribe(&field, |this, _, event, cx| {
                    if matches!(event, gpui_kit::base::input::InputEvent::Change)
                        && this.web_refused.take().is_some()
                    {
                        cx.notify();
                    }
                })
                .detach();
                self.web_key = Some(field.clone());
                field
            }
        }
    }

    /// The web's page of Features: what it does, then the Brave Search key, masked, with its
    /// state under it (`docs/vault.md`, "Feature keys").
    pub(super) fn web_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let field = self.web_field(window, cx);
        let state = self.web_key_state(cx);
        let mut said = div().flex().flex_col();
        for (name, text, ink) in [
            ("set", say!("settings.web.key.set"), p.ok),
            ("missing", say!("settings.web.key.missing"), p.mute),
            ("refused", say!("settings.web.key.refused"), p.fail),
        ] {
            said = said.child(presence(
                SharedString::from(format!("web-key-state-{name}")),
                state == name,
                div()
                    .id(SharedString::from(format!("web-key-{name}")))
                    .reads(text)
                    .text_detail()
                    .text_color(ink)
                    .child(text)
                    .test_support(),
            ));
        }
        let hint = match state {
            "missing" => say!("settings.web.key_hint_missing"),
            _ => say!("settings.web.key_hint"),
        };
        let card = div()
            .id("web")
            .p(space::LG)
            .flex()
            .flex_col()
            .gap(space::SM)
            .rounded(radius::CARD)
            .bg(p.card)
            .border_1()
            .border_color(p.card)
            .child(
                div()
                    .id("web-sentence")
                    .reads(web_sentence())
                    .text_detail()
                    .text_color(p.mute)
                    .child(web_sentence())
                    .test_support(),
            )
            .child(
                Field::new(
                    "web-key-field",
                    say!("settings.web.key_label"),
                    crate::commands::boxed(
                        "web-key",
                        gpui_kit::base::input::Input::new(&field),
                        cx,
                    ),
                )
                .hint(hint),
            )
            .child(said)
            .child(crate::commands::problem_line(
                "web-key-error",
                self.web_refused.clone().map(SharedString::from),
                space::SM,
                cx,
            ))
            .child(
                div().flex().child(
                    Button::primary("web-key-save", say!("common.save"))
                        .disabled(self.web_saving)
                        .on_click(cx.listener(|this, _, window, cx| this.save_web_key(window, cx))),
                ),
            )
            .test_support();
        div()
            .flex()
            .flex_col()
            .child(enter("web-page-enter", 0, card))
            .into_any_element()
    }
}
