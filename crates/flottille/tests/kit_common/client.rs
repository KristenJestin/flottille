//! A window with an accessibility client attached. GPUI's own test platform has none, and builds
//! no accessibility tree: this platform keeps the callbacks a real one hands to its adapter, so a
//! test receives each tree as a screen reader does and asks for actions as one does. It draws
//! nothing on a screen, its clock is GPUI's test clock, and it answers only what a window asks.
//! The kit tests its components with the same platform (its `tests/roles/client.rs`).

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use flottille_window::Shell;
use flottille_window::link::Connect;
use futures::FutureExt as _;
use futures::channel::oneshot;
use gpui_design_system::omarchy::Environment;
use gpui_kit::accesskit::{Action as Asked, ActionData, ActionRequest, Node, NodeId, TreeId};
use gpui_kit::accesskit::{Role, TreeUpdate};
use gpui_kit::{
    A11yCallbacks, Action, ActivityGuard, AnyWindowHandle, App, AppContext as _, Application,
    ApplicationHandle, AtlasKey, AtlasTextureId, AtlasTile, BackgroundExecutor, Bounds, Capslock,
    ClipboardItem, CursorStyle, DevicePixels, DispatchEventResult, DummyKeyboardMapper, Entity,
    ForegroundExecutor, GpuSpecs, Keymap, Menu, MenuItem, Modifiers, NoopTextSystem,
    OperatingSystem, PathPromptOptions, Pixels, Platform, PlatformAtlas, PlatformDisplay,
    PlatformInfo, PlatformInput, PlatformInputHandler, PlatformKeyboardLayout,
    PlatformKeyboardMapper, PlatformTarget, PlatformTextSystem, PlatformWindow, Point,
    PromptButton, PromptLevel, RequestFrameOptions, Result, Scene, Size, Task, TestDispatcher,
    ThermalState, Window, WindowAppearance, WindowBackgroundAppearance, WindowBounds,
    WindowControlArea, WindowOptions, WindowParams, WindowVisibility, point, px, size,
};
use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle};

use crate::common::User;

/// How long a frame lasts on the window's clock.
const FRAME: Duration = Duration::from_millis(16);

/// What the window has the platform call for each frame.
type OnFrame = Box<dyn FnMut(RequestFrameOptions)>;

/// What the window tells its platform.
#[derive(Default)]
struct Wire {
    client: RefCell<Option<A11yCallbacks>>,
    tree: RefCell<Option<TreeUpdate>>,
    trees: Cell<usize>,
    on_frame: RefCell<Option<OnFrame>>,
    /// Whether the window asked for a frame since the last one.
    wants_frame: Cell<bool>,
    frames: Cell<usize>,
}

/// An open window and its client.
pub struct Client {
    app: ApplicationHandle,
    window: AnyWindowHandle,
    pub shell: Entity<Shell>,
    clock: TestDispatcher,
    wire: Rc<Wire>,
}

/// One node of the tree, as the client was told it.
#[derive(Clone, Debug)]
pub struct Found {
    id: NodeId,
    pub node: Node,
    /// Its name as AccessKit resolves it: its label, a label's own value, or the words inside.
    pub name: String,
}

impl Found {
    pub fn id(&self) -> NodeId {
        self.id
    }
}

impl Client {
    /// The window of `user`'s daemon with an accessibility client attached, as `flottille window`
    /// opens it: its shell takes what the links sent on each [`turn`](Self::turn).
    pub fn attached(user: &User) -> Self {
        Self::attached_with(user, |_| {})
    }

    /// The same, `set` done before the window is made.
    pub fn attached_with(user: &User, set: impl FnOnce(&mut App)) -> Self {
        let wire = Rc::<Wire>::default();
        let clock = TestDispatcher::new(0);
        let foreground = ForegroundExecutor::new(Arc::new(clock.clone()));
        let platform = Quiet {
            background: foreground.background_executor(),
            foreground,
            wire: wire.clone(),
        };
        let env = Environment {
            os_release: user.path("os-release"),
            state_home: user.path("state"),
        };
        let connect: Connect = Arc::new(user.connector());
        let app = Application::with_platform(Rc::new(platform)).run_embedded(|_| {});
        let shell = Rc::new(RefCell::new(None));
        let made = shell.clone();
        let opening = app.update(|cx| {
            flottille_window::init_with(env, cx);
            set(cx);
            cx.open_window(WindowOptions::default(), move |window, cx| {
                let shell = cx.new(|cx| Shell::new_polled(connect, window, cx));
                *made.borrow_mut() = Some(shell.clone());
                shell
            })
        });
        // A window opens in a task of the app's thread.
        clock.run_until_parked();
        let window = opening.now_or_never().expect("opened").expect("a window");
        let window = window.into();
        let shell = shell.take().expect("the window's shell");
        let client = Self {
            app,
            window,
            shell,
            clock,
            wire,
        };
        client.wire.wants_frame.set(true);
        client.turn();
        // The client comes: from then on each drawn frame hands it a tree.
        (client
            .wire
            .client
            .borrow()
            .as_ref()
            .expect("the window's callbacks")
            .activation)();
        client.settle();
        client
    }

    pub fn update<R>(&self, f: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        self.app.update(|cx| {
            self.window
                .update(cx, |_, window, cx| f(window, cx))
                .expect("the window is open")
        })
    }

    /// One turn of the window: what the links sent, 16 ms of its clock, and a frame when it asks
    /// for one.
    pub fn turn(&self) {
        self.update(|window, cx| self.shell.update(cx, |shell, cx| shell.poll(window, cx)));
        self.clock.run_until_parked();
        self.clock.advance_clock(FRAME);
        self.clock.run_until_parked();
        if self.wire.wants_frame.take() {
            let mut draw = self.wire.on_frame.take().expect("a frame callback");
            draw(RequestFrameOptions::default());
            *self.wire.on_frame.borrow_mut() = Some(draw);
        }
    }

    /// Lets time pass on the window's clock.
    pub fn pass(&self, time: Duration) {
        let mut gone = Duration::ZERO;
        while gone < time {
            self.turn();
            gone += FRAME;
        }
    }

    /// Until what moves is at rest.
    pub fn settle(&self) {
        self.pass(Duration::from_millis(800));
    }

    /// Runs the window until `check` holds: the daemon answers in its own time.
    pub fn until(&self, what: &str, check: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !check(self) {
            assert!(
                Instant::now() < deadline,
                "{what} never happened; the client is told:\n{}",
                self.told()
            );
            self.turn();
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The tree as text, a node a line.
    pub fn told(&self) -> String {
        let nodes = self.nodes();
        let lines = nodes
            .iter()
            .map(|found| format!("{:?} {:?}", found.node.role(), found.name));
        lines.collect::<Vec<_>>().join("\n")
    }

    /// How many frames were drawn, and how many trees were handed to the client.
    pub fn drawn(&self) -> (usize, usize) {
        (self.wire.frames.get(), self.wire.trees.get())
    }

    /// Every node a client is told, in the order of the tree: what is hidden is left out.
    pub fn nodes(&self) -> Vec<Found> {
        let tree = self.wire.tree.borrow();
        let tree = tree.as_ref().expect("a tree was handed to the client");
        let nodes: HashMap<NodeId, &Node> = tree.nodes.iter().map(|(id, n)| (*id, n)).collect();
        let root = tree.tree.as_ref().expect("a whole tree").root;
        let mut found = Vec::new();
        let mut next = vec![root];
        while let Some(id) = next.pop() {
            let node = nodes[&id];
            if node.is_hidden() {
                continue;
            }
            next.extend(node.children().iter().rev());
            found.push(Found {
                id,
                node: node.clone(),
                name: name(node, &nodes),
            });
        }
        found
    }

    pub fn try_find(&self, role: Role, name: &str) -> Option<Found> {
        let mut found: Vec<_> = self
            .nodes()
            .into_iter()
            .filter(|found| found.node.role() == role && found.name == name)
            .collect();
        assert!(found.len() < 2, "{} {role:?} named {name:?}", found.len());
        found.pop()
    }

    /// The one node with this role and this name.
    pub fn find(&self, role: Role, name: &str) -> Found {
        self.try_find(role, name)
            .unwrap_or_else(|| panic!("no {role:?} named {name:?} in:\n{}", self.told()))
    }

    /// The nodes under `found`, itself left out.
    pub fn under(&self, found: &Found) -> Vec<Found> {
        let nodes = self.nodes();
        let by: HashMap<NodeId, &Found> = nodes.iter().map(|found| (found.id, found)).collect();
        let mut under = Vec::new();
        let mut next: Vec<NodeId> = found.node.children().to_vec();
        while let Some(id) = next.pop() {
            // What is hidden is not among them.
            if let Some(found) = by.get(&id) {
                next.extend(found.node.children());
                under.push((*found).clone());
            }
        }
        under
    }

    /// The node that holds the focus.
    pub fn focused(&self) -> (Role, String) {
        let focus = self.wire.tree.borrow().as_ref().expect("a tree").focus;
        let nodes = self.nodes();
        let found = nodes.iter().find(|found| found.id == focus);
        let found = found.expect("the focus is on a node the client is told");
        (found.node.role(), found.name.clone())
    }

    /// Asks `found` for an action, which it must say it takes.
    pub fn ask(&self, found: &Found, action: Asked, data: Option<ActionData>) {
        assert!(
            found.node.supports_action(action),
            "{:?} {:?} takes no {action:?}",
            found.node.role(),
            found.name
        );
        self.send(found, action, data);
    }

    /// [`ask`](Self::ask) by a client that does not look at what the node takes.
    pub fn send(&self, found: &Found, action: Asked, data: Option<ActionData>) {
        let client = self.wire.client.borrow();
        (client.as_ref().expect("the window's callbacks").action)(ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node: found.id,
            data,
        });
        drop(client);
        self.settle();
    }

    pub fn click(&self, role: Role, name: &str) {
        self.ask(&self.find(role, name), Asked::Click, None);
    }
}

/// AccessKit's own rule: a label is its value, and what has no label is named by the labels in it.
fn name(node: &Node, nodes: &HashMap<NodeId, &Node>) -> String {
    let own = match node.role() {
        Role::Label => node.value(),
        _ => node.label(),
    };
    if let Some(own) = own {
        return own.to_owned();
    }
    if node.role() != Role::Button {
        return String::new();
    }
    let words: Vec<_> = node
        .children()
        .iter()
        .map(|id| nodes[id])
        .filter(|child| child.role() == Role::Label && !child.is_hidden())
        .filter_map(|child| child.value())
        .collect();
    words.join(" ")
}

/// The platform: no display, no clipboard, no menus.
struct Quiet {
    background: BackgroundExecutor,
    foreground: ForegroundExecutor,
    wire: Rc<Wire>,
}

struct Layout;

impl PlatformKeyboardLayout for Layout {
    fn id(&self) -> &str {
        "test"
    }
    fn name(&self) -> &str {
        "Test"
    }
}

impl Platform for Quiet {
    fn background_executor(&self) -> BackgroundExecutor {
        self.background.clone()
    }
    fn foreground_executor(&self) -> ForegroundExecutor {
        self.foreground.clone()
    }
    fn platform_info(&self) -> PlatformInfo {
        PlatformInfo {
            os: OperatingSystem::Linux,
            target: PlatformTarget::Native,
        }
    }
    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        Arc::new(NoopTextSystem::new())
    }
    fn run(&self, on_finish_launching: Box<dyn 'static + FnOnce()>) {
        on_finish_launching()
    }
    fn open_window(&self, _: AnyWindowHandle, _: WindowParams) -> Result<Box<dyn PlatformWindow>> {
        Ok(Box::new(Pane {
            wire: self.wire.clone(),
            input: None,
        }))
    }
    fn quit(&self) {}
    fn restart(&self, _: Option<PathBuf>, _: Vec<OsString>) {}
    fn activate(&self, _: bool) {}
    fn hide(&self) {}
    fn hide_other_apps(&self) {}
    fn unhide_other_apps(&self) {}
    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        Vec::new()
    }
    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        None
    }
    fn on_displays_changed(&self, _: Box<dyn FnMut()>) {}
    fn active_window(&self) -> Option<AnyWindowHandle> {
        None
    }
    fn window_appearance(&self) -> WindowAppearance {
        WindowAppearance::Dark
    }
    fn open_url(&self, _: &str) {}
    fn on_open_urls(&self, _: Box<dyn FnMut(Vec<String>)>) {}
    fn register_url_scheme(&self, _: &str) -> Task<Result<()>> {
        Task::ready(Ok(()))
    }
    fn prompt_for_paths(
        &self,
        _: PathPromptOptions,
    ) -> oneshot::Receiver<Result<Option<Vec<PathBuf>>>> {
        oneshot::channel().1
    }
    fn prompt_for_new_path(
        &self,
        _: &Path,
        _: Option<&str>,
    ) -> oneshot::Receiver<Result<Option<PathBuf>>> {
        oneshot::channel().1
    }
    fn can_select_mixed_files_and_dirs(&self) -> bool {
        false
    }
    fn reveal_path(&self, _: &Path) {}
    fn open_with_system(&self, _: &Path) {}
    fn on_quit(&self, _: Box<dyn FnMut() -> bool>) {}
    fn on_reopen(&self, _: Box<dyn FnMut()>) {}
    fn on_system_sleep(&self, _: Box<dyn FnMut()>) {}
    fn on_system_wake(&self, _: Box<dyn FnMut()>) {}
    fn set_menus(&self, _: Vec<Menu>, _: &Keymap) {}
    fn set_dock_menu(&self, _: Vec<MenuItem>, _: &Keymap) {}
    fn on_app_menu_action(&self, _: Box<dyn FnMut(&dyn Action)>) {}
    fn on_will_open_app_menu(&self, _: Box<dyn FnMut()>) {}
    fn on_validate_app_menu_command(&self, _: Box<dyn FnMut(&dyn Action) -> bool>) {}
    fn thermal_state(&self) -> ThermalState {
        ThermalState::Nominal
    }
    fn on_thermal_state_change(&self, _: Box<dyn FnMut()>) {}
    fn prevent_idle_sleep(&self, _: &str) -> Task<Result<ActivityGuard>> {
        Task::ready(Ok(ActivityGuard::noop()))
    }
    fn app_path(&self) -> Result<PathBuf> {
        Ok(PathBuf::new())
    }
    fn path_for_auxiliary_executable(&self, _: &str) -> Result<PathBuf> {
        Ok(PathBuf::new())
    }
    fn set_cursor_style(&self, _: CursorStyle) {}
    fn hide_cursor_until_mouse_moves(&self) {}
    fn is_cursor_visible(&self) -> bool {
        true
    }
    fn should_auto_hide_scrollbars(&self) -> bool {
        false
    }
    fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        None
    }
    fn write_to_clipboard(&self, _: ClipboardItem) {}
    fn read_from_primary(&self) -> Option<ClipboardItem> {
        None
    }
    fn write_to_primary(&self, _: ClipboardItem) {}
    fn write_credentials(&self, _: &str, _: &str, _: &[u8]) -> Task<Result<()>> {
        Task::ready(Ok(()))
    }
    fn read_credentials(&self, _: &str) -> Task<Result<Option<(String, Vec<u8>)>>> {
        Task::ready(Ok(None))
    }
    fn delete_credentials(&self, _: &str) -> Task<Result<()>> {
        Task::ready(Ok(()))
    }
    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        Box::new(Layout)
    }
    fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper> {
        Rc::new(DummyKeyboardMapper)
    }
    fn on_keyboard_layout_change(&self, _: Box<dyn FnMut()>) {}
}

struct NoAtlas;

impl PlatformAtlas for NoAtlas {
    fn get_or_insert_with<'a>(
        &self,
        _: AtlasKey,
        _: &mut dyn FnMut() -> Result<Option<(Size<DevicePixels>, Cow<'a, [u8]>)>>,
    ) -> Result<Option<AtlasTile>> {
        Ok(None)
    }
    fn remove(&self, _: &AtlasKey) {}
    fn remove_where(&self, _: &mut dyn FnMut(&AtlasKey) -> bool) {}
    fn texture_bytes(&self, _: AtlasTextureId) -> usize {
        0
    }
    fn take_glyphs_invalidated(&self) -> bool {
        false
    }
}

/// The window: 1440 by 900, active, its frames asked for by the client's clock.
struct Pane {
    wire: Rc<Wire>,
    input: Option<PlatformInputHandler>,
}

impl HasWindowHandle for Pane {
    fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, HandleError> {
        Err(HandleError::NotSupported)
    }
}

impl HasDisplayHandle for Pane {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Err(HandleError::NotSupported)
    }
}

impl PlatformWindow for Pane {
    fn a11y_init(&self, callbacks: A11yCallbacks) {
        *self.wire.client.borrow_mut() = Some(callbacks);
    }
    fn a11y_tree_update(&self, tree: TreeUpdate) {
        self.wire.trees.set(self.wire.trees.get() + 1);
        *self.wire.tree.borrow_mut() = Some(tree);
    }
    fn on_request_frame(&self, callback: OnFrame) {
        *self.wire.on_frame.borrow_mut() = Some(callback);
    }
    fn schedule_frame(&self) {
        self.wire.wants_frame.set(true);
    }
    fn draw(&self, _: &Scene) {
        self.wire.frames.set(self.wire.frames.get() + 1);
    }
    fn bounds(&self) -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(0.)), size(px(1440.), px(900.)))
    }
    fn is_maximized(&self) -> bool {
        false
    }
    fn window_bounds(&self) -> WindowBounds {
        WindowBounds::Windowed(self.bounds())
    }
    fn content_size(&self) -> Size<Pixels> {
        self.bounds().size
    }
    fn resize(&mut self, _: Size<Pixels>) {}
    fn scale_factor(&self) -> f32 {
        1.0
    }
    fn appearance(&self) -> WindowAppearance {
        WindowAppearance::Dark
    }
    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        None
    }
    fn mouse_position(&self) -> Point<Pixels> {
        Point::default()
    }
    fn modifiers(&self) -> Modifiers {
        Modifiers::default()
    }
    fn capslock(&self) -> Capslock {
        Capslock::default()
    }
    fn set_input_handler(&mut self, input: PlatformInputHandler) {
        self.input = Some(input);
    }
    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.input.take()
    }
    fn prompt(
        &self,
        _: PromptLevel,
        _: &str,
        _: Option<&str>,
        _: &[PromptButton],
    ) -> Option<oneshot::Receiver<usize>> {
        None
    }
    fn activate(&self) {}
    fn is_active(&self) -> bool {
        true
    }
    fn visibility(&self) -> WindowVisibility {
        WindowVisibility::Visible
    }
    fn is_hovered(&self) -> bool {
        false
    }
    fn background_appearance(&self) -> WindowBackgroundAppearance {
        WindowBackgroundAppearance::Opaque
    }
    fn set_title(&mut self, _: &str) {}
    fn set_background_appearance(&self, _: WindowBackgroundAppearance) {}
    fn minimize(&self) {}
    fn zoom(&self) {}
    fn toggle_fullscreen(&self) {}
    fn is_fullscreen(&self) -> bool {
        false
    }
    fn on_input(&self, _: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>) {}
    fn on_active_status_change(&self, _: Box<dyn FnMut(bool)>) {}
    fn on_visibility_change(&self, _: Box<dyn FnMut(WindowVisibility)>) {}
    fn on_hover_status_change(&self, _: Box<dyn FnMut(bool)>) {}
    fn on_resize(&self, _: Box<dyn FnMut(Size<Pixels>, f32)>) {}
    fn on_moved(&self, _: Box<dyn FnMut()>) {}
    fn on_display_changed(&self, _: Box<dyn FnMut()>) {}
    fn on_should_close(&self, _: Box<dyn FnMut() -> bool>) {}
    fn on_hit_test_window_control(&self, _: Box<dyn FnMut() -> Option<WindowControlArea>>) {}
    fn on_close(&self, _: Box<dyn FnOnce()>) {}
    fn on_appearance_changed(&self, _: Box<dyn FnMut()>) {}
    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        Arc::new(NoAtlas)
    }
    fn is_subpixel_rendering_supported(&self) -> bool {
        false
    }
    fn gpu_specs(&self) -> Option<GpuSpecs> {
        None
    }
    fn update_ime_position(&self, _: Bounds<Pixels>) {}
}
