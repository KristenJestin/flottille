//! The pictures of a conversation read from the daemon, and a text opened whole.

use std::sync::Arc;

use gpui_design_system::{Toast, toast};
use gpui_kit::{Context, Entity};

use super::SessionPage;
use crate::actions::{Command, Picture};
use crate::conversation::Block;
use crate::text_viewer::TextViewer;

impl SessionPage {
    /// The text a chip or a card opened, large.
    pub fn text_viewer(&self) -> &Entity<TextViewer> {
        &self.text_viewer
    }

    /// Asks the daemon for the pictures the shown conversation names and has not read yet.
    pub(super) fn fetch_pictures(&mut self, cx: &mut Context<Self>) {
        let wanted: Vec<String> = self
            .conversation
            .read(cx)
            .blocks()
            .iter()
            .filter_map(|block| match block {
                Block::Message { images, .. } => Some(images.clone()),
                // What a connection's result carried is kept as a message's pictures are.
                Block::Steps { calls } => Some(
                    calls
                        .iter()
                        .flat_map(|call| call.pictures.iter().cloned())
                        .collect(),
                ),
                _ => None,
            })
            .flatten()
            .collect();
        // The pictures of a message that waits are the root's, shown while the root is.
        let queued = self.queued.read(cx);
        let waiting: Vec<String> = match self.shown == queued.session() {
            true => queued
                .messages()
                .iter()
                .flat_map(|m| m.pictures.clone())
                .collect(),
            false => Vec::new(),
        };
        let wanted: Vec<String> = wanted
            .into_iter()
            .chain(waiting)
            .filter(|name| !self.asked_pictures.contains(name))
            .collect();
        for name in wanted {
            self.asked_pictures.insert(name.clone());
            let (asks, session) = self.shown_there();
            asks.send(Command::Image { session, name });
        }
    }

    /// The click on the chip of a sent message's pasted text: its file is read back once (the
    /// daemon gives it as it gives a picture), and opens read-only.
    pub fn open_text(&mut self, file: &str, cx: &mut Context<Self>) {
        if let Some(text) = self.texts.get(file).cloned() {
            self.text_viewer.update(cx, |viewer, cx| {
                viewer.show(flottille_core::pasted::NAME, &text, cx)
            });
            return;
        }
        self.text_wanted = Some(file.to_owned());
        let (asks, session) = self.shown_there();
        let name = file.to_owned();
        asks.send(Command::Image { session, name });
    }

    /// A picture read back from the daemon: the rows that show it draw it. A pasted text comes
    /// the same way, and opens if it is the one asked for.
    pub fn picture_read(&mut self, name: String, image: Option<Picture>, cx: &mut Context<Self>) {
        let wanted = self.text_wanted.as_deref() == Some(name.as_str());
        let Some(image) = image else {
            if wanted {
                self.text_wanted = None;
                toast(Toast::failure("The text could not be opened"), cx);
            }
            return;
        };
        if image.mime == "text/plain" {
            let text: Arc<str> = String::from_utf8_lossy(&image.bytes).into();
            self.texts.insert(name, text.clone());
            if wanted {
                self.text_wanted = None;
                self.text_viewer.update(cx, |viewer, cx| {
                    viewer.show(flottille_core::pasted::NAME, &text, cx)
                });
            }
            return;
        }
        let Some(format) = gpui_kit::ImageFormat::from_mime_type(&image.mime) else {
            return;
        };
        let picture = Arc::new(gpui_kit::Image::from_bytes(format, image.bytes));
        self.pictures.insert(name.clone(), picture.clone());
        self.queued
            .update(cx, |queued, cx| queued.picture_read(&name, picture, cx));
        let rows = self.conversation.read(cx).rows.clone();
        for row in rows {
            let shows = match &*row.read(cx).block {
                Block::Message { images, .. } => images.contains(&name),
                Block::Steps { calls } => calls.iter().any(|call| call.pictures.contains(&name)),
                _ => false,
            };
            if shows {
                row.update(cx, |_, cx| cx.notify());
            }
        }
    }

    /// How many pictures of the shown conversation are read.
    pub fn pictures_read(&self) -> usize {
        self.pictures.len()
    }
}
