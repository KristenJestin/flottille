#!/usr/bin/env bash
# The issues a command's place in the window waits for (`Coming(<n>)` in window_parity.rs) that are
# closed, for the test that refuses such a place once its issue is: their numbers, on one line.
# An issue the API does not say is left out: a network that fails is no reason to fail.
set -euo pipefail
cd "$(dirname "$0")/.."
closed=()
for number in $(grep -oE 'Coming\([0-9]+\)' crates/flottille/tests/window_parity.rs | grep -oE '[0-9]+' | sort -u); do
  state=$(gh api "repos/$GITHUB_REPOSITORY/issues/$number" --jq .state) || { echo "::warning::issue $number could not be read" >&2; continue; }
  if [ "$state" = closed ]; then closed+=("$number"); fi
done
echo "${closed[*]:-}"
