//! The test binary `group_forges`: forges, pull requests, workspaces and the services a project runs.
//!
//! Each test file stays in `tests/` and is a module of this binary, so a test is named
//! `<file>::<test>` and `cargo test -p flottille --test group_forges <file>::` runs one file
//! (`AGENTS.md`, "Adding a test file", says how a new one joins a group).
//!
//! On Linux alone: a workspace, a checkout and a service are made by confined commands, which macOS refuses
//! (`src/confine.rs`).
#![cfg(target_os = "linux")]

#[path = "../common/mod.rs"]
mod common;

#[path = "../commit_checks.rs"]
mod commit_checks;
#[path = "../cut_writes.rs"]
mod cut_writes;
#[path = "../doctor.rs"]
mod doctor;
#[path = "../doctor_forges.rs"]
mod doctor_forges;
#[path = "../edit_fields.rs"]
mod edit_fields;
#[path = "../forge_ci.rs"]
mod forge_ci;
#[path = "../forge_follow.rs"]
mod forge_follow;
#[path = "../forge_limit.rs"]
mod forge_limit;
#[path = "../forge_pipelines.rs"]
mod forge_pipelines;
#[path = "../forge_review.rs"]
mod forge_review;
#[path = "../forge_scopes.rs"]
mod forge_scopes;
#[path = "../forge_threads.rs"]
mod forge_threads;
#[path = "../forges.rs"]
mod forges;
#[path = "../gate_exception.rs"]
mod gate_exception;
#[path = "../git_writes.rs"]
mod git_writes;
#[path = "../message_checks.rs"]
mod message_checks;
#[path = "../nested_repositories.rs"]
mod nested_repositories;
#[path = "../pr_edit.rs"]
mod pr_edit;
#[path = "../services.rs"]
mod services;
#[path = "../stacked_base.rs"]
mod stacked_base;
#[path = "../workspace_actions.rs"]
mod workspace_actions;
#[path = "../workspace_reads.rs"]
mod workspace_reads;
#[path = "../workspace_setup_choice.rs"]
mod workspace_setup_choice;
#[path = "../workspace_teardown.rs"]
mod workspace_teardown;
#[path = "../workspaces.rs"]
mod workspaces;
