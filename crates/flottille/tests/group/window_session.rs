//! The test binary `group_window_session`: the window: a session's conversation, its cards, questions and sub-agents.
//!
//! Each test file stays in `tests/` and is a module of this binary, so a test is named
//! `<file>::<test>` and `cargo test -p flottille --test group_window_session <file>::` runs one file
//! (`AGENTS.md`, "Adding a test file", says how a new one joins a group).
//!
//! On Linux alone: their daemon runs confined commands, which macOS refuses (`src/confine.rs`). The window's
//! own tests, of its crate, run on the three systems.
#![cfg(target_os = "linux")]

#[path = "../common/mod.rs"]
mod common;
#[path = "../guard/mod.rs"]
mod guard;
#[path = "../kit_common/mod.rs"]
mod kit_common;
#[path = "../remote/mod.rs"]
mod remote;

#[path = "../window.rs"]
mod window;
#[path = "../window_about_all_machines.rs"]
mod window_about_all_machines;
#[path = "../window_above_field.rs"]
mod window_above_field;
#[path = "../window_accessibility.rs"]
mod window_accessibility;
#[path = "../window_attachments.rs"]
mod window_attachments;
#[path = "../window_bot_chat.rs"]
mod window_bot_chat;
#[path = "../window_bot_coming.rs"]
mod window_bot_coming;
#[path = "../window_bot_conversation.rs"]
mod window_bot_conversation;
#[path = "../window_bot_create.rs"]
mod window_bot_create;
#[path = "../window_bot_listens.rs"]
mod window_bot_listens;
#[path = "../window_bot_no_queue.rs"]
mod window_bot_no_queue;
#[path = "../window_bot_page.rs"]
mod window_bot_page;
#[path = "../window_bot_questions.rs"]
mod window_bot_questions;
#[path = "../window_bot_rail.rs"]
mod window_bot_rail;
#[path = "../window_bot_sessions_all.rs"]
mod window_bot_sessions_all;
#[path = "../window_bot_talk.rs"]
mod window_bot_talk;
#[path = "../window_bot_tasks.rs"]
mod window_bot_tasks;
#[path = "../window_bot_tell.rs"]
mod window_bot_tell;
#[path = "../window_bot_work.rs"]
mod window_bot_work;
#[path = "../window_browser.rs"]
mod window_browser;
#[path = "../window_cards.rs"]
mod window_cards;
#[path = "../window_catch_up.rs"]
mod window_catch_up;
#[path = "../window_charts.rs"]
mod window_charts;
#[path = "../window_choices_kept.rs"]
mod window_choices_kept;
#[path = "../window_code_colours.rs"]
mod window_code_colours;
#[path = "../window_commit_checks.rs"]
mod window_commit_checks;
#[path = "../window_conversation.rs"]
mod window_conversation;
#[path = "../window_conversation_loading.rs"]
mod window_conversation_loading;
#[path = "../window_diagrams.rs"]
mod window_diagrams;
#[path = "../window_ended_section.rs"]
mod window_ended_section;
#[path = "../window_ghost_runs.rs"]
mod window_ghost_runs;
#[path = "../window_header_title.rs"]
mod window_header_title;
#[path = "../window_inline_pictures.rs"]
mod window_inline_pictures;
#[path = "../window_launched_requests.rs"]
mod window_launched_requests;
#[path = "../window_memory_steps.rs"]
mod window_memory_steps;
#[path = "../window_message_checks.rs"]
mod window_message_checks;
#[path = "../window_message_paths.rs"]
mod window_message_paths;
#[path = "../window_models.rs"]
mod window_models;
#[path = "../window_new_session_page.rs"]
mod window_new_session_page;
#[path = "../window_page_follow.rs"]
mod window_page_follow;
#[path = "../window_pilot_leads.rs"]
mod window_pilot_leads;
#[path = "../window_pinned_session.rs"]
mod window_pinned_session;
#[path = "../window_question_layout.rs"]
mod window_question_layout;
#[path = "../window_questions.rs"]
mod window_questions;
#[path = "../window_quotes.rs"]
mod window_quotes;
#[path = "../window_rail_runs.rs"]
mod window_rail_runs;
#[path = "../window_remote_browser.rs"]
mod window_remote_browser;
#[path = "../window_remote_rail_runs.rs"]
mod window_remote_rail_runs;
#[path = "../window_run_line.rs"]
mod window_run_line;
#[path = "../window_runs_on.rs"]
mod window_runs_on;
#[path = "../window_sent_in_sight.rs"]
mod window_sent_in_sight;
#[path = "../window_session_options.rs"]
mod window_session_options;
#[path = "../window_session_over_bot.rs"]
mod window_session_over_bot;
#[path = "../window_session_steps.rs"]
mod window_session_steps;
#[path = "../window_session_subject.rs"]
mod window_session_subject;
#[path = "../window_session_titles.rs"]
mod window_session_titles;
#[path = "../window_sessions.rs"]
mod window_sessions;
#[path = "../window_shell_session.rs"]
mod window_shell_session;
#[path = "../window_started_by.rs"]
mod window_started_by;
#[path = "../window_steps.rs"]
mod window_steps;
#[path = "../window_stream_markdown.rs"]
mod window_stream_markdown;
#[path = "../window_sub_agents.rs"]
mod window_sub_agents;
#[path = "../window_tools.rs"]
mod window_tools;
