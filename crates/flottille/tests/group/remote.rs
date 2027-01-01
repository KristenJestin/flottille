//! The test binary `group_remote`: connections, the vault, MCP and everything that reaches another machine.
//!
//! Each test file stays in `tests/` and is a module of this binary, so a test is named
//! `<file>::<test>` and `cargo test -p flottille --test group_remote <file>::` runs one file
//! (`AGENTS.md`, "Adding a test file", says how a new one joins a group).
//!
//! On Linux alone: they are of the sandbox itself, of the Secret Service, and of connections, whose programs are
//! confined: macOS refuses them (`src/confine.rs`).
#![cfg(target_os = "linux")]

#[path = "../common/mod.rs"]
mod common;
#[path = "../remote/mod.rs"]
mod remote;

#[path = "../about_all_machines.rs"]
mod about_all_machines;
#[path = "../bot_models.rs"]
mod bot_models;
#[path = "../bot_models_suggested.rs"]
mod bot_models_suggested;
#[path = "../bot_starts.rs"]
mod bot_starts;
#[path = "../brief_masked.rs"]
mod brief_masked;
#[path = "../connection_requests.rs"]
mod connection_requests;
#[path = "../connection_secrets.rs"]
mod connection_secrets;
#[path = "../connection_share.rs"]
mod connection_share;
#[path = "../connections.rs"]
mod connections;
#[path = "../connections_agent_browser.rs"]
mod connections_agent_browser;
#[path = "../connections_system_browser.rs"]
mod connections_system_browser;
#[path = "../far_rest.rs"]
mod far_rest;
#[path = "../launch_accounts.rs"]
mod launch_accounts;
#[path = "../launch_starts.rs"]
mod launch_starts;
#[path = "../mcp.rs"]
mod mcp;
#[path = "../model_provider.rs"]
mod model_provider;
#[path = "../remote_accounts.rs"]
mod remote_accounts;
#[path = "../remote_asks.rs"]
mod remote_asks;
#[path = "../remote_bot_attached_sessions.rs"]
mod remote_bot_attached_sessions;
#[path = "../remote_bot_coming.rs"]
mod remote_bot_coming;
#[path = "../remote_bot_launches.rs"]
mod remote_bot_launches;
#[path = "../remote_bot_listens.rs"]
mod remote_bot_listens;
#[path = "../remote_bot_past.rs"]
mod remote_bot_past;
#[path = "../remote_bot_project.rs"]
mod remote_bot_project;
#[path = "../remote_bot_reads.rs"]
mod remote_bot_reads;
#[path = "../remote_bot_rules.rs"]
mod remote_bot_rules;
#[path = "../remote_bot_scope.rs"]
mod remote_bot_scope;
#[path = "../remote_bot_sessions.rs"]
mod remote_bot_sessions;
#[path = "../remote_bot_sessions_all.rs"]
mod remote_bot_sessions_all;
#[path = "../remote_bot_shows.rs"]
mod remote_bot_shows;
#[path = "../remote_bot_talk.rs"]
mod remote_bot_talk;
#[path = "../remote_bot_writes.rs"]
mod remote_bot_writes;
#[path = "../remote_bots.rs"]
mod remote_bots;
#[path = "../remote_browser_upload.rs"]
mod remote_browser_upload;
#[path = "../remote_child.rs"]
mod remote_child;
#[path = "../remote_close.rs"]
mod remote_close;
#[path = "../remote_code.rs"]
mod remote_code;
#[path = "../remote_commands.rs"]
mod remote_commands;
#[path = "../remote_deliveries.rs"]
mod remote_deliveries;
#[path = "../remote_done.rs"]
mod remote_done;
#[path = "../remote_files.rs"]
mod remote_files;
#[path = "../remote_follows.rs"]
mod remote_follows;
#[path = "../remote_ghosts.rs"]
mod remote_ghosts;
#[path = "../remote_hub.rs"]
mod remote_hub;
#[path = "../remote_hub_only.rs"]
mod remote_hub_only;
#[path = "../remote_in_front.rs"]
mod remote_in_front;
#[path = "../remote_keys.rs"]
mod remote_keys;
#[path = "../remote_launch.rs"]
mod remote_launch;
#[path = "../remote_led.rs"]
mod remote_led;
#[path = "../remote_link.rs"]
mod remote_link;
#[path = "../remote_listed_state.rs"]
mod remote_listed_state;
#[path = "../remote_machines_told.rs"]
mod remote_machines_told;
#[path = "../remote_memory_left.rs"]
mod remote_memory_left;
#[path = "../remote_phone.rs"]
mod remote_phone;
#[path = "../remote_project_needs.rs"]
mod remote_project_needs;
#[path = "../remote_project_travels.rs"]
mod remote_project_travels;
#[path = "../remote_project_work.rs"]
mod remote_project_work;
#[path = "../remote_quotes.rs"]
mod remote_quotes;
#[path = "../remote_relay.rs"]
mod remote_relay;
#[path = "../remote_removal.rs"]
mod remote_removal;
#[path = "../remote_requests.rs"]
mod remote_requests;
#[path = "../remote_rings.rs"]
mod remote_rings;
#[path = "../remote_session_tools.rs"]
mod remote_session_tools;
#[path = "../remote_sessions.rs"]
mod remote_sessions;
#[path = "../remote_settings.rs"]
mod remote_settings;
#[path = "../remote_stand_in_deliveries.rs"]
mod remote_stand_in_deliveries;
#[path = "../remote_told_again.rs"]
mod remote_told_again;
#[path = "../remote_tree_mode.rs"]
mod remote_tree_mode;
#[path = "../remote_tunnels.rs"]
mod remote_tunnels;
#[path = "../remote_uploads.rs"]
mod remote_uploads;
#[path = "../remote_user_lines.rs"]
mod remote_user_lines;
#[path = "../shared_settings.rs"]
mod shared_settings;
#[path = "../shared_settings_often.rs"]
mod shared_settings_often;
#[path = "../shared_values.rs"]
mod shared_values;
#[path = "../ssh_agent.rs"]
mod ssh_agent;
#[path = "../ssh_files.rs"]
mod ssh_files;
#[path = "../tree_parity.rs"]
mod tree_parity;
#[path = "../vault.rs"]
mod vault;
#[path = "../vault_ask.rs"]
mod vault_ask;
#[path = "../vault_groups.rs"]
mod vault_groups;
#[path = "../vault_propose.rs"]
mod vault_propose;
#[path = "../vault_share.rs"]
mod vault_share;
#[path = "../vault_urls.rs"]
mod vault_urls;
#[path = "../vault_uses.rs"]
mod vault_uses;
#[path = "../web.rs"]
mod web;
#[path = "../web_entries.rs"]
mod web_entries;
#[path = "../web_search.rs"]
mod web_search;
