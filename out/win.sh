#!/bin/bash
cargo clippy -p flottille-window --all-targets --message-format short -- -D warnings
cargo clippy -p flottille-window --all-targets -- -D warnings
cargo test -p flottille-window --no-fail-fast
