//! What the window suites of the shared parts share: a desktop of temporary files, and ways to count frames.
#![allow(dead_code)]

pub mod client;

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_design_system::omarchy::Environment;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, Entity, TestAppContext, VisualTestContext};

/// A desktop of temporary files: an os-release and a state folder.
pub struct Desktop {
    pub dir: tempfile::TempDir,
}

impl Desktop {
    pub fn new(omarchy: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let id = if omarchy { "omarchy" } else { "arch" };
        std::fs::write(
            dir.path().join("os-release"),
            format!("NAME=Test\nID={id}\n"),
        )
        .unwrap();
        Self { dir }
    }

    pub fn env(&self) -> Environment {
        Environment {
            os_release: self.dir.path().join("os-release"),
            state_home: self.dir.path().join("state"),
        }
    }

    pub fn write_colors(&self, text: &str) {
        let path = self.env().colors_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
    }
}

pub fn init(cx: &mut TestAppContext, env: Environment) {
    cx.update(|cx| flottille_window::init_with(env, cx));
    cx.run_until_parked();
}

/// The picture of the machine `name` (`None`: this one) in a choice, as [`pictured`] says it: the
/// icon and the colour the member list signs it with.
pub fn machine_of(
    shell: &Entity<flottille_window::Shell>,
    name: Option<&str>,
    cx: &mut VisualTestContext,
) -> String {
    shell.read_with(cx, |shell, cx| {
        let machines = shell.machines().read(cx);
        let read = machines.machines().expect("the machines are read");
        let choice = flottille_window::machines::choices(read)
            .into_iter()
            .find(|choice| choice.name.as_deref() == name)
            .expect("a machine of the list");
        format!("machine:{}-{}", choice.icon, choice.colour)
    })
}

/// The picture a choice draws in its place `seat` (`machine-picker-leading`), by what it is of:
/// `machine:server-teal`, `project:atlas`. `None` while the place is not drawn, or is empty.
pub fn pictured(cx: &mut VisualTestContext, seat: &str) -> Option<String> {
    let seat = seat.to_owned();
    cx.update(|window, _| {
        window.try_find(seat.clone())?;
        let drawn = window.within(seat).elements();
        drawn
            .iter()
            .find_map(|element| match element.path().last() {
                Some(ElementId::Name(name)) if name.contains(':') => Some(name.to_string()),
                _ => None,
            })
    })
}

/// Counts every time `entity` asks to be redrawn: a timer tick, a state change, an animation
/// frame all go through `notify`.
pub fn count_redraws<T: 'static>(
    entity: &Entity<T>,
    cx: &mut VisualTestContext,
) -> Rc<Cell<usize>> {
    let count = Rc::new(Cell::new(0));
    let seen = count.clone();
    cx.update(|_, cx| {
        cx.observe(entity, move |_, _| seen.set(seen.get() + 1))
            .detach();
    });
    count
}

pub fn advance(cx: &mut VisualTestContext, by: Duration) {
    let step = Duration::from_millis(16);
    let mut gone = Duration::ZERO;
    while gone < by {
        cx.executor().advance_clock(step);
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        gone += step;
    }
}

pub fn pending_frames(cx: &mut VisualTestContext) -> usize {
    cx.update(|window, cx| window.simulate_next_frame(cx))
}
