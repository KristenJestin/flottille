//! Throwaway (#2101), never committed: the bots of two machines in a real window on Xvfb, driven
//! by the shell's own methods and the elements' ids; each shot is the root window by xwd.
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use flottille_window::Shell;
use flottille_window::glyphs::Assets;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext as _, AsyncApp, Bounds, WindowBounds, WindowHandle, WindowOptions, px, size};

type Win = WindowHandle<Shell>;

async fn wait(cx: &mut AsyncApp, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

async fn shot(cx: &mut AsyncApp, name: &str) {
    wait(cx, 1500).await;
    let out = std::env::var("OUT").unwrap();
    let file = PathBuf::from(out).join(format!("{name}.xwd"));
    let done = std::process::Command::new("xwd")
        .args(["-root", "-silent", "-out"])
        .arg(&file)
        .status();
    eprintln!("shot {name}: {done:?}");
}

fn id_of(win: Win, cx: &mut AsyncApp, name: &str) -> String {
    win.update(cx, |s, _, _| {
        s.snapshot()
            .bots
            .iter()
            .find(|bot| bot.name == name)
            .map(|bot| bot.id.clone())
            .unwrap_or_default()
    })
    .unwrap_or_default()
}

fn main() {
    let socket = PathBuf::from(std::env::var_os("SOCK").unwrap());
    gpui_kit::application().with_assets(Assets).run(move |cx| {
        flottille_window::init(cx);
        let bounds = Bounds::centered(None, size(px(1280.), px(900.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Maximized(bounds)),
            ..Default::default()
        };
        let connect = Arc::new(move || UnixStream::connect(&socket));
        let win: Win = cx
            .open_window(options, |window, cx| cx.new(|cx| Shell::new(connect, None, window, cx)))
            .expect("a window");
        cx.spawn(async move |cx| {
            wait(cx, 6000).await;
            for part in std::env::var("STEPS").unwrap_or_default().split(';').filter(|p| !p.is_empty()) {
                let (verb, arg) = part.split_once(':').unwrap_or((part, ""));
                let arg = arg.to_owned();
                match verb {
                    "open" => {
                        let id = id_of(win, cx, &arg);
                        win.update(cx, |s, window, cx| s.open_bot(&id, window, cx)).ok();
                    }
                    "hide" => {
                        let id = id_of(win, cx, &arg);
                        win.update(cx, |s, window, cx| s.hide_bot(&id, window, cx)).ok();
                    }
                    "bymachine" => {
                        win.update(cx, |s, window, cx| s.toggle_by_machine(window, cx)).ok();
                    }
                    "rowmenu" => {
                        let id = id_of(win, cx, &arg);
                        cx.update_window(win.into(), |_, window, cx| {
                            window.right_click(flottille_window::bots::bot_row_id(&id), cx)
                        })
                        .ok();
                    }
                    "rowhide" => {
                        let id = id_of(win, cx, &arg);
                        cx.update_window(win.into(), |_, window, cx| {
                            window.click(flottille_window::bots::bot_row_hide_entry_id(&id), cx)
                        })
                        .ok();
                    }
                    "click" => {
                        cx.update_window(win.into(), |_, window, cx| {
                            let id = gpui_kit::ElementId::Name(arg.clone().into());
                            if window.try_find(id.clone()).is_some() {
                                window.click(id, cx);
                            } else {
                                eprintln!("missing {arg}");
                            }
                        })
                        .ok();
                    }
                    "wait" => wait(cx, arg.parse().unwrap()).await,
                    "shot" => shot(cx, &arg).await,
                    other => eprintln!("unknown step {other}"),
                }
                wait(cx, 500).await;
            }
            eprintln!("steps done");
            std::process::exit(0);
        })
        .detach();
    });
}
