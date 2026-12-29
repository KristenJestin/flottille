//! Opening a folder in the user's editor, or a link, with the system's default handler (`docs/design.md`
//! §10): spawned without a shell, the path as one argument. The tests give their own opener and
//! look at what it was given.

use std::path::Path;
use std::sync::Arc;

use flottille_system::desktop::{self, file_address, percent_encoded};

pub type Opener = Arc<dyn Fn(&Path) + Send + Sync>;

/// The system's default handler.
pub fn system() -> Opener {
    Arc::new(desktop::open)
}

/// The system's file manager, showing the folder of the file it is given with the file selected.
pub fn system_reveal() -> Opener {
    Arc::new(desktop::reveal)
}

/// Opens what an agent showed the user (`web show_link`, a path in its message), checked again
/// right before, since it may have changed since the agent showed it: a document with the
/// default handler, a folder in the file manager, and a file a desktop would run never: its
/// folder opens with it selected (`reveal`). Anything else opens nothing, and a failure toast
/// says why.
pub fn shown(
    opener: &Opener,
    reveal: &Opener,
    target: &str,
    fragment: Option<&str>,
    cx: &mut gpui_kit::App,
) {
    use flottille_core::shown::Opening;
    match flottille_core::shown::opening(target) {
        Ok(Opening::Open) => match at_anchor(Path::new(target), fragment) {
            Some(address) => opener(Path::new(&address)),
            None => opener(Path::new(target)),
        },
        Ok(Opening::Folder) => opener(Path::new(target)),
        Ok(Opening::Reveal(_)) => reveal(Path::new(target)),
        Err(why) => gpui_design_system::toast(
            gpui_design_system::Toast::failure(format!("Not opened: {why}")),
            cx,
        ),
    }
}

/// The `file://` address of the HTML file at `path` with `fragment` as its anchor, which the
/// handler opens at it (`/w/mock.html#screen-2`); `None` for no anchor, or a file that is no HTML
/// page, which takes none.
pub fn at_anchor(path: &Path, fragment: Option<&str>) -> Option<String> {
    let fragment = fragment.filter(|fragment| !fragment.is_empty())?;
    let html = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "html" | "htm" | "xhtml"));
    html.then(|| {
        format!(
            "{}#{}",
            file_address(path),
            percent_encoded(fragment.as_bytes())
        )
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_html_file_opens_at_its_anchor_and_another_file_without_it() {
        assert_eq!(
            super::at_anchor(std::path::Path::new("/w/mock up.html"), Some("screen-2")).as_deref(),
            Some("file:///w/mock%20up.html#screen-2")
        );
        assert_eq!(
            super::at_anchor(std::path::Path::new("/w/notes.md"), Some("intro")),
            None
        );
        assert_eq!(
            super::at_anchor(std::path::Path::new("/w/a.html"), None),
            None
        );
    }
}
