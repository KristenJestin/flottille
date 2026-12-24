#!/bin/bash
# The Android job of CI (`docs/remote.md`, "The Android app"), from the repository's root on a
# GitHub runner (ubuntu, the Android SDK and NDK, KVM): the core built with cargo ndk, the Gradle
# unit tests (the bindings on the JVM, the libraries' 16 KB alignment, the app's screens played by
# Robolectric against a fake core, offline), then the instrumentation tests of both modules on an emulator.
# The APK is `apk.sh`'s, the next step of the job.
#   apps/android/ci.sh
set -euo pipefail
started=$SECONDS
root=$(pwd)
android=$root/apps/android
out=${ANDROID_OUT:-$(mktemp -d)}
export ANDROID_SDK_ROOT=$ANDROID_HOME
export ANDROID_NDK_HOME=${ANDROID_NDK_HOME:-$ANDROID_NDK_LATEST_HOME}
export ANDROID_USER_HOME=$out/android-user
export ANDROID_AVD_HOME=$ANDROID_USER_HOME/avd
mkdir -p "$ANDROID_AVD_HOME"
sdk=$ANDROID_HOME/cmdline-tools/latest/bin
image="system-images;android-34;default;x86_64"
step() { echo "== $(( SECONDS - started )) s: $*"; }

step "KVM for the runner's user"
echo 'KERNEL=="kvm", GROUP="kvm", MODE="0666", OPTIONS+="static_node=kvm"' |
  sudo tee /etc/udev/rules.d/99-kvm4all.rules >/dev/null
sudo udevadm control --reload-rules
sudo udevadm trigger --name-match=kvm

step "the emulator and its image"
yes | "$sdk/sdkmanager" --licenses >/dev/null 2>&1 || true
"$sdk/sdkmanager" --install emulator platform-tools "$image" >"$out/sdkmanager.log" 2>&1
echo no | "$sdk/avdmanager" create avd --force -n core -k "$image" -d pixel_6 >"$out/avd.log" 2>&1 ||
  { tail -20 "$out/avd.log"; exit 1; }
emulator=$ANDROID_HOME/emulator/emulator
adb=$ANDROID_HOME/platform-tools/adb
"$emulator" -avd core -no-window -no-audio -no-boot-anim -no-snapshot -gpu swiftshader_indirect \
  -camera-back none -camera-front none >"$out/emulator.log" 2>&1 &

# Robolectric loads an `android-all` jar per SDK its tests run on; resolved here, as the Gradle
# dependency it is, the tests fetch nothing (`app/build.gradle.kts`: `robolectric.offline`). The one
# step that needs Maven's network is this one, so a hiccup of it is retried.
step "the Robolectric jars, fetched before any test"
for attempt in 1 2 3; do
  "$android/gradle.sh" :app:fetchRobolectricJars >"$out/robolectric-jars.log" 2>&1 && break
  [ "$attempt" -lt 3 ] || { tail -40 "$out/robolectric-jars.log"; exit 1; }
  echo "attempt $attempt failed, again in 20 s"
  sleep 20
done

step "the core and the app, the unit tests and the test APKs, while it boots"
"$android/gradle.sh" :core:testDebugUnitTest :app:testDebugUnitTest :core:assembleDebugAndroidTest \
  :app:assembleDebug :app:assembleDebugAndroidTest >"$out/gradle.log" 2>&1 || {
  grep -E '^e: |error|FAILED|FAILURE|What went wrong|Exception' -A4 "$out/gradle.log" | head -80; exit 1; }
grep -E 'Test.*(PASSED|FAILED)|tests completed' "$out/gradle.log" || true
for result in "$android"/core/build/test-results/testDebugUnitTest/*.xml "$android"/app/build/test-results/testDebugUnitTest/*.xml; do
  grep -o 'testcase name="[^"]*"' "$result" || true
done

step "waiting for the emulator to boot"
timeout 300 "$adb" wait-for-device || { echo "no emulator in 5 minutes"; tail -40 "$out/emulator.log"; exit 1; }
for _ in $(seq 1 180); do
  [ "$("$adb" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ] && break
  sleep 2
done
[ "$("$adb" shell getprop sys.boot_completed | tr -d '\r')" = 1 ] || { tail -30 "$out/emulator.log"; exit 1; }

step "the instrumentation tests"
"$adb" install -r "$android/core/build/outputs/apk/androidTest/debug/core-debug-androidTest.apk" >/dev/null
"$adb" install -r "$android/app/build/outputs/apk/debug/app-debug.apk" >/dev/null
"$adb" install -r "$android/app/build/outputs/apk/androidTest/debug/app-debug-androidTest.apk" >/dev/null
# Two more APKs of the app, for the update's checks: one of another key, one of a key the app's own
# (the debug one) handed over to. In the shell's folder, which an app reads.
apksigner=$(ls "$ANDROID_HOME"/build-tools/*/apksigner | sort -V | tail -n 1)
debug=(--ks "$ANDROID_USER_HOME/debug.keystore" --ks-pass pass:android)
other=(--ks "$out/other.jks" --ks-pass pass:other-key)
keytool -genkeypair -keystore "$out/other.jks" -storepass other-key -alias other -keyalg RSA -keysize 2048 \
  -validity 10000 -dname "CN=Another key" 2>/dev/null
app=$android/app/build/outputs/apk/debug/app-debug.apk
"$apksigner" sign --v4-signing-enabled false "${other[@]}" --out "$out/foreign.apk" "$app"
"$apksigner" rotate --out "$out/lineage" --old-signer "${debug[@]}" --new-signer "${other[@]}"
"$apksigner" sign --v4-signing-enabled false --lineage "$out/lineage" --rotation-min-sdk-version 31 \
  "${debug[@]}" --next-signer "${other[@]}" --out "$out/rotated.apk" "$app"
# What a release of a new key is to be checked with (docs/releases.md, "The version"): its history.
[ "$("$apksigner" lineage --in "$out/rotated.apk" --print-certs | grep -c "certificate SHA-256 digest")" = 2 ] ||
  { echo "the APK of a key handed over to does not say its history"; exit 1; }
for signed in foreign rotated; do
  "$adb" push "$out/$signed.apk" "/data/local/tmp/$signed.apk" >/dev/null
  "$adb" shell chmod 644 "/data/local/tmp/$signed.apk"
done
failed=false
for runner in org.flottille.core.test org.flottille.app.test; do
  set +e
  timeout 600 "$adb" shell am instrument -w -r -e ci true \
    -e foreign /data/local/tmp/foreign.apk -e rotated /data/local/tmp/rotated.apk "$runner/androidx.test.runner.AndroidJUnitRunner" \
    >"$out/instrument-$runner.txt" 2>&1
  set -e
  echo "== $runner"
  grep -E 'INSTRUMENTATION_STATUS: (test|stack)=|OK \(|FAILURES|Tests run|INSTRUMENTATION_CODE|Error|Exception' \
    "$out/instrument-$runner.txt" | head -60
  grep -q '^OK (' "$out/instrument-$runner.txt" || failed=true
done

# What an update keeps, on a real one: the app of version code 1, paired with a hub that runs here,
# replaces itself by the same app of version code 2 with nobody to answer a page of Android's, says so,
# keeps its connection again, and must be the same phone to the hub.
step "an update from within keeps the pairing and what waits"
cargo build --locked -p flottille-hub
hub=(target/debug/flottille-hub --state "$out/hub" --public-url http://127.0.0.1:7448)
"${hub[@]}" --listen 127.0.0.1:7448 >"$out/hub.log" 2>&1 &
hub_pid=$!
trap 'kill "$hub_pid" 2>/dev/null || true' EXIT
"$adb" reverse tcp:7448 tcp:7448 >/dev/null
# Fails the job, and says what Android shows, unless <a command's output> holds <words> within a minute.
shows() { # <what> <words> <command…>
  local what=$1 words=$2
  shift 2
  for _ in $(seq 1 30); do
    if "$@" 2>/dev/null | grep -F -- "$words" >/dev/null; then echo "$what: yes"; return; fi
    sleep 2
  done
  echo "$what: no"
  "$@" | tail -40
  failed=true
}
survives() { # <before | after> [<argument> <value>]
  local log=$out/instrument-update-$1.txt
  timeout 300 "$adb" shell am instrument -w -r -e update "$@" \
    -e class org.flottille.app.UpdateOnThePhoneTest#the_pairing_and_what_waits_survive_an_update \
    org.flottille.app.test/androidx.test.runner.AndroidJUnitRunner >"$log" 2>&1 || true
  grep -E 'INSTRUMENTATION_STATUS: (test|stack)=|OK \(|FAILURES|Exception|Error' "$log" | head -30
  grep -q '^OK (' "$log" || { tail -20 "$out/hub.log"; failed=true; }
}
for _ in $(seq 1 50); do [ -S "$out/hub/hub.sock" ] && break; sleep 0.2; done
"${hub[@]}" pair >"$out/pair.txt" 2>&1 &
for _ in $(seq 1 50); do [ "$(wc -l <"$out/pair.txt")" -ge 3 ] && break; sleep 0.2; done
"$adb" shell pm clear org.flottille.app >/dev/null
# What the user allowed once: to notify, and to install apps.
"$adb" shell pm grant org.flottille.app android.permission.POST_NOTIFICATIONS
"$adb" shell appops set org.flottille.app REQUEST_INSTALL_PACKAGES allow
survives before -e code "$(sed -n 3p "$out/pair.txt")"
"$android/gradle.sh" :app:assembleDebug -Pflottille.versionCode=2 -Pflottille.version=0.7.5 >"$out/gradle-update.log" 2>&1 ||
  { tail -40 "$out/gradle-update.log"; exit 1; }
"$adb" push "$android/app/build/outputs/apk/debug/app-debug.apk" /data/local/tmp/next.apk >/dev/null
"$adb" shell chmod 644 /data/local/tmp/next.apk
"$adb" logcat -c
# The app ends as it is replaced, and the test with it: what follows says whether it was.
timeout 120 "$adb" shell am instrument -w -r -e update itself -e next /data/local/tmp/next.apk \
  -e class org.flottille.app.UpdateOnThePhoneTest#the_pairing_and_what_waits_survive_an_update \
  org.flottille.app.test/androidx.test.runner.AndroidJUnitRunner >"$out/instrument-update-itself.txt" 2>&1 || true
grep -E 'INSTRUMENTATION_STATUS: stack=|INSTRUMENTATION_RESULT' "$out/instrument-update-itself.txt" | head -20
shows "the app replaced itself" "versionCode=2 " "$adb" shell dumpsys package org.flottille.app
if "$adb" logcat -d | grep -E 'START u0 .*(CONFIRM_INSTALL|packageinstaller)'; then echo "Android opened a page"; failed=true; fi
shows "it says that it is up to date" "Flottille is up to date" "$adb" shell dumpsys notification --noredact
shows "its connection is kept again" "isForeground=true" "$adb" shell dumpsys activity services org.flottille.app/.HubService
# It did not open by itself.
if "$adb" shell dumpsys activity activities | grep -E 'ResumedActivity.*org.flottille.app/'; then echo "the app opened by itself"; failed=true; fi
"${hub[@]}" role pixel viewer
survives after
step "done"
[ "$failed" = false ]
