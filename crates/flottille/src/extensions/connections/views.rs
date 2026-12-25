//! What the window shows of the browsers the agents drive (#1691, `docs/extensions.md`, "The
//! browser in the window"): one card per browser of a connection that is open, with its page's
//! title and address, whether it is shown or headless, and a small picture of it. The daemon takes
//! the picture itself, through the server it already drives (`client::looked`), never through
//! any port of the browser's (it has none). The cards live in memory: a browser that
//! closes takes its card with it, and a daemon that starts has none.
//!
//! A card belongs to the sessions whose agents used the browser: a session's rail lists its own
//! (`connection.browsers {tree}`), and each root's summary says how many (`tree::summary`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::place::Place;

/// The width of a card's picture, in pixels: light enough to cross the link after every action
/// (a JPEG of about 19 KB, `docs/extensions.md`).
pub const WIDTH: u32 = 480;
/// The JPEG quality of a card's picture.
const QUALITY: u8 = 70;

/// One browser open, as the window shows it.
#[derive(Clone, Debug, Default)]
pub struct Card {
    /// The browser of the connection it is: `default`, its first, or a session an agent named
    /// (`adapters::session_of`).
    pub session: String,
    pub title: String,
    pub url: String,
    /// Whether its window is on the screen (`headed`), else headless; `None` for a session of
    /// its own, whose mode the server does not know and which it cannot switch.
    pub shown: Option<bool>,
    /// Its picture, a JPEG, base64; none until the first is taken (a session of its own has
    /// none: the daemon drives the server's alone).
    pub picture: Option<String>,
    pub size: Option<(u32, u32)>,
    /// When its picture last changed, and after what (`after open`).
    pub changed_at: Option<u64>,
    pub why: Option<String>,
    /// The agents that used it, and their roots: the sessions it belongs to.
    pub agents: BTreeSet<String>,
    pub roots: BTreeSet<String>,
    /// Where its last agent worked: what masks its title and its address.
    pub place: Option<Place>,
    /// What the last switch between shown and headless did not carry across, said in the view.
    pub lost: Option<String>,
    /// Its larger view is live (#1734): a browser of Playwright MCP's. Agent-browser's shows its
    /// pictures.
    pub live: bool,
    /// Its tabs, in the browser's order (#1801): each page the agent has open, the one it acts
    /// in marked `current`. The card's own title, address and picture are the current tab's.
    /// None for agent-browser's, whose view is one page.
    pub tabs: Vec<Tab>,
    /// The page each session last acted in, by its root (#1937): agent-browser's card is the page
    /// its browser has active, which after another session's action is that session's tab.
    pub pages: BTreeMap<String, Page>,
    /// The id the next tab opened takes.
    next_tab: u64,
    /// Its opening was said (`connection.browser` with `listed`).
    announced: bool,
}

/// The page a session last acted in, as its card shows it (`Card::pages`).
#[derive(Clone, Debug, Default)]
pub struct Page {
    pub title: String,
    pub url: String,
    pub picture: Option<String>,
    pub size: Option<(u32, u32)>,
    pub changed_at: Option<u64>,
    pub why: Option<String>,
}

impl Page {
    /// The page `card` shows now.
    pub fn of(card: &Card) -> Page {
        Page {
            title: card.title.clone(),
            url: card.url.clone(),
            picture: card.picture.clone(),
            size: card.size,
            changed_at: card.changed_at,
            why: card.why.clone(),
        }
    }
}

/// A tab of a browser, as the window shows it: its own card under its browser's line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tab {
    /// Its id, the daemon's own, kept while the tab is open: Playwright MCP numbers its tabs by
    /// their place, which moves when one before closes.
    pub id: u64,
    pub title: String,
    pub url: String,
    /// The agent acts in it now.
    pub current: bool,
    pub picture: Option<String>,
    pub size: Option<(u32, u32)>,
    pub changed_at: Option<u64>,
    pub why: Option<String>,
    /// The address the daemon last tried to picture it at, in the background: a picture that
    /// failed or came blank is not tried again until the tab is at another address.
    pub tried: Option<String>,
}

impl Tab {
    fn json(&self) -> Value {
        json!({
            "id": self.id,
            "title": self.title,
            "url": self.url,
            "current": self.current,
            "picture": self.picture,
            "width": self.size.map(|(width, _)| width),
            "height": self.size.map(|(_, height)| height),
            "changed_at": self.changed_at,
            "why": self.why,
        })
    }
}

/// A tab as the server lists it: its address, its title, and whether it is the current one.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub url: String,
    pub title: String,
    pub current: bool,
    /// The id the server's own page object carries (the daemon's mark on it, `client`): the same
    /// page whatever closed or opened around it. `None` when it could not be read.
    pub id: Option<u64>,
}

/// The tabs `listed` given the ids of `before`, the card's tabs at the last look: a tab keeps its
/// id, its picture and when it changed. A tab the server marked (`Listed::id`) is the tab of that
/// id, whatever closed and opened between two looks; without the marks, by their places: Playwright adds a tab at the end of its list and takes a
/// closed one out of it: with as many tabs as before each is the one at its place (one that moved
/// to another address navigated); with fewer, those before whose address none listed at their
/// place has are the ones that closed; with more, the new ones are those past the end.
pub fn matched(before: &[Tab], listed: Vec<Listed>, next: &mut u64) -> Vec<Tab> {
    if !listed.is_empty() && listed.iter().all(|tab| tab.id.is_some()) {
        return listed
            .into_iter()
            .map(|tab| {
                let id = tab.id.unwrap_or_default();
                *next = (*next).max(id);
                let old = before.iter().find(|old| old.id == id).cloned();
                renewed(
                    old.unwrap_or(Tab {
                        id,
                        ..Tab::default()
                    }),
                    tab,
                )
            })
            .collect();
    }
    let mut closed = before.len().saturating_sub(listed.len());
    let mut kept = before.iter().peekable();
    listed
        .into_iter()
        .map(|tab| {
            while closed > 0
                && let Some(old) = kept.peek()
                && old.url != tab.url
            {
                kept.next();
                closed -= 1;
            }
            let matched = match kept.next() {
                Some(old) => old.clone(),
                None => {
                    *next += 1;
                    Tab {
                        id: *next,
                        ..Tab::default()
                    }
                }
            };
            renewed(matched, tab)
        })
        .collect()
}

/// The tab `old` as `now` lists it: another address is another page, whose picture is no longer
/// that tab's.
fn renewed(mut old: Tab, now: Listed) -> Tab {
    if old.url != now.url {
        old.picture = None;
        old.size = None;
    }
    old.url = now.url;
    old.title = now.title;
    old.current = now.current;
    old
}

impl Card {
    /// Its tabs as `listed` says them now, each keeping its id.
    pub fn listed(&mut self, listed: Vec<Listed>) {
        self.tabs = matched(&self.tabs, listed, &mut self.next_tab);
    }

    /// The tab the agent acts in.
    pub fn current_tab(&mut self) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| tab.current)
    }

    /// The place of the tab `id` among the browser's pages at the last look, and its address:
    /// what the live view's helper finds its page by.
    pub fn tab_where(&self, id: u64) -> Option<(usize, String)> {
        let at = self.tabs.iter().position(|tab| tab.id == id)?;
        Some((at, self.tabs[at].url.clone()))
    }

    pub fn json(&self, name: &str) -> Value {
        json!({
            "name": name,
            "session": self.session,
            "title": self.title,
            "url": self.url,
            "shown": self.shown,
            "picture": self.picture,
            "width": self.size.map(|(width, _)| width),
            "height": self.size.map(|(_, height)| height),
            "changed_at": self.changed_at,
            "why": self.why,
            "lost": self.lost,
            "live": self.live,
            "tabs": self.tabs.iter().map(Tab::json).collect::<Vec<_>>(),
            "agents": self.agents,
            "roots": self.roots,
        })
    }
}

/// What masks the words of a page: of the daemon's secrets, and of those of the place its last agent
/// worked in, read once, off the runtime's thread.
pub struct Masking(Option<Result<crate::mcp::Masks, String>>);

impl Masking {
    pub async fn read(place: Option<Place>) -> Masking {
        match place {
            Some(place) => Masking(Some(crate::mcp::Masks::read(&place).await)),
            None => Masking(None),
        }
    }

    /// `text` masked, or why it cannot be shown when the place does not answer.
    pub fn text(&self, text: &str) -> String {
        match &self.0 {
            Some(Ok(masks)) => masks.text(text),
            Some(Err(why)) => crate::mcp::unshown(why),
            None => flottille_core::secrets::mask(text, &std::env::vars_os().collect()),
        }
    }
}

/// The cards of every connection, by connection and session.
#[derive(Default)]
pub struct Views {
    cards: Mutex<BTreeMap<String, BTreeMap<String, Card>>>,
}

impl Views {
    /// The card of `session` of the connection `name`, as `change` leaves it, made if there was
    /// none; whether anything the window shows changed.
    pub fn change(&self, name: &str, session: &str, change: impl FnOnce(&mut Card)) -> bool {
        let mut cards = self.cards.lock().unwrap();
        let of = cards.entry(name.to_owned()).or_default();
        // A card that was just made is a change: it unfolds in the window.
        let made = !of.contains_key(session);
        let card = of.entry(session.to_owned()).or_insert_with(|| Card {
            session: session.to_owned(),
            ..Card::default()
        });
        let before = card.json(name);
        change(card);
        made || before != card.json(name)
    }

    /// Marks the card said open: whether it was not yet.
    fn announce(&self, name: &str, session: &str) -> bool {
        let mut cards = self.cards.lock().unwrap();
        let Some(card) = cards.get_mut(name).and_then(|cards| cards.get_mut(session)) else {
            return false;
        };
        !std::mem::replace(&mut card.announced, true)
    }

    pub fn card(&self, name: &str, session: &str) -> Option<Card> {
        self.cards.lock().unwrap().get(name)?.get(session).cloned()
    }

    /// The cards of the connection `name`.
    pub fn of(&self, name: &str) -> Vec<Card> {
        self.cards
            .lock()
            .unwrap()
            .get(name)
            .map(|cards| cards.values().cloned().collect())
            .unwrap_or_default()
    }

    /// Every card, by connection.
    pub fn all(&self) -> Vec<(String, Card)> {
        let cards = self.cards.lock().unwrap();
        cards
            .iter()
            .flat_map(|(name, cards)| cards.values().map(|card| (name.clone(), card.clone())))
            .collect()
    }

    /// The connection's cards of agent-browser's sessions not in `open`, its server's own
    /// (`default`) kept: they closed.
    pub fn keep_sessions(&self, name: &str, open: &[String]) -> Vec<Card> {
        let mut cards = self.cards.lock().unwrap();
        let Some(of) = cards.get_mut(name) else {
            return Vec::new();
        };
        let gone: Vec<String> = of
            .keys()
            .filter(|session| *session != "default" && !open.contains(session))
            .cloned()
            .collect();
        gone.iter()
            .filter_map(|session| of.remove(session))
            .collect()
    }

    /// The card of `session` of the connection `name`, removed: that browser closed.
    pub fn removed(&self, name: &str, session: &str) -> Option<Card> {
        let mut cards = self.cards.lock().unwrap();
        let of = cards.get_mut(name)?;
        let card = of.remove(session);
        if of.is_empty() {
            cards.remove(name);
        }
        card
    }

    /// Every card of the connection `name`, removed: its browser closed.
    pub fn closed(&self, name: &str) -> Vec<Card> {
        self.cards
            .lock()
            .unwrap()
            .remove(name)
            .map(|cards| cards.into_values().collect())
            .unwrap_or_default()
    }
}

/// `connection.browser`: a card of the connection `name` opened, changed or closed (`open`), for
/// the sessions of its roots; `listed` when it opened or closed, which changes how many a
/// session's row counts.
pub fn changed(daemon: &Daemon, name: &str, card: &Card, open: bool) {
    let listed = !open
        || daemon
            .extensions
            .connections
            .views
            .announce(name, &card.session);
    // An agent of it, as every event of a session names one: the ghost another machine keeps of
    // its session sends its view again, the count on its row with it.
    let agent = card.agents.iter().next();
    let data = json!({"agent": agent, "name": name, "session": card.session, "open": open,
        "shown": card.shown, "listed": listed, "roots": card.roots, "agents": card.agents});
    if let Err(error) = daemon.emit("connection.browser", data) {
        eprintln!("flottille daemon: connection {name}: {error}");
    }
}

/// Every card of the connection `name` gone with its browser, each said.
pub fn all_closed(daemon: &Daemon, name: &str) {
    for card in daemon.extensions.connections.views.closed(name) {
        changed(daemon, name, &card, false);
    }
}

/// Whether a screenshot (`bytes`) is of one colour, a page that has not painted yet (#1799): a
/// picture that does not decode is none.
pub fn blank(bytes: &[u8]) -> bool {
    flottille_core::images::one_colour(bytes)
}

/// A screenshot (`bytes`, any type the `image` crate reads) made a card's picture: [`WIDTH`]
/// pixels wide at most, never enlarged, a JPEG in base64, and its size.
pub fn thumbnail(bytes: &[u8]) -> Option<(String, (u32, u32))> {
    use base64::Engine as _;
    let (jpeg, size) = flottille_core::images::small_jpeg(bytes, WIDTH, QUALITY)?;
    Some((base64::engine::general_purpose::STANDARD.encode(jpeg), size))
}

/// `connection.browsers {tree?}`: the cards open, those of the session of the root `tree` alone
/// when it is given.
pub fn list(daemon: &Daemon, params: &Value) -> Value {
    let tree = params["tree"].as_str();
    let browsers: Vec<Value> = daemon
        .extensions
        .connections
        .views
        .all()
        .into_iter()
        .filter(|(_, card)| tree.is_none_or(|root| card.roots.contains(root)))
        .filter_map(|(name, card)| of_session(daemon, &name, card, tree))
        .collect();
    json!({"browsers": browsers})
}

/// How many browsers the session of the root `root` has open: those where it has a tab.
pub fn count_for(daemon: &Daemon, root: &str) -> usize {
    list(daemon, &json!({"tree": root}))["browsers"]
        .as_array()
        .map_or(0, Vec::len)
}

/// The card of the connection `name` as the session of the root `tree` sees it (#1937): its own
/// tabs alone, and its children's, each tab with the agents of that session that acted in it
/// (`agents`), the one an agent of it acts in `current`, the card's own page that one; none when
/// it has no tab there. Every tab, each with all its agents, for no session (Settings).
/// agent-browser's cards list no tabs: one is the session's when it has a tab in that session of
/// agent-browser's. A browser whose tabs were never told apart by their ids is every session's
/// whose agents used it, as before.
fn of_session(daemon: &Daemon, name: &str, mut card: Card, tree: Option<&str>) -> Option<Value> {
    let agent_browser = super::client::drives_agent_browser(daemon, name);
    let known = match agent_browser {
        true => super::client::tab_owners(
            daemon,
            (name, super::adapters::FIRST_SESSION),
            &card.session,
        ),
        false => super::client::tab_owners(daemon, (name, &card.session), ""),
    };
    // Its tabs never told apart (a server that does not list them, a session agent-browser
    // opened with no action in its tabs): the card is the sessions' whose agents used it.
    let Some((owners, last)) = known else {
        return Some(card.json(name));
    };
    let mut roots: BTreeMap<String, String> = BTreeMap::new();
    let mut of_tree = |agents: &BTreeSet<String>| -> BTreeSet<String> {
        let Some(tree) = tree else {
            return agents.clone();
        };
        agents
            .iter()
            .filter(|agent| {
                roots
                    .entry((*agent).clone())
                    .or_insert_with(|| crate::tree::root_of(daemon, agent))
                    == tree
            })
            .cloned()
            .collect()
    };
    if agent_browser {
        let agents: BTreeSet<String> = owners.values().flat_map(&mut of_tree).collect();
        if tree.is_some() && agents.is_empty() {
            return None;
        }
        if let Some(page) = tree.and_then(|root| card.pages.get(root)).cloned() {
            card.title = page.title;
            card.url = page.url;
            card.picture = page.picture.or(card.picture);
            card.size = page.size.or(card.size);
            card.changed_at = page.changed_at;
            card.why = page.why;
        }
        let mut value = card.json(name);
        value["owners"] = json!(agents);
        return Some(value);
    }
    let mut agents_of: BTreeMap<u64, BTreeSet<String>> = BTreeMap::new();
    for tab in &card.tabs {
        let agents = owners
            .get(&tab.id.to_string())
            .map(&mut of_tree)
            .unwrap_or_default();
        agents_of.insert(tab.id, agents);
    }
    if let Some(tree) = tree {
        card.tabs.retain(|tab| {
            agents_of
                .get(&tab.id)
                .is_some_and(|agents| !agents.is_empty())
        });
        if card.tabs.is_empty() {
            return None;
        }
        // The tab each agent of the session acts in, its root's first: the card's own page.
        let acting: Vec<u64> = last
            .iter()
            .filter(|(agent, _)| agents_of.values().any(|agents| agents.contains(*agent)))
            .map(|(agent, id)| (agent != tree, id))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .filter_map(|(_, id)| id.parse().ok())
            .collect();
        let had = card.tabs.iter().find(|tab| tab.current).map(|tab| tab.id);
        for tab in &mut card.tabs {
            tab.current = acting.contains(&tab.id) || (acting.is_empty() && had == Some(tab.id));
        }
        let lead = acting
            .iter()
            .find_map(|id| card.tabs.iter().find(|tab| tab.id == *id))
            .or_else(|| card.tabs.iter().find(|tab| tab.current))
            .or(card.tabs.first())
            .cloned();
        if let Some(lead) = lead {
            card.title = lead.title;
            card.url = lead.url;
            if lead.picture.is_some() {
                card.picture = lead.picture;
                card.size = lead.size;
            }
            card.changed_at = lead.changed_at.or(card.changed_at);
            card.why = lead.why.or(card.why);
        }
    }
    let mut value = card.json(name);
    if let Some(tabs) = value["tabs"].as_array_mut() {
        for (tab, of) in tabs.iter_mut().zip(&card.tabs) {
            tab["agents"] = json!(agents_of.get(&of.id).cloned().unwrap_or_default());
        }
    }
    Some(value)
}

/// What a switch between shown and headless says it did not carry across: what the page held in
/// itself, and, when the visit's own state could not be saved, that too.
pub fn lost(carried: bool) -> String {
    match carried {
        true => "Switching started the browser again: a form not sent and the page's history \
                 did not come across; the sign-ins and this visit's session did."
            .to_owned(),
        false => "Switching started the browser again: a form not sent, the page's history and \
                  this visit's session did not come across; the sign-ins did."
            .to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let picture = image::RgbImage::from_pixel(width, height, image::Rgb([200, 30, 30]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        picture
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    #[test]
    fn a_large_screenshot_becomes_a_small_jpeg_of_its_aspect() {
        let (picture, size) = thumbnail(&png(1280, 720)).unwrap();
        assert_eq!(size, (WIDTH, 270));
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(picture)
            .unwrap();
        assert_eq!(&bytes[..2], &[0xFF, 0xD8], "a JPEG");
    }

    #[test]
    fn a_small_screenshot_is_never_enlarged() {
        assert_eq!(thumbnail(&png(2, 1)).unwrap().1, (2, 1));
        assert!(thumbnail(b"not a picture").is_none());
    }

    #[test]
    fn a_picture_of_one_colour_is_blank() {
        assert!(blank(&png(64, 36)));
        let mut painted = image::RgbImage::from_pixel(64, 36, image::Rgb([255, 255, 255]));
        painted.put_pixel(10, 10, image::Rgb([20, 20, 20]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        painted
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        assert!(!blank(&bytes.into_inner()));
        assert!(!blank(b"not a picture"));
    }

    fn listed(tabs: &[(&str, bool)]) -> Vec<Listed> {
        tabs.iter()
            .map(|(url, current)| Listed {
                url: (*url).to_owned(),
                title: String::new(),
                current: *current,
                id: None,
            })
            .collect()
    }

    #[test]
    fn a_tab_keeps_its_id_while_others_open_and_close() {
        let mut next = 0;
        let one = matched(&[], listed(&[("a", true)]), &mut next);
        let two = matched(&one, listed(&[("a", false), ("b", true)]), &mut next);
        assert_eq!(two[0].id, one[0].id);
        assert_ne!(two[1].id, one[0].id);
        let three = matched(
            &two,
            listed(&[("a", false), ("b", false), ("c", true)]),
            &mut next,
        );
        // The first closed: the others keep theirs.
        let left = matched(&three, listed(&[("b", false), ("c", true)]), &mut next);
        assert_eq!(
            left.iter().map(|tab| tab.id).collect::<Vec<_>>(),
            vec![three[1].id, three[2].id]
        );
        // The one in the middle closed.
        let left = matched(&three, listed(&[("a", false), ("c", true)]), &mut next);
        assert_eq!(
            left.iter().map(|tab| tab.id).collect::<Vec<_>>(),
            vec![three[0].id, three[2].id]
        );
    }

    #[test]
    fn a_tab_the_server_marked_keeps_its_id_when_one_closes_and_one_opens_between_looks() {
        let marked = |tabs: &[(&str, u64)]| -> Vec<Listed> {
            tabs.iter()
                .map(|(url, id)| Listed {
                    url: (*url).to_owned(),
                    title: String::new(),
                    current: false,
                    id: Some(*id),
                })
                .collect()
        };
        let mut next = 0;
        let mut two = matched(&[], marked(&[("a", 1), ("b", 2)]), &mut next);
        two[1].picture = Some("b's".into());
        // The first closed and a third opened: as many tabs, none of them given another's id.
        let after = matched(&two, marked(&[("b", 2), ("c", 3)]), &mut next);
        assert_eq!(
            after.iter().map(|tab| tab.id).collect::<Vec<_>>(),
            vec![2, 3]
        );
        assert_eq!(after[0].picture.as_deref(), Some("b's"));
        assert_eq!(after[1].picture, None);
        assert_eq!(next, 3);
    }

    #[test]
    fn a_tab_that_navigates_keeps_its_id_and_loses_its_picture() {
        let mut next = 0;
        let mut one = matched(&[], listed(&[("a", true)]), &mut next);
        one[0].picture = Some("picture".into());
        let moved = matched(&one, listed(&[("b", true)]), &mut next);
        assert_eq!(moved[0].id, one[0].id);
        assert_eq!(moved[0].picture, None);
        let same = matched(&one, listed(&[("a", true)]), &mut next);
        assert_eq!(same[0].picture.as_deref(), Some("picture"));
    }

    fn count_of(views: &Views, root: &str) -> usize {
        views
            .all()
            .iter()
            .filter(|(_, card)| card.roots.contains(root))
            .count()
    }

    #[test]
    fn a_card_belongs_to_the_sessions_of_its_roots() {
        let views = Views::default();
        assert!(views.change("browser", "default", |card| {
            card.roots.insert("root-1".into());
        }));
        assert!(!views.change("browser", "default", |_| {}));
        assert_eq!(count_of(&views, "root-1"), 1);
        assert_eq!(count_of(&views, "root-2"), 0);
        views.change("browser", "work", |card| {
            card.roots.insert("root-1".into());
        });
        assert_eq!(count_of(&views, "root-1"), 2);
        // A card that closed leaves; the other stays until its browser closes.
        assert!(views.removed("browser", "work").is_some());
        assert_eq!(count_of(&views, "root-1"), 1);
        assert_eq!(views.closed("browser").len(), 1);
        assert_eq!(count_of(&views, "root-1"), 0);
    }
}
