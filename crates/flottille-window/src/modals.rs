//! The window's one host of dialogs (#1018, `docs/design.md` §10): a dialog opens over the page it
//! is asked from, whichever page that is. A dialog is a form or a review that belongs to a
//! section (the vault's entry, a connection's server, its review) or a view of its own (an
//! agent's request); the host draws every one of them above the page, in the order they were
//! opened, so that a dialog that opens another has it stacked over it. Each is the kit's `Modal`,
//! which fades and rises when it opens and the other way when it closes, over a scrim of its own;
//! Escape and Cancel close the top one (the window's root asks the kit for the topmost open
//! overlay), and the focus goes back to the one below, where the user was.
//!
//! The host is also what gives the focus back once a dialog closes (#2175), of those it draws and
//! of those a page draws in its own view (a confirmation of one of its rows): it hears of each from
//! `dialogs.rs`, notes what has the focus before each press and key ([`Modals::note`]), since the
//! press that opens a dialog or its menu takes the focus first, and gives it back to that. None is
//! drawn as a child of the shell beside it (`tests/window_rules.rs`).
//!
//! A dialog keeps the state of its form where it always was (its section's entity: the fields,
//! what the daemon answered), and says whether it is open; the host holds the order and draws.
//! Opening is `Modals::open`, called by whatever fills the form: a page's button and a request's
//! Edit go through the same call, whichever page is shown.

use std::cell::Cell;
use std::rc::Rc;

use gpui_design_system::{Modal, keys_held};
use gpui_kit::{
    AnyView, AnyWeakEntity, AnyWindowHandle, App, AppContext as _, Context, ElementId, Entity,
    EntityId, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Window, div,
};

use crate::dialogs::{self, Change};
use crate::shell::Selection;

/// What gives a dialog's focus handle, when it has a field to take the focus.
type Focus = Rc<dyn Fn(&App) -> Option<FocusHandle>>;

/// How a dialog is drawn: the view that holds it and the answers about its state.
struct Slot {
    /// The id of its modal: what a test and `Modals::open` name it by.
    id: &'static str,
    /// The entity it belongs to: gone with it ([`Modals::forget`]).
    owner: EntityId,
    view: AnyView,
    open: Rc<dyn Fn(&App) -> bool>,
    /// What takes the focus when it is the top one again, if it has a field to give it to.
    focus: Focus,
    /// What gets the focus back when it closes, if it kept what had it when it opened.
    back: Option<Focus>,
    /// The view draws every dialog of its owner, not only the one of this id.
    whole: bool,
    /// Whether it was open when the host was last drawn: one that closed gives the focus back.
    was_open: bool,
    /// How many times its view drew it, for a modal of a section ([`Modals::draws`]).
    draws: Rc<Cell<usize>>,
}

/// The page the window shows: its machine and what is selected there.
pub type Place = (Option<String>, Option<Selection>);

/// A dialog open: what `dialogs.rs` said of it, and what had the focus before it.
struct Level {
    id: ElementId,
    owner: EntityId,
    /// Gone with its page: so is the level.
    view: AnyWeakEntity,
    /// The page that draws it in its own view, and shows it only while it is the page shown;
    /// `None` for a dialog the host draws, over any page.
    page: Option<Place>,
    before: Option<FocusHandle>,
}

/// The dialogs open changed: one opened or closed. The window's root, which says which overlays
/// are open as it is drawn, is drawn again.
pub struct StackChanged;

impl gpui_kit::EventEmitter<StackChanged> for Modals {}

/// The dialogs, the first opened first and the one on top last.
pub struct Modals {
    slots: Vec<Slot>,
    /// The window's own focus: where the keys go when the dialog on top has no field to take them.
    fallback: Option<FocusHandle>,
    /// The host's own: what is within it is in a dialog it draws. Made at its first frame.
    within: Option<FocusHandle>,
    /// What had the focus before the last press or key that no list held.
    noted: Option<FocusHandle>,
    /// The dialogs open, whichever view draws them, the first opened first.
    levels: Vec<Level>,
    /// The page shown, as last said.
    page: Place,
    /// The window it is in: a dialog of the host that closes gives the focus back at once.
    window: Option<AnyWindowHandle>,
    _watching: Vec<Subscription>,
}

/// The modal of a section, drawn by the host: a view of its own that draws it from the section
/// read, never updated: a view written while the window draws has every view that read it drawn
/// again (#2016).
struct Part<S: 'static> {
    section: Entity<S>,
    draw: fn(&Entity<S>, &mut Window, &mut App) -> Modal,
    /// Counted in a cell the slot shares: a count kept in an entity would be a write.
    draws: Rc<Cell<usize>>,
    _watching: Subscription,
}

impl<S: 'static> Render for Part<S> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draws.set(self.draws.get() + 1);
        (self.draw)(&self.section, window, cx)
    }
}

impl Modals {
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            fallback: None,
            within: None,
            noted: None,
            levels: Vec::new(),
            page: (None, None),
            window: None,
            _watching: Vec::new(),
        }
    }

    /// A modal that belongs to the entity `section`: `draw` makes it each frame (open or closing)
    /// from the section read, never updated, `open` says whether it is open, `focus` where the
    /// focus goes when it is on top again.
    pub fn add<S: 'static>(
        &mut self,
        id: &'static str,
        section: &Entity<S>,
        draw: fn(&Entity<S>, &mut Window, &mut App) -> Modal,
        open: fn(&S) -> bool,
        focus: fn(&S, &App) -> Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) {
        let draws = Rc::new(Cell::new(0));
        let view = {
            let (section, draws) = (section.clone(), draws.clone());
            cx.new(|cx| Part {
                _watching: cx.observe(&section, |_, _, cx| cx.notify()),
                section,
                draw,
                draws,
            })
        };
        let (opened, focused) = (section.clone(), section.clone());
        self.slots.push(Slot {
            id,
            owner: section.entity_id(),
            view: view.into(),
            open: Rc::new(move |cx| open(opened.read(cx))),
            focus: Rc::new(move |cx| focus(focused.read(cx), cx)),
            back: None,
            whole: false,
            was_open: false,
            draws,
        });
        self._watching
            .push(cx.observe(section, |this, section, cx| {
                this.moved(section.entity_id(), cx);
                cx.notify();
            }));
    }

    /// A view that draws its own modal (`view`): `open` says whether it is.
    pub fn add_view<V: Render>(
        &mut self,
        id: &'static str,
        view: &Entity<V>,
        open: fn(&V) -> bool,
        cx: &mut Context<Self>,
    ) {
        self.push_view(id, view, open, None, cx);
    }

    /// A view that draws its own modal and keeps what had the focus when it opened: `back` gives
    /// it, and it gets the focus again when the modal closes, if the window still draws it.
    pub fn add_view_back<V: Render>(
        &mut self,
        id: &'static str,
        view: &Entity<V>,
        open: fn(&V) -> bool,
        back: fn(&V) -> Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) {
        let kept = view.clone();
        let back: Focus = Rc::new(move |cx| back(kept.read(cx)));
        self.push_view(id, view, open, Some(back), cx);
    }

    fn push_view<V: Render>(
        &mut self,
        id: &'static str,
        view: &Entity<V>,
        open: fn(&V) -> bool,
        back: Option<Focus>,
        cx: &mut Context<Self>,
    ) {
        let opened = view.clone();
        self.slots.push(Slot {
            id,
            owner: view.entity_id(),
            view: view.clone().into(),
            open: Rc::new(move |cx| open(opened.read(cx))),
            focus: Rc::new(|_| None),
            back,
            whole: true,
            was_open: false,
            draws: Rc::default(),
        });
        // The view draws itself again; the host only when the view opens or closes.
        self._watching.push(cx.observe(view, move |this, view, cx| {
            if this.moved(view.entity_id(), cx) {
                cx.notify();
            }
        }));
    }

    /// The focus a closed dialog gives to the one below when that one has no field of its own.
    pub fn fallback(&mut self, focus: FocusHandle, window: AnyWindowHandle) {
        self.fallback = Some(focus);
        self.window = Some(window);
    }

    /// The entity `owner` changed: whether a dialog the host draws of it opened or closed. One that
    /// closed gives the focus back now, before a frame is drawn: the next key goes where it should.
    fn moved(&mut self, owner: EntityId, cx: &mut Context<Self>) -> bool {
        let mut moved = false;
        for slot in self.slots.iter().filter(|slot| slot.owner == owner) {
            let open = (slot.open)(cx);
            moved |= slot.was_open != open;
            let Some(window) = self.window.filter(|_| slot.was_open && !open) else {
                continue;
            };
            let (host, id, whole) = (cx.weak_entity(), slot.id, slot.whole);
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        host.update(cx, |host, cx| {
                            let at = host.levels.iter().position(|level| {
                                level.owner == owner && (whole || level.id == ElementId::from(id))
                            });
                            if let Some(at) = at {
                                host.closed(at, true, window, cx);
                            }
                        })
                    })
                    .ok();
            });
        }
        moved
    }

    /// A press or a key is about to be handled: what has the focus now is what a dialog it opens
    /// gives it back to. Under an open list (the menu a dialog is chosen in) or Settings, what had
    /// it before stays noted.
    pub fn note(&mut self, page: Place, window: &Window, cx: &mut Context<Self>) {
        self.page = page;
        // Only with its view: one that closed is said once its closing frame is drawn, which may
        // come after this key.
        self.levels.retain(|level| level.view.upgrade().is_some());
        if keys_held(cx) && !self.levels.iter().any(|level| self.shows(level)) {
            return;
        }
        self.noted = window.focused(cx);
    }

    /// Whether `level` is in the window: a page that is left keeps its dialog open, and shows it
    /// again when the user comes back.
    fn shows(&self, level: &Level) -> bool {
        level.page.as_ref().is_none_or(|page| *page == self.page)
    }

    /// Settings opens over the page: nothing under it gets the focus back.
    pub fn forget_focus(&mut self) {
        self.noted = None;
        for level in &mut self.levels {
            if level.page.is_none() {
                level.before = None;
            }
        }
    }

    /// A dialog of the window opened or closed: one that closed gives the focus back.
    pub fn changed(
        &mut self,
        change: &Change,
        page: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.page = page;
        let at = self
            .levels
            .iter()
            .position(|level| level.id == change.id && level.owner == change.owner);
        if change.open {
            if let Some(at) = at {
                self.levels.remove(at);
            }
            let hosted = self.slots.iter().any(|slot| {
                slot.owner == change.owner && (slot.whole || change.id == ElementId::from(slot.id))
            });
            self.levels.push(Level {
                id: change.id.clone(),
                owner: change.owner,
                view: change.view.clone(),
                page: (!hosted).then(|| self.page.clone()),
                before: self.noted.clone(),
            });
            return;
        }
        // The window's root says again which overlays are open.
        cx.emit(StackChanged);
        if let Some(at) = at {
            self.closed(at, false, window, cx);
        }
    }

    /// The dialog of the level `at` closed; `at_once` when its closing frame is still to be drawn.
    fn closed(&mut self, at: usize, at_once: bool, window: &mut Window, cx: &mut Context<Self>) {
        let closed = self.levels.remove(at);
        // One opened from it is still there: that one gives the focus back.
        let above = (at..self.levels.len()).find(|above| self.shows(&self.levels[*above]));
        if let Some(above) = above {
            self.levels[above].before = closed.before;
            return;
        }
        self.noted = closed.before.clone();
        // Another opened at the same time, and has the focus.
        let opening = self
            .slots
            .iter()
            .any(|slot| !slot.was_open && (slot.open)(cx))
            || dialogs::any_other(
                |id, owner| {
                    (closed.id == *id && closed.owner == owner)
                        || self
                            .levels
                            .iter()
                            .any(|level| level.id == *id && level.owner == owner)
                },
                cx,
            );
        if !opening {
            self.give_back(closed, at_once, window, cx);
        }
    }

    /// Gives the focus back to what had it before `closed`, if the window still draws it: a handle
    /// nothing draws would take the keys from the window. Else to the dialog below, or to the
    /// window itself.
    fn give_back(&self, closed: Level, at_once: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.fallback.clone() else {
            return;
        };
        let drawn = |handle: &FocusHandle| root.contains(handle, window);
        let back = match self.levels.iter().rev().find(|level| self.shows(level)) {
            Some(below) => closed
                .before
                .filter(|before| {
                    *before != root && Some(before) != below.before.as_ref() && drawn(before)
                })
                .or_else(|| {
                    let top = self.slots.iter().rev().find(|slot| (slot.open)(cx))?;
                    (top.focus)(cx)
                }),
            None => {
                // What was chosen in a dialog of the host took the focus (a page's composer).
                // Before the closing frame, that page may not be drawn yet.
                let hosted = closed.page.is_none();
                let taken = window.focused(cx).is_some_and(|focused| {
                    focused != root
                        && Some(&focused) != closed.before.as_ref()
                        && (at_once || drawn(&focused))
                        && !self
                            .within
                            .as_ref()
                            .is_some_and(|within| within.contains(&focused, window))
                });
                if hosted && taken {
                    return;
                }
                closed.before.filter(drawn)
            }
        };
        window.focus(&back.unwrap_or(root), cx);
    }

    /// The dialog `id` is being opened: it goes on top of the ones already open.
    /// Each machine's Settings has its own sections, and so its own dialog of the same id: they
    /// all go on top, and the one whose section opened it is drawn.
    pub fn open(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let (opened, others) = std::mem::take(&mut self.slots)
            .into_iter()
            .partition::<Vec<_>, _>(|slot| slot.id == id);
        self.slots = others;
        if !opened.is_empty() {
            self.slots.extend(opened);
            cx.notify();
        }
    }

    /// Lets go of the dialogs of `owners`, whose pages are gone (a machine removed, #1271).
    pub fn forget(&mut self, owners: &[EntityId], cx: &mut Context<Self>) {
        let held = self.slots.len();
        self.slots.retain(|slot| !owners.contains(&slot.owner));
        self.levels.retain(|level| !owners.contains(&level.owner));
        if self.slots.len() != held {
            cx.notify();
        }
    }

    /// How many times the modals `id` of sections were drawn: what tells a test the dialog was
    /// drawn again.
    pub fn draws(&self, id: &str) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.id == id)
            .map(|slot| slot.draws.get())
            .sum()
    }

    /// How many dialogs are held, open or not.
    pub fn held(&self) -> usize {
        self.slots.len()
    }

    /// The open dialogs by their id, the first opened first, the top one last.
    pub fn stack(&self, cx: &App) -> Vec<&'static str> {
        self.slots
            .iter()
            .filter(|slot| (slot.open)(cx))
            .map(|slot| slot.id)
            .collect()
    }
}

impl Default for Modals {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for Modals {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // One that opens goes on top of those already open.
        let (opening, others) = std::mem::take(&mut self.slots)
            .into_iter()
            .partition::<Vec<_>, _>(|slot| !slot.was_open && (slot.open)(cx));
        self.slots = others;
        self.slots.extend(opening);
        // A dialog that keeps itself what had the focus (What's new, which `dialogs.rs` does not
        // hold) gives it back here; every other one in `changed`.
        let mut closed = false;
        let mut changed = false;
        let mut left = false;
        let mut back = None;
        for slot in &mut self.slots {
            let open = (slot.open)(cx);
            if slot.was_open && !open && slot.back.is_some() {
                back = slot.back.clone();
                closed = true;
            }
            changed |= slot.was_open != open;
            left |= slot.was_open && !open;
            slot.was_open = open;
        }
        if changed {
            cx.emit(StackChanged);
        }
        // What got the focus before this frame may have left with its page (another one chosen in
        // the switcher).
        if left && let Some(root) = self.fallback.clone() {
            window.defer(cx, move |window, cx| {
                let drawn = window
                    .focused(cx)
                    .is_some_and(|focused| root.contains(&focused, window));
                if !drawn {
                    window.focus(&root, cx);
                }
            });
        }
        // With none open below, the window's own focus takes it: never a field of a dialog
        // that closed, which no key would reach through (#1145).
        if closed {
            let focus = self
                .slots
                .iter()
                .rev()
                .find(|slot| slot.was_open)
                .map(|slot| slot.focus.clone());
            let fallback = self.fallback.clone();
            window.defer(cx, move |window, cx| {
                // What had the focus before it opened, unless it left the window meanwhile: a
                // handle nothing draws would take the keys from the window.
                let back = back.and_then(|back| back(cx)).filter(|back| {
                    fallback
                        .as_ref()
                        .is_some_and(|fallback| fallback.contains(back, window))
                });
                if let Some(handle) = back
                    .or_else(|| focus.and_then(|focus| focus(cx)))
                    .or(fallback)
                {
                    window.focus(&handle, cx);
                }
            });
        }
        let within = self.within.get_or_insert_with(|| cx.focus_handle()).clone();
        div()
            .id(crate::a11y::DIALOGS)
            .absolute()
            .track_focus(&within)
            .children(self.slots.iter().map(|slot| slot.view.clone()))
    }
}
