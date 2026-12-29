//! A system whose notifications Flottille does not send yet (macOS): none is shown, and it is said.

use super::{Hears, Outgoing, Shown};

const WHY: &str = "Flottille shows no notification of this system yet";

/// The desktop's notifications: none here.
pub struct Desktop {
    said: std::sync::Once,
}

impl Desktop {
    pub fn new() -> Desktop {
        Desktop {
            said: std::sync::Once::new(),
        }
    }

    pub fn why_not(&self) -> Option<String> {
        Some(WHY.to_owned())
    }

    pub fn sounds(&self) -> bool {
        false
    }

    pub async fn bus(&self) -> Option<String> {
        None
    }

    pub async fn connect(&self, _: &Hears) -> bool {
        self.said
            .call_once(|| eprintln!("flottille daemon: {WHY}: its window still tells the user"));
        false
    }

    pub async fn notify(&self, hears: &Hears, _: &Outgoing) -> Option<Shown> {
        self.connect(hears).await;
        None
    }

    pub async fn close(&self, _: &Shown) {}
}

/// Where a session bus would be: this system has none.
pub fn absent_bus_socket() -> Option<String> {
    Some("this system".to_owned())
}
