//! Features, Web search: its key and what it says.

use gpui_design_system::{Button, Field, Toast, enter, palette, presence, space, toast};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, TestSupportExt as _, Window, div, px,
};

use super::SettingsPage;
use crate::a11y::Told as _;
use crate::actions::{Command, KeyTyped};

/// The feature whose key is the web search's (`docs/vault.md`, "Feature keys").
pub const WEB_KEY: &str = "web:brave";

/// The row of Features that is the web tool's (`docs/tools.md`, "The web"), after Connections:
/// where the web search's key is set.
pub const WEB: &str = "web";
pub(super) const WEB_ORDER: u64 = 7;

/// The web row's line, and what its page says under its title.
pub(super) const WEB_LINE: &str = "Pages agents read and the searches they make.";
pub const WEB_SENTENCE: &str = "Agents read pages and search the web through Flottille. A \
     search asks Brave Search first when its key is set, then DuckDuckGo when Brave refuses; \
     without a key, DuckDuckGo alone.";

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

    /// The daemon's answer to a key set from a page of Features: a toast when it is set, the
    /// refusal under the field when not.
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
        match refused {
            None => toast(Toast::success("The Brave Search key is saved"), cx),
            Some(why) => self.web_refused = Some(why),
        }
        cx.notify();
    }

    /// The web's page of Features: what it does, then the Brave Search key, masked, with its
    /// state under it (`docs/vault.md`, "Feature keys").
    pub(super) fn web_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let field = match &self.web_key {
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
        };
        let state = self.web_key_state(cx);
        let mut said = div().flex().flex_col();
        for (name, text, ink) in [
            ("set", "Set", p.ok),
            ("missing", "Missing", p.mute),
            ("refused", "Refused by Brave", p.fail),
        ] {
            said = said.child(presence(
                SharedString::from(format!("web-key-state-{name}")),
                state == name,
                div()
                    .id(SharedString::from(format!("web-key-{name}")))
                    .reads(SharedString::from(format!("Key: {text}")))
                    .text_size(px(12.))
                    .text_color(ink)
                    .child(format!("Key: {text}"))
                    .test_support(),
            ));
        }
        let hint = match state {
            "missing" => {
                "A Brave Search API key; its free plan is enough. Kept by your keyring, \
                          never shown again."
            }
            _ => "Type a new key to replace it. Kept by your keyring, never shown again.",
        };
        let card = div()
            .id("web")
            .p(space::LG)
            .flex()
            .flex_col()
            .gap(space::SM)
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(
                div()
                    .id("web-sentence")
                    .reads(WEB_SENTENCE)
                    .text_size(px(12.5))
                    .text_color(p.mute)
                    .child(WEB_SENTENCE)
                    .test_support(),
            )
            .child(
                Field::new(
                    "web-key-field",
                    "Brave Search key",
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
                    Button::primary("web-key-save", "Save")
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
