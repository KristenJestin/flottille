//! A turn whose prompt the agent failed because the provider's login is gone: the turn fails,
//! the session stays (`docs/agents.md`, "A failed turn"). Any other reason still fails the
//! agent. A provider's service that is overloaded, unreachable or failing never fails a prompt:
//! the bridges end that turn with a failure the session survives, so it has no entry here; OpenCode
//! fails the prompt for it, and is read by [`of_the_provider`].

use agent_client_protocol::{Error, ErrorCode};

/// The provider's code and words for a failed prompt: what the session's state line says when
/// its login is gone, `None` for any other reason.
type Recogniser = fn(code: Option<&str>, text: &str) -> Option<&'static str>;

/// The recognisers, by provider: another provider's wording is one more entry.
const RECOGNISERS: &[(&str, Recogniser)] = &[("claude", claude), ("codex", codex)];

pub const CLAUDE_LOGIN: &str = "Claude's login expired: sign in again (run claude and /login)";

/// Claude Code's kinds of error for a sign-in gone or refused, which the bridge passes as the
/// failed prompt's code (`bridge.rs`, signed out); its words only when it passed none, as for a
/// result that said `/login` without a kind.
fn claude(code: Option<&str>, text: &str) -> Option<&'static str> {
    const WORDS: [&str; 5] = [
        "Failed to authenticate",
        "Please run /login",
        "OAuth session expired",
        "OAuth token has expired",
        "Invalid API key",
    ];
    let login = match code {
        Some(code) => matches!(code, "authentication_failed" | "oauth_org_not_allowed"),
        None => WORDS.iter().any(|words| text.contains(words)),
    };
    login.then_some(CLAUDE_LOGIN)
}

pub const CODEX_LOGIN: &str = "Codex's login expired: sign in again (run codex login)";

/// Codex's account signed out, as the bridge tags it (`codex_bridge.rs`, `unauthorized`): its
/// text can hold any number.
fn codex(code: Option<&str>, _text: &str) -> Option<&'static str> {
    (code == Some("unauthorized")).then_some(CODEX_LOGIN)
}

/// The state line of a session whose prompt `provider`'s agent failed with `code` and `text`,
/// when its login is gone.
pub fn recognise(provider: &str, code: Option<&str>, text: &str) -> Option<&'static str> {
    let (_, recogniser) = RECOGNISERS.iter().find(|(name, _)| *name == provider)?;
    recogniser(code, text)
}

/// The words of the provider that failed a prompt of `agent_provider`'s agent for good, its session
/// as it was: OpenCode names the error of its model's (`docs/reference/acp.md`, "OpenCode"). `None`
/// for any other failure.
pub fn of_the_provider(agent_provider: &str, error: &Error) -> Option<String> {
    let name = error
        .data
        .as_ref()
        .and_then(|data| data["errorName"].as_str());
    let of_its_model =
        matches!(name, Some("APIError" | "UnknownError")) || error.code == ErrorCode::AuthRequired;
    let words = &error.message;
    (agent_provider == "opencode" && of_its_model).then(|| {
        words
            .strip_prefix("Internal error: ")
            .unwrap_or(words)
            .to_owned()
    })
}

/// Whether an agent's state line says its login is gone, or its account not there or signed out
/// (`accounts::folder`): it waits for the user then (`agents::waits_for_the_user`).
pub fn is_login(reason: &str) -> bool {
    [CLAUDE_LOGIN, CODEX_LOGIN].contains(&reason) || crate::accounts::is_reason(reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_s_expired_login_leaves_the_session_usable() {
        assert_eq!(
            recognise(
                "claude",
                None,
                "Internal error: Failed to authenticate: OAuth session expired and could not be \
                 refreshed"
            ),
            Some(CLAUDE_LOGIN)
        );
        assert_eq!(
            recognise("claude", None, "Not logged in · Please run /login"),
            Some(CLAUDE_LOGIN)
        );
    }

    #[test]
    fn claude_with_no_login_is_recognised_as_it_really_says_it() {
        // Seen on a real run of Claude Code 2.1.325 in an empty home (#875): its kind and its words.
        let words = "Not logged in · Please run /login";
        assert_eq!(
            recognise("claude", Some("authentication_failed"), words),
            Some(CLAUDE_LOGIN)
        );
        assert_eq!(recognise("claude", None, words), Some(CLAUDE_LOGIN));
    }

    #[test]
    fn any_other_reason_or_provider_is_not_recognised() {
        assert_eq!(recognise("claude", None, "claude ended: exit code 1"), None);
        assert_eq!(recognise("claude", None, "API Error: 529 Overloaded"), None);
        assert_eq!(recognise("opencode", None, "Failed to authenticate"), None);
        assert_eq!(recognise("codex", None, "the turn failed"), None);
    }

    #[test]
    fn an_error_of_opencode_s_model_is_its_provider_s_and_keeps_its_words() {
        let failed = |name: &str| {
            Error::new(-32603, "Internal error: The model is not available")
                .data(serde_json::json!({"service": "session", "errorName": name}))
        };
        let words = Some("The model is not available".to_owned());
        assert_eq!(of_the_provider("opencode", &failed("APIError")), words);
        assert_eq!(of_the_provider("opencode", &failed("UnknownError")), words);
        let signed_out = Error::new(-32000, "Authentication required: provider");
        assert!(of_the_provider("opencode", &signed_out).is_some());
        // Its conversation is too long, or OpenCode itself failed: not its model's provider.
        assert_eq!(
            of_the_provider("opencode", &failed("ContextOverflowError")),
            None
        );
        let own = Error::new(-32603, "Internal error: OpenCode service failure");
        assert_eq!(of_the_provider("opencode", &own), None);
        assert_eq!(of_the_provider("claude", &failed("APIError")), None);
    }

    #[test]
    fn a_codex_error_mentioning_401_in_its_text_is_not_a_login_failure() {
        assert_eq!(
            recognise("codex", None, "the context holds 140123 tokens: 401 over"),
            None
        );
        assert_eq!(recognise("codex", None, "401 Unauthorized"), None);
        assert_eq!(
            recognise("codex", Some("unauthorized"), "whatever it says"),
            Some(CODEX_LOGIN)
        );
    }

    #[test]
    fn a_claude_authentication_failed_code_is_recognised_whatever_its_text() {
        for code in ["authentication_failed", "oauth_org_not_allowed"] {
            assert_eq!(
                recognise("claude", Some(code), "something else entirely"),
                Some(CLAUDE_LOGIN)
            );
        }
        // Another code is not a login, whatever its text says.
        assert_eq!(
            recognise("claude", Some("billing_error"), "Failed to authenticate"),
            None
        );
    }
}
