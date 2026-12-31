//! The test binary `group_daemon`: the daemon, its protocol, the commands and the release and CI files.
//!
//! Each test file stays in `tests/` and is a module of this binary, so a test is named
//! `<file>::<test>` and `cargo test -p flottille --test group_daemon <file>::` runs one file
//! (`AGENTS.md`, "Adding a test file", says how a new one joins a group).
//!
//! On Linux alone: they read `/proc`, serve the session bus and the sound server of a Linux session, and run
//! confined commands, which macOS refuses (`src/confine.rs`).
#![cfg(target_os = "linux")]

#[path = "../common/mod.rs"]
mod common;
#[path = "../remote/mod.rs"]
mod remote;

#[path = "../android_apk.rs"]
mod android_apk;
#[path = "../appearance.rs"]
mod appearance;
#[path = "../apt_install.rs"]
mod apt_install;
#[path = "../cli_open.rs"]
mod cli_open;
#[path = "../cli_watch.rs"]
mod cli_watch;
#[path = "../commands.rs"]
mod commands;
#[path = "../commit_message.rs"]
mod commit_message;
#[path = "../daemon.rs"]
mod daemon;
#[path = "../daemon_at_rest.rs"]
mod daemon_at_rest;
#[path = "../daemon_start_wait.rs"]
mod daemon_start_wait;
#[path = "../desktop_entry.rs"]
mod desktop_entry;
#[path = "../desktop_notifications.rs"]
mod desktop_notifications;
#[path = "../developer.rs"]
mod developer;
#[path = "../developer_reports.rs"]
mod developer_reports;
#[path = "../fake_records.rs"]
mod fake_records;
#[path = "../families.rs"]
mod families;
#[path = "../gradle_downloads.rs"]
mod gradle_downloads;
#[path = "../images.rs"]
mod images;
#[path = "../inline_pictures.rs"]
mod inline_pictures;
#[path = "../large_store.rs"]
mod large_store;
#[path = "../message_paths.rs"]
mod message_paths;
#[path = "../no_leftovers.rs"]
mod no_leftovers;
#[path = "../notification_answers.rs"]
mod notification_answers;
#[path = "../notification_settings.rs"]
mod notification_settings;
#[path = "../notifications.rs"]
mod notifications;
#[path = "../programs.rs"]
mod programs;
#[path = "../protocol.rs"]
mod protocol;
#[path = "../read_commands.rs"]
mod read_commands;
#[path = "../read_images.rs"]
mod read_images;
#[path = "../release.rs"]
mod release;
#[path = "../show_link.rs"]
mod show_link;
#[path = "../stream_load.rs"]
mod stream_load;
#[path = "../subscriptions.rs"]
mod subscriptions;
#[path = "../timings.rs"]
mod timings;
#[path = "../told_notifications.rs"]
mod told_notifications;
#[path = "../tool_list_cost.rs"]
mod tool_list_cost;
#[path = "../update_another_machine.rs"]
mod update_another_machine;
#[path = "../update_next_channel.rs"]
mod update_next_channel;
#[path = "../update_restart.rs"]
mod update_restart;
#[path = "../update_staged.rs"]
mod update_staged;
#[path = "../update_when_idle.rs"]
mod update_when_idle;
#[path = "../whats_new.rs"]
mod whats_new;
#[path = "../window_parity.rs"]
mod window_parity;
