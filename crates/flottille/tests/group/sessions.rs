//! The test binary `group_sessions`: sessions and their tree: starting, waking, leading, following and ending them.
//!
//! Each test file stays in `tests/` and is a module of this binary, so a test is named
//! `<file>::<test>` and `cargo test -p flottille --test group_sessions <file>::` runs one file
//! (`AGENTS.md`, "Adding a test file", says how a new one joins a group).
//!
//! On Linux alone: their sessions run confined commands and work in workspaces, whose git is confined too:
//! macOS refuses both (`src/confine.rs`).
#![cfg(target_os = "linux")]

#[path = "../common/mod.rs"]
mod common;

#[path = "../attached_files.rs"]
mod attached_files;
#[path = "../bot_project.rs"]
mod bot_project;
#[path = "../cli_agent.rs"]
mod cli_agent;
#[path = "../cli_follow.rs"]
mod cli_follow;
#[path = "../cli_name.rs"]
mod cli_name;
#[path = "../compaction.rs"]
mod compaction;
#[path = "../conversation.rs"]
mod conversation;
#[path = "../cross_project.rs"]
mod cross_project;
#[path = "../far_calls.rs"]
mod far_calls;
#[path = "../far_folders.rs"]
mod far_folders;
#[path = "../far_starts.rs"]
mod far_starts;
#[path = "../inactive.rs"]
mod inactive;
#[path = "../items.rs"]
mod items;
#[path = "../launched_tree.rs"]
mod launched_tree;
#[path = "../led_sessions.rs"]
mod led_sessions;
#[path = "../memory_corrections.rs"]
mod memory_corrections;
#[path = "../memory_digest.rs"]
mod memory_digest;
#[path = "../memory_left.rs"]
mod memory_left;
#[path = "../memory_notes.rs"]
mod memory_notes;
#[path = "../memory_records.rs"]
mod memory_records;
#[path = "../memory_stale.rs"]
mod memory_stale;
#[path = "../new_session.rs"]
mod new_session;
#[path = "../pilot.rs"]
mod pilot;
#[path = "../pilot_wakes.rs"]
mod pilot_wakes;
#[path = "../pinned_sessions.rs"]
mod pinned_sessions;
#[path = "../questions.rs"]
mod questions;
#[path = "../quotes.rs"]
mod quotes;
#[path = "../replaced_secrets.rs"]
mod replaced_secrets;
#[path = "../restart.rs"]
mod restart;
#[path = "../review.rs"]
mod review;
#[path = "../routine_events.rs"]
mod routine_events;
#[path = "../routine_items.rs"]
mod routine_items;
#[path = "../routine_tool.rs"]
mod routine_tool;
#[path = "../routines.rs"]
mod routines;
#[path = "../runs.rs"]
mod runs;
#[path = "../runs_after_restart.rs"]
mod runs_after_restart;
#[path = "../session_account.rs"]
mod session_account;
#[path = "../session_blocked.rs"]
mod session_blocked;
#[path = "../session_end.rs"]
mod session_end;
#[path = "../session_follow.rs"]
mod session_follow;
#[path = "../session_leave.rs"]
mod session_leave;
#[path = "../session_options.rs"]
mod session_options;
#[path = "../session_read.rs"]
mod session_read;
#[path = "../session_subject.rs"]
mod session_subject;
#[path = "../session_title.rs"]
mod session_title;
#[path = "../session_titles.rs"]
mod session_titles;
#[path = "../task_copy.rs"]
mod task_copy;
#[path = "../task_history.rs"]
mod task_history;
#[path = "../task_params.rs"]
mod task_params;
#[path = "../task_restart.rs"]
mod task_restart;
#[path = "../tasks.rs"]
mod tasks;
#[path = "../title_rule.rs"]
mod title_rule;
#[path = "../told_again.rs"]
mod told_again;
#[path = "../tree.rs"]
mod tree;
#[path = "../unanswered.rs"]
mod unanswered;
#[path = "../unqueue.rs"]
mod unqueue;
#[path = "../user_lines.rs"]
mod user_lines;
#[path = "../wake.rs"]
mod wake;
