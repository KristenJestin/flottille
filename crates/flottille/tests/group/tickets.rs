//! The test binary `group_tickets`: tickets and the projects they belong to.
//!
//! Each test file stays in `tests/` and is a module of this binary, so a test is named
//! `<file>::<test>` and `cargo test -p flottille --test group_tickets <file>::` runs one file
//! (`AGENTS.md`, "Adding a test file", says how a new one joins a group).
//!
//! On Linux alone: their workspaces and their checks are confined commands, which macOS refuses
//! (`src/confine.rs`).
#![cfg(target_os = "linux")]

#[path = "../common/mod.rs"]
mod common;

#[path = "../add_a_project.rs"]
mod add_a_project;
#[path = "../done.rs"]
mod done;
#[path = "../extensions.rs"]
mod extensions;
#[path = "../feature_keys.rs"]
mod feature_keys;
#[path = "../outside_incidents.rs"]
mod outside_incidents;
#[path = "../project_command.rs"]
mod project_command;
#[path = "../project_work.rs"]
mod project_work;
#[path = "../projects.rs"]
mod projects;
#[path = "../skills.rs"]
mod skills;
#[path = "../ticket_description_parts.rs"]
mod ticket_description_parts;
#[path = "../ticket_edit_rest.rs"]
mod ticket_edit_rest;
#[path = "../ticket_fields.rs"]
mod ticket_fields;
#[path = "../ticket_jira_replies.rs"]
mod ticket_jira_replies;
#[path = "../ticket_jira_review.rs"]
mod ticket_jira_review;
#[path = "../ticket_links.rs"]
mod ticket_links;
#[path = "../ticket_milestones.rs"]
mod ticket_milestones;
#[path = "../ticket_versions.rs"]
mod ticket_versions;
#[path = "../ticket_worklog.rs"]
mod ticket_worklog;
#[path = "../tickets.rs"]
mod tickets;
