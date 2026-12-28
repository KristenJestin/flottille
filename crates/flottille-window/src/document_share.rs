//! A document leaves its page (`docs/documents.md`, "In the window"): Share copies it or saves it
//! as Markdown where the user says, or sends it (`document_send.rs`), the button by a passage selected quotes it to its agent, and
//! the one confirmation that removes a document, whichever list asked for it.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_design_system::{Dropdown, FloatingAction, Icon, Menu, MenuItem, Toast, space, toast};
use gpui_kit::{
    AppContext as _, AvailableSpace, Bounds, ClipboardItem, Context, ElementId, Entity,
    IntoElement, ParentElement, Pixels, Point, Render, SharedString, Styled, Subscription,
    WeakEntity, Window, canvas, div, point, px,
};

use crate::document_page::DocumentPage;
use crate::document_send::Subject;
use crate::documents::Document;
use crate::shell::Shell;

/// Share, its entries, and the confirmation of a file written over.
pub const SHARE: &str = "document-share";
pub const COPY: &str = "document-share-copy";
pub const SAVE: &str = "document-share-save";
pub const SEND: &str = "document-share-send";
pub const REPLACE: &str = "document-replace";
/// The button by the passage selected.
pub const ASK: &str = "document-ask";
/// The confirmation that a document is removed.
pub const REMOVAL: &str = "document-removal";

/// How wide Share's list is.
const LIST: Pixels = px(300.);
/// How far under a passage its button stands when there is no room over it.
const UNDER: Pixels = px(8.);

/// The menu of a row that is a document's: `<row>-menu`, its one entry `<row>-remove`.
pub(crate) fn row_menu(
    row: &str,
    remove: impl Fn(&mut gpui_kit::App) + 'static,
    cx: &mut Context<Menu>,
) -> Menu {
    Menu::new(
        ElementId::Name(format!("{row}-menu").into()),
        "Document actions",
        cx,
    )
    .danger(
        ElementId::Name(format!("{row}-remove").into()),
        "Remove…",
        move |_, cx| remove(cx),
    )
}

/// Share, at the right of the document's header.
pub struct Share {
    page: WeakEntity<DocumentPage>,
    open: bool,
    /// What is written over the file that is there once the user says so.
    over: Option<(PathBuf, String)>,
    /// The file last asked about, which the dialog says while it goes.
    asked: SharedString,
}

impl Share {
    pub fn new(page: WeakEntity<DocumentPage>) -> Self {
        Self {
            page,
            open: false,
            over: None,
            asked: SharedString::default(),
        }
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        self.open = !self.open;
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }

    /// The document's title and its text, what is not saved yet included.
    fn text(&self, cx: &gpui_kit::App) -> Option<(SharedString, String)> {
        self.page.upgrade()?.read(cx).shared(cx)
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        self.close(cx);
        if let Some((_, text)) = self.text(cx) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            toast(Toast::success("Copied as Markdown"), cx);
        }
    }

    /// Asks which ticket or pull request it goes to (`document_send.rs`).
    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close(cx);
        let Some(page) = self.page.upgrade() else {
            return;
        };
        let (Some((title, text)), Some((document, version))) =
            (self.text(cx), page.read(cx).listed(cx))
        else {
            return;
        };
        let this = cx.entity().downgrade();
        let subject = Subject {
            title,
            version,
            text,
            save: Rc::new(move |_, cx| {
                this.update(cx, |this, cx| this.save(cx)).ok();
            }),
        };
        let (machine, _) = page.read(cx).there();
        let session = page.read(cx).session_page();
        let shell = session
            .upgrade()
            .and_then(|session| session.read(cx).shell().upgrade());
        if let Some(shell) = shell {
            shell.update(cx, |shell, cx| {
                shell.send_document(subject, document.project, machine, window, cx)
            });
        }
    }

    /// Asks where, by the system's own dialog, then writes it there.
    fn save(&mut self, cx: &mut Context<Self>) {
        self.close(cx);
        let Some((title, text)) = self.text(cx) else {
            return;
        };
        let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
        let picked = cx.prompt_for_new_path(&home, Some(&file_name(&title)));
        cx.spawn(async move |this, cx| match picked.await {
            Ok(Ok(Some(path))) => {
                this.update(cx, |this, cx| this.write(path, text, false, cx))
                    .ok();
            }
            Ok(Err(why)) => cx.update(|cx| {
                toast(Toast::failure("Not saved").detail(why.to_string()), cx);
            }),
            // Closed without a choice.
            _ => {}
        })
        .detach();
    }

    /// Writes `text` in the file `to`: one that is there stays unless `over` says so.
    fn write(&mut self, to: PathBuf, text: String, over: bool, cx: &mut Context<Self>) {
        let written = cx.background_spawn(async move {
            let done = flottille_core::document::export(&to, &text, over);
            (done, to, text)
        });
        cx.spawn(async move |this, cx| {
            let (done, to, text) = written.await;
            this.update(cx, |this, cx| match done {
                Ok(()) => toast(
                    Toast::success(format!("Saved {}", name_of(&to)))
                        .detail(to.display().to_string()),
                    cx,
                ),
                Err(why) if why.kind() == ErrorKind::AlreadyExists => {
                    this.asked = name_of(&to).into();
                    this.over = Some((to, text));
                    cx.notify();
                }
                Err(why) => toast(
                    Toast::failure(format!("{} was not saved", name_of(&to)))
                        .detail(why.to_string()),
                    cx,
                ),
            })
            .ok();
        })
        .detach();
    }

    fn replace(&mut self, cx: &mut Context<Self>) {
        if let Some((to, text)) = self.over.take() {
            self.write(to, text, true, cx);
            cx.notify();
        }
    }

    fn keep(&mut self, cx: &mut Context<Self>) {
        self.over = None;
        cx.notify();
    }
}

impl Share {
    fn send_entry(&self, read: bool, cx: &Context<Self>) -> MenuItem {
        let entry = MenuItem::new(SEND, "Send to a ticket or a pull request…").leading(Icon::Send);
        let page = self.page.upgrade();
        // A session's goes by its machine, where its project is; a bot's by that of the project.
        let off = page.as_ref().and_then(|page| {
            let page = page.read(cx);
            let (document, _) = page.listed(cx)?;
            page.there().1.filter(|_| document.project.is_some())
        });
        let this = cx.entity().downgrade();
        match (read, off) {
            (false, _) => entry.disabled("Its text is being read"),
            (true, Some(off)) => entry.disabled(format!("{off}: it is sent from there")),
            (true, None) => entry.on_click(move |window, cx| {
                this.update(cx, |this, cx| this.send(window, cx)).ok();
            }),
        }
    }
}

impl Render for Share {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let read = self.text(cx).is_some();
        let entry = |entry: MenuItem, act: fn(&mut Share, &mut Context<Share>)| {
            let this = cx.entity().downgrade();
            match read {
                true => entry.on_click(move |_, cx| {
                    this.update(cx, act).ok();
                }),
                false => entry.disabled("Its text is being read"),
            }
        };
        let list = Dropdown::new(SHARE, "Share")
            .strong()
            .align(gpui_design_system::Align::End)
            .width(LIST)
            .open(self.open)
            .item(entry(
                MenuItem::new(COPY, "Copy as Markdown").leading(Icon::Copy),
                Share::copy,
            ))
            .item(entry(
                MenuItem::new(SAVE, "Save as Markdown…").leading(Icon::File),
                Share::save,
            ))
            .item(self.send_entry(read, cx));
        let this = cx.entity().downgrade();
        let list = list.on_toggle(move |_, cx| {
            this.update(cx, |this, cx| this.toggle(cx)).ok();
        });
        let (over, kept) = (cx.entity().downgrade(), cx.entity().downgrade());
        let question = format!("Replace {}?", self.asked);
        let confirm = crate::dialogs::confirm(REPLACE, question, self.over.is_some(), cx)
            .sentence("A file of that name is there already: what it holds is lost.")
            .action("Replace the file")
            .on_confirm(move |_, cx| {
                over.update(cx, |this, cx| this.replace(cx)).ok();
            })
            .on_cancel(move |_, cx| {
                kept.update(cx, |this, cx| this.keep(cx)).ok();
            });
        div().flex_none().child(list).child(confirm)
    }
}

/// `The week in app` as a file: `the-week-in-app.md`.
fn file_name(title: &str) -> String {
    match flottille_core::project::slug(title) {
        name if name.is_empty() => "document.md".to_owned(),
        name => format!("{name}.md"),
    }
}

fn name_of(file: &Path) -> String {
    let name = file.file_name().unwrap_or(file.as_os_str());
    name.to_string_lossy().into_owned()
}

/// The button by the passage selected in the text, which quotes it in the composer: drawn apart,
/// so that a selection draws nothing else again.
pub struct Ask {
    page: WeakEntity<DocumentPage>,
    _told: [Subscription; 2],
}

impl Ask {
    pub fn new(page: &Entity<DocumentPage>, cx: &mut Context<Self>) -> Self {
        let field = page.read(cx).field().cloned();
        let field = field.expect("a text that is read has its field");
        Self {
            _told: [
                cx.observe(&field, |_, _, cx| cx.notify()),
                cx.subscribe(&field, |_, _, _, cx| cx.notify()),
            ],
            page: page.downgrade(),
        }
    }
}

/// The point the button stands over, for a passage at `selected` of a text at `text`: over it, or
/// under it when there is no room.
fn stands(selected: Bounds<Pixels>, text: Bounds<Pixels>) -> Point<Pixels> {
    let height = crate::session::quote_height();
    let over = selected.top();
    let bottom = match over - height < text.top() {
        true => (selected.bottom() + UNDER + height).min(text.bottom() - space::SM),
        false => over,
    };
    point(selected.center().x, bottom)
}

impl Render for Ask {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let page = self.page.clone();
        // Placed once the text beside it is laid out, so that it moves in the frame its passage does.
        canvas(
            move |text, window, cx| {
                let (at, whom) = page.upgrade().map_or((None, String::new()), |page| {
                    let page = page.read(cx);
                    (page.asks_about(cx), page.whom())
                });
                let mut ask = FloatingAction::new(ASK, format!("Ask {whom} about this"))
                    .leading(Icon::Quote)
                    .at(at.map(|selected| stands(selected, text)))
                    .on_click(move |_, window, cx| {
                        let session = page.upgrade().map(|page| page.read(cx).session_page());
                        if let Some(session) = session {
                            session
                                .update(cx, |session, cx| session.quote_document(window, cx))
                                .ok();
                        }
                    })
                    .into_any_element();
                let room = window.viewport_size().map(AvailableSpace::Definite);
                ask.prepaint_as_root(point(px(0.), px(0.)), room, window, cx);
                ask
            },
            |_, mut ask, window, cx| ask.paint(window, cx),
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

/// The confirmation that a document is removed, for every list that offers it.
pub struct DocumentRemoval {
    shell: WeakEntity<Shell>,
    /// The document it is about, which its words keep while it goes.
    document: Option<Document>,
    asked: bool,
}

impl DocumentRemoval {
    pub fn new(shell: WeakEntity<Shell>, cx: &mut Context<Self>) -> Self {
        // Its machine goes off or is back while it is asked.
        cx.observe_global::<crate::machines::Unreached>(|_, cx| cx.notify())
            .detach();
        Self {
            shell,
            document: None,
            asked: false,
        }
    }

    pub fn is_open(&self) -> bool {
        self.asked
    }

    pub(crate) fn ask(&mut self, document: Document, cx: &mut Context<Self>) {
        self.document = Some(document);
        self.asked = true;
        cx.notify();
    }

    fn keep(&mut self, cx: &mut Context<Self>) {
        self.asked = false;
        cx.notify();
    }
}

impl Render for DocumentRemoval {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let document = self.document.as_ref();
        let title = document.map_or("", |document| document.title.as_str());
        let machine = document.and_then(|document| document.machine.as_deref());
        // It is removed there: a machine that is off cannot.
        let off = machine.and_then(|name| crate::machines::unreachable(name, cx));
        let off = off.map(|off| SharedString::from(format!("{}: it is removed there.", off.said)));
        let versions = match document.map_or(0, |document| document.version.number) {
            0 | 1 => "Its text goes",
            _ => "Its text and all its versions go",
        };
        let question = format!("Remove {}?", gpui_design_system::quoted_title(title));
        let (this, kept) = (cx.entity().downgrade(), cx.entity().downgrade());
        crate::dialogs::confirm(REMOVAL, question, self.asked, cx)
            .sentence(format!(
                "{versions}, for good. Its card in the conversation stays, and no longer opens."
            ))
            .action("Remove document")
            .refused(off)
            .on_confirm(move |window, cx| {
                let asked = this.update(cx, |this, cx| {
                    this.keep(cx);
                    this.document
                        .clone()
                        .map(|asked| (this.shell.clone(), asked))
                });
                if let Ok(Some((shell, document))) = asked {
                    shell
                        .update(cx, |shell, cx| shell.remove_document(document, window, cx))
                        .ok();
                }
            })
            .on_cancel(move |_, cx| {
                kept.update(cx, |this, cx| this.keep(cx)).ok();
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::size;

    #[test]
    fn a_title_makes_the_name_of_its_file() {
        assert_eq!(file_name("The week in app"), "the-week-in-app.md");
        assert_eq!(file_name("«»"), "document.md");
    }

    #[test]
    fn the_button_stands_over_the_passage_or_under_it_at_the_top() {
        let text = Bounds::new(point(px(0.), px(100.)), size(px(600.), px(500.)));
        let at = |top: f32| {
            let selected = Bounds::new(point(px(50.), px(top)), size(px(100.), px(20.)));
            stands(selected, text)
        };
        assert_eq!(at(300.), point(px(100.), px(300.)));
        assert!(at(105.).y > px(125.), "under it: {:?}", at(105.));
    }
}
