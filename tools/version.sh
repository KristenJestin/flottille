#!/usr/bin/env bash
# The version a build gets, computed from the Angular commits since the last release, never
# typed (docs/releases.md):
#   tools/version.sh stable [--branch <name>] [--at <rev>] X.Y.Z; exits 3, printing nothing,
#                                                         when nothing was committed since the
#                                                         release
#   tools/version.sh beta [--branch <name>] [--at <rev>]   X.Y.Z-beta.N, the branch's pre-release:
#                                                         X.Y.Z-rc.N on stable/X.Y, X.Y.0-next.N
#                                                         on next/X.Y
#   tools/version.sh alpha [--branch <name>] [--at <rev>]  X.Y.Z-alpha.<branch>.N
#   tools/version.sh base [--branch <name>] [--at <rev>]   <tag> <commit> the versions count from
# `--at` is the commit to compute for, HEAD by default, and `--branch` the branch it is built
# on, HEAD's by default. The last release is the highest stable tag `vX.Y.Z` that a stable line
# did not make, wherever it is, and the versions count from its own commit, the commit of
# dev it released; the two releases made by squash (0.1.0, 0.1.1) count from their mark
# `released/vX.Y.Z`, the head of dev they squashed. `feat` bumps the minor from 1.0
# on and the patch before it, `fix` and `perf` the patch, `!` or a `BREAKING CHANGE:` footer the
# major (the minor before 1.0), and nothing that bumps is the next patch. The newest
# `Release-As: X.Y.Z` footer of the line's commits sets the next version when it is above the
# computed one, and is refused (exit 1, naming the commit) when it is below or not X.Y.Z. An older
# footer, which the newest corrects, is ignored, with a warning when it is below or not X.Y.Z.
# The version is always above every release of a stable line: the next minor above the highest
# one, when it would not be.
# The stable version is the beta's without its pre-release. N counts the commits since the mark;
# on dev's beta, after the highest `vX.Y.Z-beta.M` tag of a commit the history does not hold: a
# dev whose history was rewritten numbers its betas above the ones it replaced, whose tags stay.
# On a stable line `stable/X.Y`, the last release is the highest `vX.Y.*` tag of its own history,
# only the patch moves, above every `vX.Y.*` tag wherever it is, and `Release-As` is refused; a
# line's release is the annotated tag the `Release` workflow makes, its message naming the line.
# A line with no commit since its tag exits 3 on every channel: nothing to publish. On `next/X.Y`, the version after dev's,
# the version is X.Y.0, refused (exit 1) unless it is above the one computed as for dev.
set -euo pipefail

channel=${1:-}
case "$channel" in stable | beta | alpha | base) ;; *)
  echo "version.sh: the channel is stable, beta or alpha" >&2
  exit 2
  ;;
esac
shift
branch= at=HEAD
while [ $# -gt 0 ]; do
  case "$1" in
    --branch) branch=${2:?version.sh: --branch needs a name} ;;
    --at) at=${2:?version.sh: --at needs a commit} ;;
    *)
      echo "version.sh: unknown argument $1" >&2
      exit 2
      ;;
  esac
  shift 2
done
at=$(git rev-parse --verify "$at^{commit}")
if [ -z "$branch" ]; then branch=$(git rev-parse --abbrev-ref HEAD); fi

# The stable tags, those the lines made apart: an annotated tag whose message names the line of
# its version.
stable=() lines=()
while read -r tag type subject; do
  [[ $tag =~ ^v([0-9]+)\.([0-9]+)\.[0-9]+$ ]] || continue
  if [ "$type" = tag ] && [ "$subject" = "stable/${BASH_REMATCH[1]}.${BASH_REMATCH[2]}" ]; then
    lines+=("$tag")
  else
    stable+=("$tag")
  fi
done < <(git for-each-ref --format='%(refname:short) %(objecttype) %(contents:subject)' 'refs/tags/v*')

maintenance= upcoming=
if [[ $branch =~ ^next/(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
  upcoming=${BASH_REMATCH[1]}.${BASH_REMATCH[2]}.0
fi
if [[ $branch =~ ^stable/(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
  maintenance=${BASH_REMATCH[1]}.${BASH_REMATCH[2]}
  # The highest of the line's own history: it started from one of dev's releases of X.Y.
  base=$(git tag --merged "$at" --list "v$maintenance.*" | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | sort -V | tail -n 1 || true)
  if [ -z "$base" ]; then
    echo "version.sh: $branch holds no v$maintenance.* tag to start from" >&2
    exit 1
  fi
else
  # The highest stable tag but the lines', compared as versions.
  base=$(printf '%s\n' "${stable[@]}" | grep . | sort -V | tail -n 1 || true)
fi
# Its mark, or its own commit.
since=
if [ -n "$base" ]; then
  since=$(git rev-parse -q --verify "refs/tags/released/$base^{commit}" ||
    git rev-parse --verify "$base^{commit}")
fi

if [ "$channel" = base ]; then
  if [ -n "$base" ]; then echo "$base $since"; fi
  exit 0
fi
# What the mark released is not counted again, even on a branch that does not hold it.
range=$at
if [ -n "$since" ]; then range="$since..$at"; fi
count=$(git rev-list --count --first-parent "$range")
if { [ "$channel" = stable ] || [ -n "$maintenance" ]; } && [ "$count" -eq 0 ]; then
  echo "version.sh: nothing to release since ${base:-the first commit}" >&2
  exit 3
fi
IFS=. read -r major minor patch <<<"${base#v}"
major=${major:-0} minor=${minor:-0} patch=${patch:-0}

BREAKING='^[a-z]+(\([a-z0-9-]+\))?!: '
RELEASE_AS='^Release-As:[[:space:]]*(.*[^[:space:]])?[[:space:]]*$'
SEMVER='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$'
FOOTER=$'(^|\n)BREAKING[ -]CHANGE: '
FEATURE='^feat(\([a-z0-9-]+\))?: '
FIX='^(fix|perf)(\([a-z0-9-]+\))?: '
# First parents only: a release squash that a record of the releases made by squash reaches
# through its second parent is main's, not dev's (docs/releases.md).
# 3 a breaking change, 2 a feature, 1 a fix, 0 nothing that bumps.
bump=0
# What each `Release-As` asks and its commit, the newest first.
declare -a requested=() requested_by=()
while IFS= read -r -d '' record; do
  commit=${record%%$'\n'*}
  message=${record#*$'\n'}
  subject=${message%%$'\n'*}
  level=0
  if [[ $subject =~ $BREAKING ]] || [[ $message =~ $FOOTER ]]; then
    level=3
  elif [[ $subject =~ $FEATURE ]]; then
    level=2
  elif [[ $subject =~ $FIX ]]; then
    level=1
  fi
  if [ "$level" -gt "$bump" ]; then bump=$level; fi
  # In one message the last is the newest: a squash's body lists its commits, the oldest first.
  own=()
  while IFS= read -r line; do
    if [[ $line =~ $RELEASE_AS ]]; then
      own=("${BASH_REMATCH[1]}" "${own[@]}")
      requested_by+=("$commit")
    fi
  done <<<"$message"
  requested+=("${own[@]}")
done < <(git log -z --first-parent --no-merges --format=%H%n%B "$range")

# Before 1.0, everything bumps one level less: a breaking change the minor, a feature the patch.
if [ "$major" -eq 0 ] && [ "$bump" -gt 0 ]; then bump=$((bump - 1)); fi
# A line takes fixes only: whatever they say, the next patch, above a release of X.Y made out of
# its history (dev's), so that the two never share a version.
if [ -n "$maintenance" ]; then
  bump=0
  highest=$(git tag --list "v$maintenance.*" | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | sort -V | tail -n 1)
  highest=${highest##*.}
  if [ "$highest" -gt "$patch" ]; then patch=$highest; fi
fi
case "$bump" in
  3) major=$((major + 1)) minor=0 patch=0 ;;
  2) minor=$((minor + 1)) patch=0 ;;
  *) patch=$((patch + 1)) ;;
esac
next="$major.$minor.$patch"

if [ -n "$maintenance" ] && [ "${#requested[@]}" -gt 0 ]; then
  echo "version.sh: commit ${requested_by[0]} says Release-As on $branch, where only the patch moves" >&2
  exit 1
fi
# Above every release of a line, made beside dev's: the next minor above the highest of them.
if [ -z "$maintenance" ] && [ "${#lines[@]}" -gt 0 ]; then
  highest=$(printf '%s\n' "${lines[@]}" | sort -V | tail -n 1)
  highest=${highest#v}
  if [ "$(printf '%s\n%s\n' "$next" "$highest" | sort -V | tail -n 1)" = "$highest" ]; then
    IFS=. read -r major minor _ <<<"$highest"
    next="$major.$((minor + 1)).0"
  fi
fi

# The newest of the requested versions applies, above (or as high as) the computed one. A wrong one
# fails the build so that it is seen, until a later commit corrects it: a pushed commit never
# changes, so an older one is only warned about.
for i in "${!requested[@]}"; do
  wanted=${requested[$i]}
  if ! [[ $wanted =~ $SEMVER ]]; then
    wrong="Release-As: '$wanted', which is not X.Y.Z"
  elif [ "$(printf '%s\n%s\n' "$wanted" "$next" | sort -V | head -n 1)" != "$next" ]; then
    wrong="Release-As: $wanted, below the computed $next"
  else
    continue
  fi
  if [ "$i" -eq 0 ]; then
    echo "version.sh: commit ${requested_by[$i]} says $wrong" >&2
    exit 1
  fi
  echo "version.sh: warning: commit ${requested_by[$i]} says $wrong: ignored, a later one applies" >&2
done
if [ "${#requested[@]}" -gt 0 ]; then next=${requested[0]}; fi

# The version after dev's: always above it.
if [ -n "$upcoming" ]; then
  if [ "$(printf '%s\n%s\n' "$next" "$upcoming" | sort -V | tail -n 1)" = "$next" ]; then
    echo "version.sh: $branch is not above dev's $next: it is merged into dev once dev's version is released (docs/releases.md)" >&2
    exit 1
  fi
  next=$upcoming
fi

case "$channel" in
  stable) echo "$next" ;;
  # A pre-release name per line, so that a channel reading one takes no other's: the beta
  # channel reads `-beta.` (install.sh, `flottille update`).
  beta)
    if [ -n "$maintenance" ]; then
      echo "$next-rc.$count"
    elif [ -n "$upcoming" ]; then
      echo "$next-next.$count"
    else
      # Above the betas of this version a rewritten history published: their names are taken
      # for good, and the beta channel would never take a lower one.
      after=0 pattern="^v${next//./\\.}-beta\\.(0|[1-9][0-9]*)$"
      while IFS= read -r tag; do
        [[ $tag =~ $pattern ]] || continue
        built=${BASH_REMATCH[1]}
        [ "$built" -gt "$after" ] || continue
        git merge-base --is-ancestor "$tag^{commit}" "$at" 2>/dev/null || after=$built
      done < <(git tag --list "v$next-beta.*")
      echo "$next-beta.$((count + after))"
    fi
    ;;
  alpha)
    # Each byte but ASCII letters, digits and dashes is a dash, the rule of every other place
    # that names an alpha (docs/releases.md).
    name=$(printf '%s' "$branch" | LC_ALL=C tr -c 'A-Za-z0-9-' '-')
    echo "$next-alpha.$name.$count"
    ;;
esac
