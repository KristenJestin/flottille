#!/bin/bash
# Throwaway (#2101), never committed: the phone's Bots section and a bot's page, by Robolectric.
set -uo pipefail
rustup target add aarch64-linux-android x86_64-linux-android >/dev/null 2>&1
cargo install -q cargo-ndk@4.1.2 2>&1 | tail -3
export ANDROID_SDK_ROOT=$ANDROID_HOME
export ANDROID_NDK_HOME=${ANDROID_NDK_HOME:-$ANDROID_NDK_LATEST_HOME}
export PHONE_OUT=$(mktemp -d)
apps/android/gradle.sh :app:fetchRobolectricJars >/tmp/jars.log 2>&1 || tail -20 /tmp/jars.log
apps/android/gradle.sh :app:testDebugUnitTest --tests org.flottille.app.PhoneCapture2101 --tests org.flottille.app.BotsTest >/tmp/gradle.log 2>&1 || grep -E '^e: |FAILED|What went wrong|Exception' -A6 /tmp/gradle.log | head -60
grep -o 'testcase name="[^"]*"' apps/android/app/build/test-results/testDebugUnitTest/*.xml
grep -c '<failure' apps/android/app/build/test-results/testDebugUnitTest/*.xml
cd "$PHONE_OUT"
for p in *.png; do echo "=====BEGIN $p"; base64 -w0 "$p"; echo; echo "=====END $p"; done
