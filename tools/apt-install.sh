#!/usr/bin/env bash
# Install system packages on a CI runner, the update and the install as one pair retried when
# the package index came back incomplete (a mirror out of sync, a fetch the update did not
# report): `E: Unable to locate package`, `has no installation candidate`. A new update each try,
# never the same install again. An update whose only errors are a third-party source's (the
# image's packages.microsoft.com refusing, 403 or no longer signed) goes on: every package comes
# from the Ubuntu archive, whose indexes that update fetched. Fails with apt's own output when the
# last try fails.
#   tools/apt-install.sh <package>...
set -euo pipefail

[ "$#" -gt 0 ] || { echo "apt-install.sh: the packages to install" >&2; exit 2; }

tries=3
wait=${APT_INSTALL_WAIT:-10}

apt() {
  if [ "$(id -u)" -eq 0 ]; then
    apt-get -o Acquire::Retries=3 "$@"
  else
    sudo apt-get -o Acquire::Retries=3 "$@"
  fi
}

# Whether the errors of a failed update (its stderr, in $1) all name a source that is not an
# Ubuntu archive: at least one error, each with an address, none of the Ubuntu archive, apt's
# summary line aside.
third_party_only() {
  local errors
  errors=$(grep '^E: ' "$1" | grep -v '^E: Some index files failed to download' || true)
  [ -n "$errors" ] || return 1
  if printf '%s\n' "$errors" | grep -Evq 'https?://'; then return 1; fi
  if printf '%s\n' "$errors" | grep -Eq 'ubuntu\.com|mirror'; then return 1; fi
}

log=$(mktemp)
trap 'rm -f "$log"' EXIT

update() {
  # apt's stderr is still shown, and kept to read which source failed.
  if { apt update 2>&1 >&3 | tee "$log" >&2; } 3>&1; then
    return 0
  fi
  if third_party_only "$log"; then
    echo "apt-install.sh: the update failed on a source that is not an Ubuntu archive (above), which no package comes from: going on" >&2
    return 0
  fi
  return 1
}

for try in $(seq "$tries"); do
  if update; then
    # An image whose sources hold no Ubuntu archive (a runner image newer than the workflows
    # know) updates fine and then cannot locate a package: another try would say the same.
    if ! apt-cache policy | grep -Eq 'ubuntu\.com|mirror'; then
      echo "apt-install.sh: this runner's apt sources hold no Ubuntu archive (no archive.ubuntu.com, security.ubuntu.com or mirror line): the job runs on an image it was not written for, pin \`runs-on\` to one" >&2
      exit 1
    fi
    if apt install -y "$@"; then
      exit 0
    fi
  fi
  if [ "$try" -lt "$tries" ]; then
    echo "apt-install.sh: try $try of $tries failed, trying again in ${wait}s" >&2
    sleep "$wait"
  fi
done
echo "apt-install.sh: $tries tries failed, apt's output is above" >&2
exit 1
