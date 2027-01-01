#!/bin/bash
# what nothing of the crate calls any more, a `pub` item counted as any other: now, and before
mkdir -p out
say() { # <folder> <out>
  (cd "$1"; find crates/flottille-window/src -name '*.rs' | xargs sed -i -E 's/^( *)pub (fn|const|static|struct|enum) /\1pub(crate) \2 /'
   sed -i -E 's/^pub mod /mod /' crates/flottille-window/src/lib.rs
   CARGO_TARGET_DIR=$OLDPWD/target RUSTFLAGS="--cap-lints warn" cargo check -p flottille-window --lib --message-format short 2>&1 | grep -E "never (used|read|constructed)" | sed -E 's/:[0-9]+:[0-9]+:/:/' | sort -u) > "$2"
}
rm -rf /tmp/now /tmp/base; cp -r . /tmp/now 2>/dev/null; rm -rf /tmp/now/target
git fetch -q --depth 1 origin feat/2709-settings-of-a-project && git worktree add -q --detach /tmp/base FETCH_HEAD
say /tmp/now $PWD/out/deadpub-now.txt; say /tmp/base $PWD/out/deadpub-base.txt
wc -l out/deadpub-*.txt; diff out/deadpub-base.txt out/deadpub-now.txt | grep "^>"
