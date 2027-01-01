//! The test binary `group_agents`: the agents Flottille runs: ACP, the providers, the gate and the tools an agent is given.
//!
//! Each test file stays in `tests/` and is a module of this binary, so a test is named
//! `<file>::<test>` and `cargo test -p flottille --test group_agents <file>::` runs one file
//! (`AGENTS.md`, "Adding a test file", says how a new one joins a group).
//!
//! On Linux alone: their agents run confined commands, which macOS refuses (`src/confine.rs`), and they read
//! `/proc`.
#![cfg(target_os = "linux")]

#[path = "../common/mod.rs"]
mod common;

#[path = "../about.rs"]
mod about;
#[path = "../account_folders.rs"]
mod account_folders;
#[path = "../agent_actions.rs"]
mod agent_actions;
#[path = "../agent_messages.rs"]
mod agent_messages;
#[path = "../agent_runs_on.rs"]
mod agent_runs_on;
#[path = "../agents.rs"]
mod agents;
#[path = "../approvals.rs"]
mod approvals;
#[path = "../bot_account.rs"]
mod bot_account;
#[path = "../bot_agents.rs"]
mod bot_agents;
#[path = "../bot_attached_sessions.rs"]
mod bot_attached_sessions;
#[path = "../bot_ceiling.rs"]
mod bot_ceiling;
#[path = "../bot_coming.rs"]
mod bot_coming;
#[path = "../bot_compaction.rs"]
mod bot_compaction;
#[path = "../bot_create.rs"]
mod bot_create;
#[path = "../bot_face.rs"]
mod bot_face;
#[path = "../bot_handoff.rs"]
mod bot_handoff;
#[path = "../bot_hide.rs"]
mod bot_hide;
#[path = "../bot_listens.rs"]
mod bot_listens;
#[path = "../bot_memory.rs"]
mod bot_memory;
#[path = "../bot_memory_cli.rs"]
mod bot_memory_cli;
#[path = "../bot_no_home.rs"]
mod bot_no_home;
#[path = "../bot_notebook.rs"]
mod bot_notebook;
#[path = "../bot_past.rs"]
mod bot_past;
#[path = "../bot_proofs.rs"]
mod bot_proofs;
#[path = "../bot_provider.rs"]
mod bot_provider;
#[path = "../bot_questions.rs"]
mod bot_questions;
#[path = "../bot_reads.rs"]
mod bot_reads;
#[path = "../bot_routine_runs.rs"]
mod bot_routine_runs;
#[path = "../bot_routines.rs"]
mod bot_routines;
#[path = "../bot_rules.rs"]
mod bot_rules;
#[path = "../bot_scope.rs"]
mod bot_scope;
#[path = "../bot_sessions.rs"]
mod bot_sessions;
#[path = "../bot_sessions_all.rs"]
mod bot_sessions_all;
#[path = "../bot_talk.rs"]
mod bot_talk;
#[path = "../bot_tasks.rs"]
mod bot_tasks;
#[path = "../bot_tell.rs"]
mod bot_tell;
#[path = "../bot_user_sessions.rs"]
mod bot_user_sessions;
#[path = "../bots.rs"]
mod bots;
#[path = "../bridge.rs"]
mod bridge;
#[path = "../claude.rs"]
mod claude;
#[path = "../claude_accounts.rs"]
mod claude_accounts;
#[path = "../claude_import.rs"]
mod claude_import;
#[path = "../codex.rs"]
mod codex;
#[path = "../codex_accounts.rs"]
mod codex_accounts;
#[path = "../codex_bridge.rs"]
mod codex_bridge;
#[path = "../codex_check.rs"]
mod codex_check;
#[path = "../command_filters.rs"]
mod command_filters;
#[path = "../expired_login.rs"]
mod expired_login;
#[path = "../follows.rs"]
mod follows;
#[path = "../fs_outline.rs"]
mod fs_outline;
#[path = "../full_mode.rs"]
mod full_mode;
#[path = "../full_runs.rs"]
mod full_runs;
#[path = "../judge.rs"]
mod judge;
#[path = "../models_left.rs"]
mod models_left;
#[path = "../models_listing.rs"]
mod models_listing;
#[path = "../opencode_accounts.rs"]
mod opencode_accounts;
#[path = "../opencode_check.rs"]
mod opencode_check;
#[path = "../opencode_limits.rs"]
mod opencode_limits;
#[path = "../private_mounts.rs"]
mod private_mounts;
#[path = "../program_accounts.rs"]
mod program_accounts;
#[path = "../providers.rs"]
mod providers;
#[path = "../quota.rs"]
mod quota;
#[path = "../real_programs.rs"]
mod real_programs;
#[path = "../reload_tools.rs"]
mod reload_tools;
#[path = "../replaced_binary.rs"]
mod replaced_binary;
#[path = "../rules.rs"]
mod rules;
#[path = "../sign_in.rs"]
mod sign_in;
#[path = "../tool_results.rs"]
mod tool_results;
#[path = "../turn_usage.rs"]
mod turn_usage;
#[path = "../unchanged_file.rs"]
mod unchanged_file;
#[path = "../usage_stats.rs"]
mod usage_stats;
