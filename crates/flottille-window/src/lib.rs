//! Flottille's window: one more client of the daemon's socket, like the command line. It never
//! reads the store, never runs an agent and never decides anything on its own: it shows what the
//! daemon gives, as the daemon gives it.

mod a11y;
pub mod about;
pub mod accounts;
pub mod actions;
pub mod add_project;
pub mod all_settings;
pub mod arrange;
pub mod ask_dock;
pub mod attachments;
pub mod bot_lately;
pub mod bot_tasks;
pub mod bots;
pub mod brands;
pub mod browsers;
pub mod chart;
pub mod check;
pub mod choice_picture;
mod chosen;
pub mod claude;
mod clock;
pub mod coming;
pub mod commands;
pub mod commit_checks;
pub mod composer;
pub mod connection_review;
pub mod conventions;
pub mod conversation;
pub mod design;
pub mod device;
pub mod diagram;
pub mod dialogs;
pub mod dock_layout;
pub mod done;
pub mod drawn_blocks;
pub mod end_led;
pub mod exceptions;
pub mod extensions;
pub mod face;
pub mod face_maker;
pub mod face_words;
pub mod findings;
pub mod fleet;
pub mod glyphs;
pub mod group_name;
pub mod hidden;
pub mod highlight;
pub mod history;
pub mod inline_paths;
pub mod inline_pictures;
pub mod instance;
pub mod items;
pub mod kept;
pub mod leads;
pub mod leaves;
pub mod limit_bar;
pub mod link;
pub mod links_card;
pub mod listens;
pub mod live_view;
pub mod loading;
pub mod look;
mod machine_update;
pub mod machines;
pub mod machines_page;
pub mod memory;
pub mod memory_given;
pub mod message_checks;
pub mod message_times;
pub mod modals;
pub mod mode;
pub mod model;
mod model_choice;
pub mod new_session;
pub mod no_bot;
mod not_ready;
pub mod notification_settings;
pub mod open;
pub mod opening;
pub mod page;
pub mod picture_viewer;
pub mod presence;
pub mod programs;
pub mod progress;
pub mod project;
pub mod project_picture;
pub mod project_removal;
pub mod project_settings;
pub mod providers;
pub mod question_card;
pub mod queued;
pub mod quotes;
mod rail_layout;
pub mod refresh;
pub mod rename;
pub mod repositories;
pub mod routines;
pub mod rules;
pub mod run_block;
pub mod run_line;
pub mod run_params;
pub mod runs;
pub mod sea;
pub mod sentences;
pub mod services;
pub mod session;
pub mod session_link;
pub mod session_options;
pub mod settings;
pub mod setup;
pub mod shared_mark;
pub mod shell;
pub mod shown_files;
mod sight;
pub mod sign_in;
pub mod skills;
pub mod slide;
pub mod state;
pub mod steps;
mod stream_markdown;
pub mod subscriptions;
pub mod tasks;
pub mod teardown;
mod text_scope;
pub mod text_viewer;
pub mod timings;
pub mod to_end;
pub mod tokens;
pub mod travelled_folder;
pub mod tree;
pub mod tunnels;
pub mod update_bar;
pub mod usage;
pub mod vault;
pub mod vault_ask;
pub mod version;
pub mod waiting;
pub mod whats_new;
pub mod window_log;
pub mod workspaces_folder;

// The sentences of the window, `locales/<language>.yml`, said with `sentences::say!`: one with no
// words yet in the language is said in English.
rust_i18n::i18n!("locales", fallback = "en");

use futures::StreamExt as _;
use gpui_kit::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};

/// The title of the window.
pub const TITLE: &str = "Flottille";

/// The id of Flottille's own theme, as the daemon keeps the user's choice (`appearance.show`).
pub const OWN_THEME: &str = "flottille";

/// The id of the Omarchy desktop source, as the daemon keeps the user's choice.
pub const OMARCHY: &str = "omarchy";

/// What the window tells the kit about itself: its name, its own look, and the desktop described
/// by `env`, whose Omarchy theme it offers to follow.
pub fn identity(env: gpui_design_system::omarchy::Environment) -> gpui_design_system::Identity {
    gpui_design_system::Identity::new("Flottille")
        .themes([gpui_design_system::Theme::new(
            OWN_THEME,
            "Flottille",
            design::palette,
        )])
        .desktop(gpui_design_system::omarchy::Omarchy::new(env))
}

/// Initialises the kit for the window.
pub fn init(cx: &mut gpui_kit::App) {
    init_with(gpui_design_system::omarchy::Environment::from_system(), cx);
}

/// [`init`] with the desktop described by `env` rather than read from the machine.
pub fn init_with(env: gpui_design_system::omarchy::Environment, cx: &mut gpui_kit::App) {
    design::init(identity(env), cx);
    // The window's own timings, which its views and its connections record to.
    timings::window(cx);
    clock::init(cx);
    face::init(cx);
    text_scope::init(cx);
    sight::init(cx);
}

/// [`init_with`] for a window that draws its first frame in the theme `memory` holds.
pub fn start(
    env: gpui_design_system::omarchy::Environment,
    memory: Option<look::Memory>,
    cx: &mut gpui_kit::App,
) {
    init_with(env, cx);
    if let Some(memory) = memory {
        look::begin(memory, cx);
    }
}

pub use instance::Instance;
pub use link::Connect;
pub use shell::Shell;

/// The program the window runs Flottille's own commands with, asked when one is run. The binary
/// gives it: a file an update replaced cannot be started by the name the system then gives it.
pub type Program = std::sync::Arc<dyn Fn() -> std::io::Result<std::path::PathBuf> + Send + Sync>;

/// What the binary tells the window of itself: its `--version`, how it starts again from the
/// binary that replaced it, the program it runs its commands with, and the page to open first.
pub struct Build {
    pub full: String,
    pub reexec: shell::Reexec,
    pub program: Program,
    pub open: Option<String>,
    /// The window started again from the build that replaced its own: it says the update.
    pub updated: bool,
    /// A connection to the daemon that only connects, never starting one: what holds the update
    /// back while a dialog is open (`dialogs`), which must not start a daemon that was stopped.
    pub hold: Connect,
    /// Where the window writes its log (`window_log.rs`).
    pub log: window_log::Log,
}

/// Opens the window and runs until it is closed. `connect` opens a connection to the daemon,
/// starting it when nobody listens; its requests are signed with `device` for the user's other
/// machines. The window comes to the front when `instance` is asked to raise it (`instance.rs`).
pub fn run(
    connect: Connect,
    device: Option<device::Device>,
    instance: Option<Instance>,
    build: Build,
) {
    gpui_kit::application()
        .with_assets(glyphs::Assets)
        .run(move |cx| {
            // The copy of the user's theme, which the first frame is drawn in: the daemon, which
            // keeps the choice, has not answered yet.
            let memory = flottille_core::paths::Paths::from_env()
                .ok()
                .map(|paths| look::Memory::in_folder(&paths.state));
            window_log::set(build.log.clone(), cx);
            window_log::hook_panics(build.log.clone());
            build.log.info(format!("window {} started", build.full));
            start(
                gpui_design_system::omarchy::Environment::from_system(),
                memory,
                cx,
            );
            let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                app_id: Some("flottille".into()),
                icon: Some(icon()),
                ..Default::default()
            };
            let window = gpui_kit::open_window(options, cx, move |window, cx| {
                let shell = cx.new(|cx| {
                    let mut shell = Shell::new(connect, device, window, cx);
                    shell.set_build(build.full, build.reexec);
                    shell.set_program(build.program);
                    if let Some(page) = &build.open {
                        shell.reopen(page);
                    }
                    shell.set_hold_connect(build.hold);
                    if build.updated {
                        shell.after_update(cx);
                    }
                    shell
                });
                // Closing the window ends the program (GPUI Fast differs from GPUI on
                // `on_window_closed`), once what its composers hold is with the daemon.
                let closing = shell.clone();
                window.on_window_should_close(cx, move |_, cx| {
                    closing.update(cx, |shell, cx| shell.closing(cx));
                    cx.quit();
                    true
                });
                frame_counter(window, cx);
                if let Some(instance) = instance {
                    serve_asks(instance, Some(shell.clone()), window, cx);
                }
                shell
            });
            cx.spawn(async move |cx| {
                if let Err(error) = window.await {
                    eprintln!("flottille: the window cannot open: {error}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
}

/// The window's icon, the 256 px PNG of the package, decoded once. GPUI uses it on X11 only; on
/// Wayland the desktop takes the icon from the entry the window's app id names.
fn icon() -> std::sync::Arc<image::RgbaImage> {
    const PNG: &[u8] =
        include_bytes!("../../../packaging/linux/icons/hicolor/256x256/apps/flottille.png");
    let decoded = image::load_from_memory_with_format(PNG, image::ImageFormat::Png)
        .expect("the icon committed in packaging/linux is a PNG");
    std::sync::Arc::new(decoded.into_rgba8())
}

/// Brings the window to the front each time another `flottille window` asks for it. Where the
/// desktop does not let a program take the focus (a Wayland compositor often only marks the
/// window as asking for attention), that is all that can be done.
pub fn raise_on_request(instance: Instance, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    serve_asks(instance, None, window, cx);
}

/// [`raise_on_request`], and with a `shell` the window also opens the session or the bot's page a
/// command names (`flottille open`, the default action of a desktop notification).
pub fn serve_asks(
    instance: Instance,
    shell: Option<gpui_kit::Entity<Shell>>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    let (ask, mut asked) = futures::channel::mpsc::unbounded();
    instance.serve_asks(move |what| {
        let _ = ask.unbounded_send(what);
    });
    window
        .spawn(cx, async move |cx| {
            while let Some(what) = asked.next().await {
                let shell = shell.clone();
                let done = cx.update(|window, cx| {
                    window.activate_window();
                    let Some(shell) = shell else { return };
                    shell.update(cx, |shell, cx| match what {
                        instance::Ask::Raise => {}
                        // By its notification: on what it asks, when it asks something.
                        instance::Ask::Open(session) => {
                            shell.show_session(&session, window, cx);
                            shell.seek_waiting(&session, cx);
                        }
                        instance::Ask::Bot(bot) => {
                            shell.show_bot_page(&bot, window, cx);
                            shell.seek_waiting(&bot, cx);
                        }
                    });
                });
                if done.is_err() {
                    break;
                }
            }
        })
        .detach();
}

/// With the `frames` feature, the frames the window drew are printed every second on the standard
/// error (`frames <total> <in the last second>`), to measure it at rest.
#[cfg(feature = "frames")]
pub fn frame_counter(window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    window
        .spawn(cx, async move |cx| {
            let mut last = 0;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let Ok(total) = cx.update(|window, _| {
                    window
                        .frame_duration_snapshot()
                        .draw_duration_histogram
                        .len()
                }) else {
                    break;
                };
                eprintln!("frames {total} {}", total - last);
                last = total;
            }
        })
        .detach();
}

#[cfg(not(feature = "frames"))]
pub fn frame_counter(_: &mut gpui_kit::Window, _: &mut gpui_kit::App) {}

#[cfg(test)]
mod tests {
    #[test]
    fn the_window_icon_is_the_256_px_png_of_the_package() {
        let icon = super::icon();
        assert_eq!(icon.dimensions(), (256, 256));
        // The tile is light and opaque at its middle, transparent at its rounded corner.
        assert_eq!(icon.get_pixel(128, 20).0[3], 255);
        assert_eq!(icon.get_pixel(0, 0).0[3], 0);
    }
}
