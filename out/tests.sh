#!/bin/bash
# the whole window's tests, each in a process of its own, the failures kept
mkdir -p out
cargo clippy -p flottille -p flottille-window --all-targets --message-format short 2>&1 | grep -E "^crates.*(error|warning)|^error|Finished" | sort -u
cargo clippy -p flottille --all-targets 2>&1 | grep -A12 "^error" | head -400
cargo test --no-run -p flottille $GROUPS_OF >/dev/null 2>&1 || exit 1
curl -LsSf https://get.nexte.st/0.9.114/linux | tar zxf - -C ~/.cargo/bin
cargo nextest run -p flottille $GROUPS_OF --no-fail-fast --retries 1 --color never "$@" > out/nextest.txt 2>&1
grep -E "^ +(TRY 2 FAIL|TIMEOUT|TRY 2 TMT)|Summary" out/nextest.txt | sort -u
