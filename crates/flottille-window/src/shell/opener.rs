//! What opens outside the window: a link, an address, a file, a tunnel to another machine.

use gpui_kit::Context;

use super::Shell;
use crate::actions::Command;
use crate::open::Opener;

/// What "Ended" says of a runner that is off.
pub(super) fn off_line(machine: &crate::machines::Machine) -> String {
    off_words(&machine.name, &machine.state_words())
}

pub(super) fn off_words(machine: &str, state: &str) -> String {
    format!("{machine} is {state}: its ended sessions are not listed")
}

/// Whether what an agent showed is an address of the web, not a file.
pub(super) fn is_address(target: &str) -> bool {
    target.starts_with("http://") || target.starts_with("https://")
}

impl Shell {
    /// How this window signs what only the user's device may ask, rather than with the process's
    /// signer (`link::sign_with`): a window of its own device, as a test's two machines have.
    pub fn sign_with(&mut self, sign: crate::link::Sign) {
        self.actions.sign_with(sign.clone());
        for pages in self.sides.values_mut() {
            pages.actions.sign_with(sign.clone());
        }
        self.sign = Some(sign);
    }

    /// What opens a folder in the user's editor, for the session pages opened from now on.
    /// A program is then shown by opening its folder with it (until [`Shell::set_reveal`]), so
    /// that nothing given an opener of its own reaches the system's file manager.
    pub fn set_opener(&mut self, opener: Opener) {
        self.follow.opener = opener.clone();
        for pages in self.sides.values_mut() {
            pages.follow.opener = opener.clone();
        }
        let folder = opener.clone();
        self.set_reveal(std::sync::Arc::new(move |file: &std::path::Path| {
            if let Some(parent) = file.parent() {
                folder(parent)
            }
        }));
    }

    /// What shows a file in its folder, selected, for the session pages opened from now on: a
    /// program an agent showed, which a click never runs.
    pub fn set_reveal(&mut self, reveal: Opener) {
        self.follow.reveal = reveal.clone();
        for pages in self.sides.values_mut() {
            pages.follow.reveal = reveal.clone();
        }
    }

    /// Opens a file of this machine with the system's default handler: a copy of another
    /// machine's file the window wrote (`crate::shown_files`).
    pub fn open_local(&self, path: &std::path::Path) {
        (self.follow.opener)(path);
    }

    /// [`Shell::open_local`], an HTML file at the anchor a link of a message named
    /// (`open::at_anchor`).
    pub fn open_local_at(&self, path: &std::path::Path, fragment: Option<&str>) {
        crate::open::copy(&self.follow.opener, &self.follow.reveal, path, fragment);
    }

    /// Opens a link (a pull request) with the system's default handler.
    pub fn open_link(&self, url: &str) {
        (self.follow.opener)(std::path::Path::new(url));
    }

    /// Opens an address of the machine shown, with the system's default handler: this machine's
    /// own as it is. On another machine, an address of that machine itself (a run's, or a
    /// `localhost` link) opens through a tunnel, then the handler is given the local address; one
    /// of the web opens as it is; a path of that machine opens nowhere here (`docs/remote.md`,
    /// "Tunnels"). `run` is the run whose address it is, when the row knows it.
    pub fn open_address(&mut self, run: Option<&str>, url: &str, cx: &mut Context<Self>) {
        let machine = self.front.clone();
        self.open_address_on(machine, run, url, cx);
    }

    /// [`Shell::open_address`] for an address of `machine` (`None`: this one), whichever machine
    /// the page shows: a browser of a child of the page's tree on a third machine (#1937).
    pub fn open_address_on(
        &mut self,
        machine: Option<String>,
        run: Option<&str>,
        url: &str,
        cx: &mut Context<Self>,
    ) {
        use crate::tunnels::{Ask, Tunnels, failed};
        let Some(machine) = machine else {
            self.open_link(url);
            return;
        };
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            failed(&format!("{url} is a file of {machine}"), cx);
            return;
        }
        if !flottille_core::address::is_local(url) {
            self.open_link(url);
            return;
        }
        let port = flottille_core::address::local_port(url);
        // A link has no run: it names a port, and the machine's runs say which one serves it.
        let (run, port) = match (run, port) {
            (Some(run), _) => (Some(run.to_owned()), None),
            (None, Some(port)) => (None, Some(port)),
            (None, None) => {
                failed(
                    &format!(
                        "{url} names no port, so nothing of {machine} can be reached through it"
                    ),
                    cx,
                );
                return;
            }
        };
        let ask = Ask {
            machine,
            run,
            port,
            url: url.to_owned(),
        };
        let held = cx.global::<Tunnels>();
        if let Some(tunnel) = held.reaching(&ask) {
            let local = flottille_core::address::through(url, tunnel.local_port);
            (self.follow.opener)(std::path::Path::new(&local));
            return;
        }
        if held.is_opening(&ask) {
            return;
        }
        cx.global_mut::<Tunnels>().begin(ask.clone());
        self.perform(Command::TunnelOpen(ask));
    }

    /// Opens what an agent showed (`show_link`) after the checks Open makes: of this machine, as
    /// it is; of another, through [`Shell::open_address`].
    pub fn open_shown(&mut self, target: &str, cx: &mut Context<Self>) {
        self.open_shown_at(target, None, self.front.clone(), cx)
    }

    /// [`Shell::open_shown`] for what a session of `machine` (`None`: this one) showed, an HTML
    /// file of this machine at the anchor a link of a message named.
    pub fn open_shown_at(
        &mut self,
        target: &str,
        fragment: Option<&str>,
        machine: Option<String>,
        cx: &mut Context<Self>,
    ) {
        match machine {
            None => crate::open::shown(
                &self.follow.opener,
                &self.follow.reveal,
                target,
                fragment,
                cx,
            ),
            Some(machine) => self.open_address_on(Some(machine), None, target, cx),
        }
    }

    /// Closes one of the tunnels the window holds; its connection says when it is closed.
    pub fn close_tunnel(&mut self, tunnel: &str, _cx: &mut Context<Self>) {
        self.perform(Command::TunnelClose {
            tunnel: tunnel.to_owned(),
        });
    }

    /// What a connection that holds a tunnel said: the local address is opened once it is open, a
    /// failure is a toast with its reason, an ended tunnel leaves its row.
    pub(super) fn tunnel_news(&mut self, news: crate::tunnels::News, cx: &mut Context<Self>) {
        use crate::tunnels::{News, Tunnels, failed};
        match news {
            News::Opened { ask, tunnel } => {
                let local = flottille_core::address::through(&ask.url, tunnel.local_port);
                cx.global_mut::<Tunnels>().opened(&ask, tunnel);
                (self.follow.opener)(std::path::Path::new(&local));
            }
            News::Refused { ask, why } => {
                cx.global_mut::<Tunnels>().refused(&ask);
                failed(&why, cx);
            }
            News::Closed { tunnel, .. } => cx.global_mut::<Tunnels>().closed(&tunnel),
            News::NotClosed { why } => {
                gpui_design_system::toast(
                    gpui_design_system::Toast::failure(format!("Not closed: {why}")),
                    cx,
                );
            }
        }
    }
}
