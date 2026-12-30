//! Which machine's `gh`, run by which user, holds which scopes (#1615). A command Flottille runs
//! for a session (and the forge reads and writes it makes) uses the sign-in of the machine and the
//! user that run the daemon: on a server where Flottille runs as a system user of its own, that is
//! not the sign-in of the user's PC. So a refusal for a missing scope says whose it is and what to
//! run there, and `flottille doctor` and the project's Settings say the account and what it lacks.
//!
//! Only what `gh auth status` prints is read: the account (masked as every account is,
//! `sign_in::account_masked`) and the scopes' names. A token is never read, kept nor shown.

use std::ffi::CStr;

/// What `gh auth status` says of the account in use.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Account {
    /// Its login, masked to its first letter.
    pub login: Option<String>,
    /// The scopes of its token; none when the token lists none (a fine-grained token, an app's):
    /// nothing is then known, so nothing is missing.
    pub scopes: Option<Vec<String>>,
}

/// The active account in the text `gh auth status` printed: its block's `Logged in to <host>
/// account <login>` and `Token scopes:` lines. The first block when none says it is active.
pub(crate) fn account_of(said: &str) -> Account {
    let mut blocks: Vec<(Account, bool)> = Vec::new();
    for line in said.lines().map(str::trim) {
        let line = line.trim_start_matches('-').trim();
        if let Some((_, after)) = line.split_once(" account ")
            && line.contains("Logged in to")
        {
            let login = after.split_whitespace().next().unwrap_or_default();
            blocks.push((
                Account {
                    login: crate::sign_in::account_masked(login),
                    scopes: None,
                },
                false,
            ));
        } else if let Some(active) = line.strip_prefix("Active account:") {
            if let Some(block) = blocks.last_mut() {
                block.1 = active.trim() == "true";
            }
        } else if let Some(scopes) = line.strip_prefix("Token scopes:")
            && let Some(block) = blocks.last_mut()
        {
            let scopes: Vec<String> = scopes
                .split(',')
                .map(|scope| scope.trim().trim_matches('\'').trim().to_owned())
                .filter(|scope| !scope.is_empty() && scope != "none")
                .collect();
            block.0.scopes = (!scopes.is_empty()).then_some(scopes);
        }
    }
    let at = blocks.iter().position(|(_, active)| *active).unwrap_or(0);
    blocks
        .into_iter()
        .nth(at)
        .map(|(account, _)| account)
        .unwrap_or_default()
}

/// The scopes Flottille's pushes need and `scopes` lacks: `repo`, and `workflow` when the
/// repository has workflows. None when the token lists no scopes.
pub(crate) fn missing(scopes: Option<&[String]>, workflows: bool) -> Vec<String> {
    let Some(scopes) = scopes else {
        return Vec::new();
    };
    let held = |wanted: &str| scopes.iter().any(|scope| scope == wanted);
    let mut lacking = Vec::new();
    if !held("repo") {
        lacking.push("repo".to_owned());
    }
    if workflows && !held("workflow") {
        lacking.push("workflow".to_owned());
    }
    lacking
}

/// Whether the repository at `folder` has workflows to push.
pub(crate) fn has_workflows(folder: &std::path::Path) -> bool {
    std::fs::read_dir(folder.join(".github/workflows"))
        .is_ok_and(|mut entries| entries.next().is_some())
}

/// `gh on server (user flottille)`: whose sign-in a command of this machine uses. `machine` is the
/// name the user gave this one among theirs, else the host's own.
pub(crate) fn whose(machine: Option<String>) -> String {
    let machine = machine.unwrap_or_else(host_name);
    format!("gh on {machine} (user {})", os_user())
}

/// The refusal line: what `scopes` lack there on `host`, and how to fix it.
pub(crate) fn lacks(machine: Option<String>, host: &str, scopes: &[String]) -> String {
    let s = if scopes.len() == 1 { "" } else { "s" };
    // `gh` signs in to github.com unless it is told another host.
    let at = match host == flottille_core::declared::GITHUB {
        true => String::new(),
        false => format!("-h {host} "),
    };
    format!(
        "{} lacks the {} scope{s}: run `gh auth refresh {at}-s {}` there",
        whose(machine),
        scopes.join(" and "),
        scopes.join(",")
    )
}

/// The scope GitHub says a push lacked (`refusing to allow an OAuth App to create or update
/// workflow `.github/workflows/ci.yml` without `workflow` scope`), when `output` says one in
/// GitHub's own refusal: words alone (a failing test that prints them) are not one, and nor is
/// the refusal of a Personal Access Token (one from a credential helper), which `gh auth
/// refresh` does not change.
pub(crate) fn refused_for(output: &str) -> Option<String> {
    output
        .lines()
        .filter_map(|line| {
            let refusal = &line[line.find("refusing to allow")?..];
            if refusal.starts_with("refusing to allow a Personal Access Token") {
                return None;
            }
            let rest = &refusal[refusal.find("without `")? + "without `".len()..];
            let (scope, after) = rest.split_once('`')?;
            (after.starts_with(" scope")
                && !scope.is_empty()
                && scope
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || matches!(c, ':' | '_' | '-')))
            .then(|| scope.to_owned())
        })
        .next()
}

/// Whether the address of a remote is reached over SSH: `ssh://…`, or the `host:path` shape of
/// scp that git reads as SSH.
fn is_ssh(url: &str) -> bool {
    if url.starts_with("ssh://") {
        return true;
    }
    !url.contains("://")
        && url
            .split_once(':')
            .is_some_and(|(host, _)| !host.contains('/'))
}

/// Whether a push of the repository at `folder` to `remote` goes over SSH. GitHub asks the
/// `workflow` scope of a token only, which an SSH push has none of. Not known (no repository,
/// no such remote) is not SSH. It runs `git remote get-url --push`, which gives the address as
/// the push rewrites it.
pub(crate) fn pushes_over_ssh(folder: &std::path::Path, remote: &str) -> bool {
    if !folder.join(".git").exists() {
        return false;
    }
    crate::git::blocking(
        crate::git::own(),
        folder,
        &["remote", "get-url", "--push", "--end-of-options", remote],
    )
    .and_then(|mut git| crate::children::spawn_std(&mut git))
    .and_then(std::process::Child::wait_with_output)
    .is_ok_and(|output| {
        output.status.success() && is_ssh(String::from_utf8_lossy(&output.stdout).trim())
    })
}

/// What an agent is told of where its commands run, for the day a credential is refused.
pub(crate) fn runs_as(machine: Option<String>) -> String {
    format!("{} (user {})", machine.unwrap_or_else(host_name), os_user())
}

/// The host's own name.
fn host_name() -> String {
    let mut buffer = [0u8; 256];
    // SAFETY: the buffer is as long as it is told to be, and gethostname ends it with a NUL when
    // the name fits (it is zeroed, so it does when it is cut).
    let said = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len() - 1) };
    if said != 0 {
        return "this machine".to_owned();
    }
    CStr::from_bytes_until_nul(&buffer)
        .ok()
        .and_then(|name| name.to_str().ok())
        .filter(|name| !name.is_empty())
        .unwrap_or("this machine")
        .to_owned()
}

/// The user the daemon runs as, as the system's user database names it.
fn os_user() -> String {
    // SAFETY: the passwd record is read into the caller's own buffer, and its name is copied
    // before the buffer goes.
    unsafe {
        let mut record: libc::passwd = std::mem::zeroed();
        let mut buffer = vec![0 as libc::c_char; 1024];
        let mut found: *mut libc::passwd = std::ptr::null_mut();
        let said = libc::getpwuid_r(
            libc::getuid(),
            &mut record,
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut found,
        );
        if said == 0 && !found.is_null() {
            return CStr::from_ptr(record.pw_name)
                .to_string_lossy()
                .into_owned();
        }
    }
    std::env::var("USER").unwrap_or_else(|_| "unknown".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATUS: &str = "github.com\n  ✓ Logged in to github.com account octocat (keyring)\n  - \
        Active account: true\n  - Git operations protocol: https\n  - Token: gho_************\n  - \
        Token scopes: 'gist', 'read:org', 'repo'\n";

    #[test]
    fn the_account_and_scopes_come_from_the_active_block() {
        let two = format!(
            "github.com\n  ✓ Logged in to github.com account other (keyring)\n  - Active \
             account: false\n  - Token scopes: 'repo', 'workflow'\n{STATUS}"
        );
        let account = account_of(&two);
        assert_eq!(account.login.as_deref(), Some("o***"));
        assert_eq!(
            account.scopes,
            Some(vec!["gist".into(), "read:org".into(), "repo".into()])
        );
    }

    #[test]
    fn a_token_with_no_scopes_listed_lacks_none() {
        let fine = "github.com\n  ✓ Logged in to github.com account octocat (keyring)\n  - \
                    Active account: true\n  - Token scopes: none\n";
        assert_eq!(account_of(fine).scopes, None);
        assert_eq!(missing(None, true), Vec::<String>::new());
    }

    #[test]
    fn the_workflow_scope_is_asked_for_of_a_repository_with_workflows_only() {
        let held = ["repo".to_owned()];
        assert_eq!(missing(Some(&held), true), ["workflow"]);
        assert!(missing(Some(&held), false).is_empty());
        assert_eq!(missing(Some(&[]), false), ["repo"]);
    }

    #[test]
    fn github_s_refusal_names_the_scope() {
        let said = "remote: refusing to allow an OAuth App to create or update workflow \
                    `.github/workflows/ci.yml` without `workflow` scope\n";
        assert_eq!(refused_for(said).as_deref(), Some("workflow"));
        assert_eq!(
            refused_for("remote: refusing to allow an OAuth App to x without `a b` scope"),
            None
        );
        assert_eq!(refused_for("everything went well"), None);
    }

    #[test]
    fn words_alone_are_not_github_s_refusal() {
        assert_eq!(refused_for("it ran without `workflow` scope"), None);
    }

    #[test]
    fn a_personal_access_token_s_refusal_is_not_one_gh_can_fix() {
        let said = "remote: refusing to allow a Personal Access Token to create or update \
                    workflow `.github/workflows/ci.yml` without `workflow` scope\n";
        assert_eq!(refused_for(said), None);
    }

    #[test]
    fn the_fix_line_names_the_host_unless_it_is_github_com() {
        let scopes = ["workflow".to_owned()];
        let line = |host| lacks(Some("server".to_owned()), host, &scopes);
        assert!(line("github.com").ends_with("run `gh auth refresh -s workflow` there"));
        assert!(
            line("ghe.example.com")
                .ends_with("run `gh auth refresh -h ghe.example.com -s workflow` there")
        );
    }

    #[test]
    fn an_address_is_ssh_when_it_says_so_or_has_the_shape_of_scp() {
        for ssh in [
            "git@github.com:acme/api.git",
            "ssh://git@github.com/acme/api.git",
            "github.com:acme/api.git",
        ] {
            assert!(is_ssh(ssh), "{ssh}");
        }
        for other in [
            "https://github.com/acme/api.git",
            "http://github.com/acme/api.git",
            "git://github.com/acme/api.git",
            "/srv/git/api.git",
            "./a:b",
            "file:///srv/git/api.git",
        ] {
            assert!(!is_ssh(other), "{other}");
        }
    }
}
