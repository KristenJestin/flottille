#!/bin/bash
set -uo pipefail
echo "=== window_bot_tasks"; cargo test -q -p flottille --test group_window_session window_bot_tasks:: 2>&1 | grep -E "^test |test result|panicked|assert|left|right|outside" | head -60
echo "=== words"; cargo test -q -p flottille-protocol task_words 2>&1 | grep -E "test result|panicked" | head
echo "=== capture"; bash .capture-2044/capture.sh
