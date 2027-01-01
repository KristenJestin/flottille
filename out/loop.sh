#!/bin/bash
mkdir -p out
for i in 1 2 3 4; do
  cargo fix --lib -p flottille-window --allow-dirty --allow-staged --broken-code >/dev/null 2>&1
  cargo clippy -p flottille-window --lib > out/c$i.txt 2>&1
  grep -qE "^(warning|error)" out/c$i.txt || break
  python3 out/unused.py out/c$i.txt | tee out/u$i.txt
  grep -q "^rm" out/u$i.txt || break
done
cargo fix -p flottille --tests --allow-dirty --allow-staged --broken-code > out/fixtests.txt 2>&1
cargo fmt
git diff -- crates > out/fix.patch
cargo clippy -p flottille-window --all-targets --message-format short -- -D warnings 2>&1 | grep -E "^crates.*(error|warning)|^error|Finished" | sort -u
cargo test -p flottille-window --no-fail-fast 2>&1 | grep -vE "^test .* ok$" > out/wintests.txt
grep -E "FAILED|panicked|^test result|^error" out/wintests.txt
cargo clippy -p flottille --tests > out/daemontests.txt 2>&1
grep -E "^(error|warning)" -A1 out/daemontests.txt | grep -v "^--" | paste - - | sort -u | head -80
G="--test group_window_session --test group_window_shell --test group_window_work"
cargo test --no-run -p flottille $G >/dev/null 2>&1 || { cargo test --no-run --no-fail-fast -p flottille $G 2>&1 | grep -E "^error" -A1 | head -60; exit 1; }
curl -LsSf https://get.nexte.st/0.9.114/linux | tar zxf - -C ~/.cargo/bin
cargo nextest run -p flottille $G --no-fail-fast --retries 1 --color never > out/nextest.txt 2>&1
grep -E "^ +(TRY 2 FAIL|TIMEOUT|TRY 2 TMT)|Summary" out/nextest.txt | sort -u
bash out/deadpub.sh
true
