#!/bin/bash
mkdir -p out
cargo fix --lib -p flottille-window --allow-dirty --allow-staged --broken-code
cargo fmt
git diff -- crates > out/fix.patch
cargo clippy -p flottille-window --lib --message-format short
cargo clippy -p flottille-window --lib
