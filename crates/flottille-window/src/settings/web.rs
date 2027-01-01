//! Features, Web search: its key and what it says.

use gpui_kit::{AppContext as _, Context, Entity, Window};

use super::SettingsPage;
use crate::actions::{Command, KeyTyped};
use crate::sentences::say;

/// The feature whose key is the web search's (`docs/vault.md`, "Feature keys").
pub const WEB_KEY: &str = "web:brave";

/// The row of Features that is the web tool's (`docs/tools.md`, "The web"), after Connections:
/// where the web search's key is set.
pub const WEB: &str = "web";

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
}
