#!/bin/sh
# Points git at the versioned hooks (.githooks/): `bun run hooks:install`, run
# by hand, once. Not a postinstall: it writes core.hooksPath into the
# repository's git config, which every worktree of it shares. Nothing to do
# outside a git checkout, such as the Cloudflare build.
set -eu
git rev-parse --git-dir >/dev/null 2>&1 || exit 0
cd "$(git rev-parse --show-toplevel)"
[ -d .githooks ] || exit 0
git config core.hooksPath .githooks
echo "git now runs the hooks of .githooks/ (pre-push: bun run test:fast)."
