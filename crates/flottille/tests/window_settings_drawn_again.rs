//! Settings drawn again write nothing (#2016): the main area that draws their modal reads their
//! page for its header, never updates it, so a view that reads the page is not drawn again each
//! time the main area is, as at each change of the sessions. On GPUI's test platform in front of
//! a real daemon in temporary folders. No window opens on a screen.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::User;
use flottille_window::Shell;
use flottille_window::shell::Selection;
use gpui_design_system::omarchy::Environment;
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, div, px, size,
};

/// A view that reads a page while it draws, as a view of its own would: it counts its renders.
struct ReadsPage<T: 'static> {
    page: Option<Entity<T>>,
    renders: usize,
}

impl<T: 'static> Render for ReadsPage<T> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        if let Some(page) = &self.page {
            let _ = page.read(cx);
        }
        div()
    }
}

/// The shell beside the view that reads its page.
struct Around<T: 'static> {
    shell: Entity<Shell>,
    reader: Entity<ReadsPage<T>>,
}

impl<T: 'static> Render for Around<T> {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(self.reader.clone())
            .child(self.shell.clone())
    }
}

fn user() -> User {
    let user = User::with_fake_providers();
    std::fs::write(user.path("os-release"), "NAME=Test\nID=test\n").unwrap();
    user
}

fn window<'a, T: 'static>(
    user: &User,
    cx: &'a mut TestAppContext,
) -> (Entity<Around<T>>, &'a mut VisualTestContext) {
    let env = Environment {
        os_release: user.path("os-release"),
        state_home: user.path("state"),
    };
    cx.update(|cx| flottille_window::init_with(env, cx));
    let connect: flottille_window::link::Connect = Arc::new(user.connector());
    let (around, cx) = cx.add_window_view(|window, cx| Around {
        shell: cx.new(|cx| Shell::new_polled(connect, window, cx)),
        reader: cx.new(|_| ReadsPage {
            page: None,
            renders: 0,
        }),
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    (around, cx)
}

fn until(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    check: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        shell.update_in(cx, |shell, window, cx| shell.poll(window, cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if check(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn frame(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

/// The reader given `page`, then the window at rest: how many times the reader was drawn once
/// the main area was drawn again three times, as the shell draws it at each change of the
/// sessions, less before.
fn renders_while_the_main_area_is_drawn_again<T: 'static>(
    around: &Entity<Around<T>>,
    page: Entity<T>,
    cx: &mut VisualTestContext,
) -> usize {
    let (shell, reader) = around.read_with(cx, |a, _| (a.shell.clone(), a.reader.clone()));
    reader.update(cx, |reader, cx| {
        reader.page = Some(page);
        cx.notify();
    });
    for _ in 0..60 {
        frame(cx);
    }
    let renders = |cx: &mut VisualTestContext| reader.read_with(cx, |r, _| r.renders);
    let before = renders(cx);
    let main = shell.read_with(cx, |s, _| s.main().clone());
    for _ in 0..3 {
        main.update(cx, |_, cx| cx.notify());
        frame(cx);
    }
    renders(cx) - before
}

#[gpui_kit::test]
fn settings_drawn_again_leave_the_views_that_read_them_as_they_are(cx: &mut TestAppContext) {
    let user = user();
    let (around, cx) = window(&user, cx);
    let shell = around.read_with(cx, |a, _| a.shell.clone());
    shell.update_in(cx, |s, window, cx| s.open(Selection::Settings, window, cx));
    until(&shell, cx, "the settings are shown", |cx| {
        shell.read_with(cx, |s, cx| s.main().read(cx).settings_page().is_some())
    });
    let page = shell
        .read_with(cx, |s, cx| s.main().read(cx).settings_page().cloned())
        .unwrap();

    assert_eq!(
        renders_while_the_main_area_is_drawn_again(&around, page, cx),
        0,
        "the view that reads the settings is not drawn again"
    );
}
