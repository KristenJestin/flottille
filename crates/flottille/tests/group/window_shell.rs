//! The test binary `group_window_shell`: the window: its shell (settings, connections, projects, the composer).
//!
//! Each test file stays in `tests/` and is a module of this binary, so a test is named
//! `<file>::<test>` and `cargo test -p flottille --test group_window_shell <file>::` runs one file
//! (`AGENTS.md`, "Adding a test file", says how a new one joins a group).
//!
//! On Linux alone: their daemon runs confined commands, which macOS refuses (`src/confine.rs`). The window's
//! own tests, of its crate, run on the three systems.
#![cfg(target_os = "linux")]

#[path = "../common/mod.rs"]
mod common;
#[path = "../guard/mod.rs"]
mod guard;
#[path = "../remote/mod.rs"]
mod remote;

#[path = "../window_accounts.rs"]
mod window_accounts;
#[path = "../window_all_machines.rs"]
mod window_all_machines;
#[path = "../window_all_machines_settings.rs"]
mod window_all_machines_settings;
#[path = "../window_all_settings.rs"]
mod window_all_settings;
#[path = "../window_allow_files.rs"]
mod window_allow_files;
#[path = "../window_any_machine.rs"]
mod window_any_machine;
#[path = "../window_appearance.rs"]
mod window_appearance;
#[path = "../window_attached_files.rs"]
mod window_attached_files;
#[path = "../window_blocked.rs"]
mod window_blocked;
#[path = "../window_bot_dialogs.rs"]
mod window_bot_dialogs;
#[path = "../window_bot_face.rs"]
mod window_bot_face;
#[path = "../window_bot_form.rs"]
mod window_bot_form;
#[path = "../window_bot_sessions.rs"]
mod window_bot_sessions;
#[path = "../window_bot_state_once.rs"]
mod window_bot_state_once;
#[path = "../window_bots.rs"]
mod window_bots;
#[path = "../window_bots_section.rs"]
mod window_bots_section;
#[path = "../window_centre.rs"]
mod window_centre;
#[path = "../window_clicks.rs"]
mod window_clicks;
#[path = "../window_code_copy.rs"]
mod window_code_copy;
#[path = "../window_composer_tokens.rs"]
mod window_composer_tokens;
#[path = "../window_connection_requests.rs"]
mod window_connection_requests;
#[path = "../window_connection_share.rs"]
mod window_connection_share;
#[path = "../window_connections.rs"]
mod window_connections;
#[path = "../window_desktop_notifications.rs"]
mod window_desktop_notifications;
#[path = "../window_developer_reports.rs"]
mod window_developer_reports;
#[path = "../window_dialog_focus.rs"]
mod window_dialog_focus;
#[path = "../window_dialogs_drawn_again.rs"]
mod window_dialogs_drawn_again;
#[path = "../window_drafts.rs"]
mod window_drafts;
#[path = "../window_every_machine.rs"]
mod window_every_machine;
#[path = "../window_face_maker.rs"]
mod window_face_maker;
#[path = "../window_first_frame.rs"]
mod window_first_frame;
#[path = "../window_folds.rs"]
mod window_folds;
#[path = "../window_frames.rs"]
mod window_frames;
#[path = "../window_health_check.rs"]
mod window_health_check;
#[path = "../window_hidden_bots.rs"]
mod window_hidden_bots;
#[path = "../window_hidden_projects.rs"]
mod window_hidden_projects;
#[path = "../window_instance.rs"]
mod window_instance;
#[path = "../window_link.rs"]
mod window_link;
#[path = "../window_list.rs"]
mod window_list;
#[path = "../window_list_closed.rs"]
mod window_list_closed;
#[path = "../window_long_history.rs"]
mod window_long_history;
#[path = "../window_machines.rs"]
mod window_machines;
#[path = "../window_memory_settings.rs"]
mod window_memory_settings;
#[path = "../window_menus.rs"]
mod window_menus;
#[path = "../window_modal_width.rs"]
mod window_modal_width;
#[path = "../window_new_project.rs"]
mod window_new_project;
#[path = "../window_new_session_dialog.rs"]
mod window_new_session_dialog;
#[path = "../window_no_bot.rs"]
mod window_no_bot;
#[path = "../window_not_ready.rs"]
mod window_not_ready;
#[path = "../window_notification_settings.rs"]
mod window_notification_settings;
#[path = "../window_notifications.rs"]
mod window_notifications;
#[path = "../window_older_machine.rs"]
mod window_older_machine;
#[path = "../window_one_list.rs"]
mod window_one_list;
#[path = "../window_open_bot.rs"]
mod window_open_bot;
#[path = "../window_open_session.rs"]
mod window_open_session;
#[path = "../window_page_made_again.rs"]
mod window_page_made_again;
#[path = "../window_page_reads.rs"]
mod window_page_reads;
#[path = "../window_pasted_text.rs"]
mod window_pasted_text;
#[path = "../window_pictures.rs"]
mod window_pictures;
#[path = "../window_programs.rs"]
mod window_programs;
#[path = "../window_project_images.rs"]
mod window_project_images;
#[path = "../window_project_machines.rs"]
mod window_project_machines;
#[path = "../window_project_order.rs"]
mod window_project_order;
#[path = "../window_project_page.rs"]
mod window_project_page;
#[path = "../window_project_sessions.rs"]
mod window_project_sessions;
#[path = "../window_project_settings.rs"]
mod window_project_settings;
#[path = "../window_project_settings_machines.rs"]
mod window_project_settings_machines;
#[path = "../window_project_settings_page.rs"]
mod window_project_settings_page;
#[path = "../window_project_vault.rs"]
mod window_project_vault;
#[path = "../window_raise.rs"]
mod window_raise;
#[path = "../window_refresh.rs"]
mod window_refresh;
#[path = "../window_remote_blocked.rs"]
mod window_remote_blocked;
#[path = "../window_remote_model.rs"]
mod window_remote_model;
#[path = "../window_remote_tree.rs"]
mod window_remote_tree;
#[path = "../window_repositories.rs"]
mod window_repositories;
#[path = "../window_restart_after_stop.rs"]
mod window_restart_after_stop;
#[path = "../window_row_menus.rs"]
mod window_row_menus;
#[path = "../window_runners.rs"]
mod window_runners;
#[path = "../window_selection.rs"]
mod window_selection;
#[path = "../window_services.rs"]
mod window_services;
#[path = "../window_settings.rs"]
mod window_settings;
#[path = "../window_settings_connections.rs"]
mod window_settings_connections;
#[path = "../window_settings_crew.rs"]
mod window_settings_crew;
#[path = "../window_settings_drawn_again.rs"]
mod window_settings_drawn_again;
#[path = "../window_settings_machines.rs"]
mod window_settings_machines;
#[path = "../window_settings_notifications.rs"]
mod window_settings_notifications;
#[path = "../window_settings_page.rs"]
mod window_settings_page;
#[path = "../window_settings_programs.rs"]
mod window_settings_programs;
#[path = "../window_settings_uses.rs"]
mod window_settings_uses;
#[path = "../window_setup_output.rs"]
mod window_setup_output;
#[path = "../window_sidebar.rs"]
mod window_sidebar;
#[path = "../window_sign_in.rs"]
mod window_sign_in;
#[path = "../window_switcher.rs"]
mod window_switcher;
#[path = "../window_task_params.rs"]
mod window_task_params;
#[path = "../window_task_restart.rs"]
mod window_task_restart;
#[path = "../window_this_machine_behind.rs"]
mod window_this_machine_behind;
#[path = "../window_timings.rs"]
mod window_timings;
#[path = "../window_title_rule.rs"]
mod window_title_rule;
#[path = "../window_toasts.rs"]
mod window_toasts;
#[path = "../window_told_centre.rs"]
mod window_told_centre;
#[path = "../window_tunnels.rs"]
mod window_tunnels;
#[path = "../window_unconfigured.rs"]
mod window_unconfigured;
#[path = "../window_update.rs"]
mod window_update;
#[path = "../window_usage.rs"]
mod window_usage;
#[path = "../window_vault.rs"]
mod window_vault;
#[path = "../window_vault_ask.rs"]
mod window_vault_ask;
#[path = "../window_vault_share.rs"]
mod window_vault_share;
#[path = "../window_web_key.rs"]
mod window_web_key;
#[path = "../window_whats_new.rs"]
mod window_whats_new;
#[path = "../window_whole_list.rs"]
mod window_whole_list;
#[path = "../window_words_whole.rs"]
mod window_words_whole;
#[path = "../windows.rs"]
mod windows;
