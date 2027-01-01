#!/usr/bin/env bash
# The tests a pull request runs (docs/releases.md, "What CI checks"), as the arguments of
# `cargo nextest run`, on one line; nothing when there is none.
#
# - the test binaries whose files the pull request adds or changes: `crates/<crate>/tests/<name>.rs`
#   is the binary `<name>`, and any file of `crates/<crate>/tests/<name>/` is the binary `<name>`
#   when that folder has a `main.rs` (a folder without one holds helpers, not a binary). A file a
#   grouped binary declares (`crates/<crate>/tests/group/<main>.rs`, whose `mod` lines name the
#   files, and `[[test]]` in the crate's Cargo.toml its binary's name) runs that file's tests only:
#   the binary, filtered to `<file>::`. A `mod` line a pull request adds to a group's main adds the
#   file it names; the other lines of a main select nothing;
# - for a changed file of `.github/` or `tools/`, the binaries whose files name its path (the tests
#   that read `ci.yml`, run `package.sh`…);
# - the binaries on a line `Tests: <name> <name>…` of the pull request's description (a name that
#   is a grouped file's, `window_conversation`, runs that file as above). A whole group is run too,
#   with a warning in the run's summary: it is 1,000 to 3,000 tests on one runner, where the files
#   that matter take minutes;
# - for a changed file of the run sandbox (`confine.rs`, `confine/linux.rs`, `mounts.rs`,
#   `landlock.rs`, `ssh_owned.rs` and the run tool `runs.rs` of `crates/flottille/src/`), the file
#   `real_programs` of the tests, which runs real programs through it (the fakes of the other tests read nothing as a real program does);
# - the unit tests (`--lib`) of the crates whose `src/` or `locales/` the pull request changes, when the crate
#   has a library and is not `flottille`, a binary whose unit tests the job `guards` runs on every
#   pull request (#1680: a change of the window's source broke one of its unit tests unseen).
# - for a changed file of a fake program's `src/` (`crates/flottille-fake-<name>/`), that crate's own
#   tests, which say what the fake answers (#2303: the fake `bkt` changed and they did not run).
# - the test files that name what the change touches (#2849), beside all of those: `add_named`, below.
#
# The output is the arguments of `cargo nextest run` on one line: `-p <crate>` for each crate whose
# unit tests run and, beside them, each crate of a binary (so that `--lib` builds those crates'
# libraries only), `--lib`, `--test <binary>` for each binary built, and, when a grouped file is
# selected, `-E <filterset>` with no space in it (the line is split on spaces by the workflow).
#
# With the argument `guards`, it prints instead what the job `guards` runs, the tests that hold a rule
# over the whole repository, whatever `Tests:` says: the unit tests of the binary `flottille`,
# `window_rules` and `window_parity`, and, when a `.rs` file or a file of a crate's `locales/` changes (added, edited or deleted), the
# other tests that read the sources (#2205): every binary of `crates/flottille-window/tests/` and
# the `source_rules` below, of `group_daemon`, a binary the job builds anyway.
#
# Run in a checkout of the pull request. Reads BASE and HEAD (commits) and BODY (the description).
# A name reaches a command line: only letters, digits, dashes and underscores are kept, and it
# does not start with a dash (that would be an option).
set -euo pipefail

: "${BASE:?the commit the pull request starts from}" "${HEAD:?the last commit of the pull request}"
body=${BODY:-}
# Its unit tests are the binary's, which the job `guards` runs.
big=" flottille "
valid='^[A-Za-z0-9_][A-Za-z0-9_-]*$'

# The tests of `group_daemon` that read the sources and start nothing.
source_rules=(
  protocol::every_method_the_sources_name_is_catalogued
  protocol::no_source_prunes_the_worktrees
  protocol::every_method_has_a_class
  release::every_test_file_is_declared_by_exactly_one_group
  release::every_path_a_group_declares_is_a_file_that_exists
)
if [ "${1:-}" = guards ]; then
  rules=(window_rules)
  daemon="test(/^window_parity::/)"
  changed=$(git diff --name-only --no-renames "$BASE...$HEAD")
  if grep -qE '\.rs$|^crates/[^/]*/locales/' <<< "$changed"; then
    for file in crates/flottille-window/tests/*.rs; do
      name=$(basename "$file" .rs)
      if [ -f "$file" ] && [ "$name" != window_rules ] && [[ $name =~ $valid ]]; then rules+=("$name"); fi
    done
    for name in "${source_rules[@]}"; do daemon+="|test(=$name)"; done
  fi
  args=(--bin flottille --test group_daemon)
  for name in "${rules[@]}"; do args+=(--test "$name"); done
  echo "${args[*]} -E !binary(=group_daemon)|$daemon"
  exit 0
fi

binaries=()
# `binary:file` of each grouped file selected, and the binaries run whole.
filtered=()
crates=()
has() { local item=$1 x; shift; for x in "$@"; do [ "$x" = "$item" ] && return 0; done; return 1; }

# The name of the `[[test]]` of `crates/<crate>/tests/group/<main>.rs`, on stdout.
group_binary() {
  local crate=$1 main=$2
  awk -v want="tests/group/$main.rs" '
    /^\[\[test\]\]/ { name = ""; next }
    /^name[ \t]*=/ { split($0, a, "\""); name = a[2] }
    /^path[ \t]*=/ { split($0, a, "\""); if (a[2] == want) { print name; exit } }
  ' "crates/$crate/Cargo.toml"
}

# The group main of crate $1 that declares the test file $2 (a name without `.rs`), on stdout.
group_of() {
  local crate=$1 file=$2 main
  for main in "crates/$crate/tests/group/"*.rs; do
    [ -f "$main" ] || continue
    if grep -qE "^#\[path = \"\.\./$file\.rs\"\]" "$main"; then
      basename "$main" .rs
      return 0
    fi
  done
}

# Selects the file $2 (a name without `.rs`) of crate $1's tests: its group filtered to it, when a
# group declares it, else the binary of its own name.
add_file() {
  local crate=$1 file=$2 main binary
  main=$(group_of "$crate" "$file")
  if [ -n "$main" ]; then
    binary=$(group_binary "$crate" "$main")
    if [[ $binary =~ $valid ]]; then
      if ! has "$binary:$file" ${filtered[@]+"${filtered[@]}"}; then filtered+=("$binary:$file"); fi
    else
      echo "::warning::crates/$crate/tests/group/$main.rs has no [[test]] with a name this check passes on." >&2
    fi
  elif [[ $file =~ $valid ]]; then
    add_binary "$file"
  else
    echo "::warning::crates/$crate/tests/$file.rs: \`$file\` is not a name this check passes on." >&2
  fi
}

# What a changed file of a crate's tests/ selects.
select_test_file() {
  local path=$1 crate rest name main
  crate=${path#crates/}
  crate=${crate%%/*}
  rest=${path#crates/"$crate"/tests/}
  if [[ $rest == group/*.rs ]] && [[ $rest != group/*/* ]]; then
    # A group's main: only the files it gained are selected (those it kept are not changed).
    main=${rest#group/}
    main=${main%.rs}
    while IFS= read -r name; do
      if [ -n "$name" ] && [ -f "crates/$crate/tests/$name.rs" ]; then add_file "$crate" "$name"; fi
    done < <(git diff -U0 --no-renames "$BASE...$HEAD" -- "$path" | sed -n -E 's/^\+mod ([A-Za-z0-9_]+);.*/\1/p')
  elif [[ $rest == */* ]]; then
    name=${rest%%/*}
    if [ ! -f "crates/$crate/tests/$name/main.rs" ]; then
      echo "::notice::$path is not in a test binary: no test is selected for it." >&2
      return 0
    fi
    if [[ $name =~ $valid ]]; then add_binary "$name"; else echo "::warning::$path: \`$name\` is not a name this check passes on." >&2; fi
  elif [[ $rest == *.rs ]]; then
    name=${rest%.rs}
    # In a crate with groups, a file no group declares is no test binary.
    if [ -d "crates/$crate/tests/group" ] && [ -z "$(group_of "$crate" "$name")" ]; then
      echo "::warning::$path is declared by no group, so it is never built nor run: add \`#[path = \"../$name.rs\"]\` and \`mod $name;\` to a group in crates/$crate/tests/group/." >&2
      return 0
    fi
    add_file "$crate" "$name"
  fi
}
add_binary() { if [ -n "$1" ] && ! has "$1" ${binaries[@]+"${binaries[@]}"}; then binaries+=("$1"); fi; }

# The crate whose test binary is $1, on stdout: a file or folder of its tests/, or a `[[test]]` of
# its Cargo.toml. Nothing when none is (cargo then says the name is no test binary).
crate_of_binary() {
  local name=$1 dir
  for dir in crates/*/; do
    if [ -f "${dir}tests/$name.rs" ] || [ -f "${dir}tests/$name/main.rs" ] ||
      { [ -f "${dir}Cargo.toml" ] && awk -v want="$name" '
          /^\[\[test\]\]/ { t = 1; next }
          /^\[/ { t = 0 }
          t && /^name[ \t]*=/ { split($0, a, "\""); if (a[2] == want) { found = 1; exit } }
          END { exit !found }
        ' "${dir}Cargo.toml"; }; then
      dir=${dir#crates/}
      echo "${dir%/}"
      return 0
    fi
  done
}

# Whether $1 is the binary of a group.
is_group() {
  local name=$1 main crate
  for main in crates/*/tests/group/*.rs; do
    [ -f "$main" ] || continue
    crate=${main#crates/}
    if [ "$(group_binary "${crate%%/*}" "$(basename "$main" .rs)")" = "$name" ]; then return 0; fi
  done
  return 1
}

# The files of the group $1 that the pull request concerns, as far as names tell: those it changes,
# and those named after a source file it changes (`conversation.rs`, `window_conversation`).
files_to_name() {
  local name=$1 main crate file path stem found
  for main in crates/*/tests/group/*.rs; do
    [ -f "$main" ] || continue
    crate=${main#crates/}
    crate=${crate%%/*}
    [ "$(group_binary "$crate" "$(basename "$main" .rs)")" = "$name" ] || continue
    while IFS= read -r file; do
      found=no
      while IFS= read -r path; do
        case "$path" in
          "crates/$crate/tests/$file.rs") found=yes ;;
          crates/*/src/*.rs)
            stem=$(basename "$path" .rs)
            if [ "$stem" = mod ]; then stem=$(basename "$(dirname "$path")"); fi
            case "$stem" in lib | main | src) continue ;; esac
            if [[ _${file}_ == *"_${stem}_"* ]]; then found=yes; fi
            ;;
        esac
      done <<< "$files"
      if [ "$found" = yes ]; then echo "$file"; fi
    done < <(sed -n -E 's|^#\[path = "\.\./([A-Za-z0-9_]+)\.rs"\]|\1|p' "$main")
  done
}

# Says, in the run's annotations and its summary, that `Tests:` names the whole group $1.
warn_group() {
  local name=$1 instead said
  instead=$(files_to_name "$name" | tr '\n' ' ')
  said="\`Tests:\` names the whole group \`$name\`, 1,000 to 3,000 tests on one runner (30 to 45 minutes): name the test files your change can break"
  if [ -n "$instead" ]; then said+=", here maybe \`Tests: ${instead% }\`"; fi
  said+=". The group is run all the same."
  echo "::warning::$said" >&2
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then printf '### Tests: a whole group\n\n%s\n' "$said" >> "$GITHUB_STEP_SUMMARY"; fi
}

# Not read as a stream: a failure of git must fail this script, not say "nothing changed".
# Deleted files are left out: there is nothing of them to run.
files=$(git diff --name-only --no-renames --diff-filter=AM "$BASE...$HEAD")
while IFS= read -r path; do
  case "$path" in
    crates/*/tests/*) select_test_file "$path" ;;
    # The run sandbox: real programs run through it, a fake would not tell.
    crates/flottille/src/confine.rs | crates/flottille/src/confine/linux.rs | \
      crates/flottille/src/mounts.rs | crates/flottille/src/landlock.rs | \
      crates/flottille/src/ssh_owned.rs | crates/flottille/src/runs.rs)
      add_file flottille real_programs
      ;;&
    crates/flottille-fake-*/src/*)
      crate=${path#crates/}
      crate=${crate%%/*}
      for test in "crates/$crate/tests/"*.rs; do
        if [ -f "$test" ]; then select_test_file "$test"; fi
      done
      ;;
    # Its sentences (`locales/`) are built into it as its sources are.
    crates/*/src/* | crates/*/locales/*)
      crate=${path#crates/}
      crate=${crate%%/*}
      if [[ $crate =~ $valid ]] && [[ $big != *" $crate "* ]] && [ -f "crates/$crate/src/lib.rs" ]; then
        if ! has "$crate" ${crates[@]+"${crates[@]}"}; then crates+=("$crate"); fi
      fi
      ;;
    # A workflow, a script or a tool is run by the tests that name it (they read ci.yml, run
    # package.sh…): those binaries run, so that a change of it is not judged by nothing.
    .github/* | tools/*)
      while IFS= read -r test; do
        if [ -n "$test" ]; then select_test_file "$test"; fi
      done < <(git grep -lF -e "$path" "$HEAD" -- 'crates/*/tests/*' | sed "s/^[^:]*://" || true)
      ;;
  esac
done <<< "$files"
# The files' binaries in one order, whatever the order git lists the paths in.
if [ ${#binaries[@]} -gt 1 ]; then
  mapfile -t binaries < <(printf '%s\n' "${binaries[@]}" | LC_ALL=C sort)
fi
if [ ${#crates[@]} -gt 1 ]; then
  mapfile -t crates < <(printf '%s\n' "${crates[@]}" | LC_ALL=C sort)
fi

# The description's own list, read on the first line that starts with `Tests:`.
line=$(printf '%s\n' "$body" | tr -d '\r' | grep -m1 -E '^[[:space:]]*Tests:' || true)
if [ -n "$line" ]; then
  line=${line#*Tests:}
  for name in ${line//,/ }; do
    if [[ $name =~ $valid ]]; then
      # A grouped file's name runs that file, as a changed file does; any other is a binary.
      found=no
      for crate_dir in crates/*/; do
        crate=${crate_dir#crates/}
        crate=${crate%/}
        if [ -f "crates/$crate/tests/$name.rs" ] && [ -n "$(group_of "$crate" "$name")" ]; then
          add_file "$crate" "$name"
          found=yes
        fi
      done
      if [ "$found" = no ]; then
        if is_group "$name"; then warn_group "$name"; fi
        add_binary "$name"
      fi
    else
      echo "::warning::\`Tests:\` lists \`$name\`, which is not a test binary's name: it is not run." >&2
    fi
  done
fi

# The test files that name what the change touches, whatever `Tests:` forgot (#2849). Two bounds: a
# word held by more than `named_everywhere` files says nothing, and no more than `named_most` files
# are added, five minutes of the runner at the median (docs/releases.md, "What CI checks").
named_everywhere=10
named_most=12

# The words of the changed lines (added or removed) of the sources and the sentences, as the tests
# would hold them, one a line: a string is looked for with its quotes, so that `"new-session"` is not
# found in `"new-session-main"`; what is beside a hole (`"allow-{number}"`) with the quote it has,
# `"allow-`; a piece of a sentence as it is, as a test may hold it with its values. A sentence of
# `locales/` gives its value and its key.
changed_words() {
  {
    git diff -U0 --no-renames "$BASE...$HEAD" -- 'crates/*/src/*.rs' &&
      # Whole: a key is under those of the lines above it.
      git diff -U1000000 --no-renames "$BASE...$HEAD" -- 'crates/*/locales/*.yml'
  } | LC_ALL=C awk '
    # What follows a hole and is no sentence is left out: an id is known by how it starts.
    function word(piece, left, right) {
      if (piece !~ /[A-Za-z][A-Za-z][A-Za-z]/ || length(piece) < 4) return
      if (piece ~ / / && length(piece) >= 12) { gsub(/^ +| +$/, "", piece); print piece }
      else if (left != "") print left piece right
    }
    function text(said, n, i, pieces) {
      n = split(said, pieces, /%?[{][^}]*[}]/)
      for (i = 1; i <= n; i++) word(pieces[i], i == 1 ? "\"" : "", i == n ? "\"" : "")
    }
    /^diff --git / { head = 1; next }
    /^@@ / { head = 0; next }
    head { if (/^(---|[+][+][+]) ./ && !/dev\/null$/) yml = /[.]yml$/; next }
    { sign = substr($0, 1, 1); line = substr($0, 2) }
    yml {
      if (!match(line, /^ *[A-Za-z0-9_]+:/)) next
      key = substr(line, 1, RLENGTH - 1); value = substr(line, RLENGTH + 1)
      depth = match(key, /[^ ]/); keys[depth] = substr(key, depth)
      if (sign == " ") next
      path = ""
      for (i = 1; i <= depth; i += 2) path = path (i > 1 ? "." : "") keys[i]
      gsub(/^ *"?|"? *$/, "", value)
      if (value != "") { print "\"" path "\""; text(value) }
      next
    }
    sign == " " || line ~ /^ *\/\// { next }
    {
      gsub(/\047\\?"\047/, "", line)
      while (match(line, /"([^"\\]|\\.)*"/)) {
        text(substr(line, RSTART + 1, RLENGTH - 2))
        line = substr(line, RSTART + RLENGTH)
      }
    }
  ' | LC_ALL=C sort -u
}

# Whether the test file $2 of crate $1 runs already.
runs_already() {
  local main binary=$2
  main=$(group_of "$1" "$2")
  if [ -n "$main" ]; then
    binary=$(group_binary "$1" "$main")
    if has "$binary:$2" ${filtered[@]+"${filtered[@]}"}; then return 0; fi
  fi
  has "$binary" ${binaries[@]+"${binaries[@]}"}
}

# Adds the files that hold the words, the most precise first: a word counts for one shared between
# the files that hold it. Says in the run's summary why each was taken, and all that was left out.
add_named() {
  local words tests=() path kind file why crate name ranked taken=0 took="" left="" wide="" said
  words=$(changed_words)
  for path in crates/*/tests/*.rs; do
    # The window's own tests all run in the job `guards` for a change of a source or a sentence.
    if [ -f "$path" ] && [[ $path != crates/flottille-window/* ]]; then tests+=("$path"); fi
  done
  if [ -z "$words" ] || [ ${#tests[@]} -eq 0 ]; then return 0; fi
  ranked=$({ LC_ALL=C grep -oHF -f <(printf '%s\n' "$words") "${tests[@]}" || [ $? -eq 1 ]; } |
    LC_ALL=C sort -u | LC_ALL=C awk -v most="$named_everywhere" '
      { at = index($0, ":"); file[NR] = substr($0, 1, at - 1); word[NR] = substr($0, at + 1); held[word[NR]]++ }
      # A word of the pull request, in the summary: short, and with nothing that Markdown reads.
      function shown(w) { gsub(/[`<>|]/, "", w); return "`" (length(w) > 60 ? substr(w, 1, 60) "..." : w) "`" }
      END {
        for (i = 1; i <= NR; i++) if (held[word[i]] <= most) {
          f = file[i]; score[f] += 1 / held[word[i]]; n[f]++
          if (n[f] <= 3) why[f] = why[f] (n[f] > 1 ? ", " : "") shown(word[i])
        }
        for (f in score) printf "file\t%.4f\t%s\t%s%s\n", score[f], f, why[f], (n[f] > 3 ? " and " n[f] - 3 " more" : "")
        for (w in held) if (held[w] > most) printf "wide\t%d\t%d\t%s\n", held[w], held[w], shown(w)
      }' | LC_ALL=C sort -t $'\t' -k1,1 -k2,2gr -k3,3)
  while IFS=$'\t' read -r kind _ file why; do
    if [ -z "$kind" ]; then continue; fi
    if [ "$kind" = wide ]; then wide+="- $why: $file files"$'\n'; continue; fi
    crate=${file#crates/}
    crate=${crate%%/*}
    name=$(basename "$file" .rs)
    if runs_already "$crate" "$name"; then continue; fi
    # In a crate with groups, a file no group declares is no test binary.
    if [ -d "crates/$crate/tests/group" ] && [ -z "$(group_of "$crate" "$name")" ]; then continue; fi
    if [ "$taken" -lt "$named_most" ]; then
      add_file "$crate" "$name"
      taken=$((taken + 1))
      took+="- \`$name\`: $why"$'\n'
    else
      left+="- \`$name\`: $why"$'\n'
    fi
  done <<< "$ranked"
  if [ -z "$took$left$wide" ]; then return 0; fi
  said="### Tests: the files that name what the change touches"$'\n\n'
  said+="This check runs a part of the tests: the whole suite runs after the merge."$'\n'
  if [ -n "$took" ]; then said+=$'\n'"Added, by the words they hold:"$'\n\n'"$took"; fi
  if [ -n "$left" ]; then said+=$'\n'"**Left out**, past $named_most files (name on \`Tests:\` those that matter):"$'\n\n'"$left"; fi
  if [ -n "$wide" ]; then said+=$'\n'"Words that say nothing, held by more than $named_everywhere files:"$'\n\n'"$wide"; fi
  echo "::notice::Test files added by what the change touches: $taken; left out: $(grep -c . <<< "$left" || true). The run's summary says why." >&2
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then printf '%s\n' "$said" >> "$GITHUB_STEP_SUMMARY"; fi
}
add_named

# A binary run whole needs no filter on its files; the binaries in one order, whatever the order
# the files were read in.
terms=()
if [ ${#filtered[@]} -gt 0 ]; then
  mapfile -t filtered < <(printf '%s\n' "${filtered[@]}" | LC_ALL=C sort)
  built=()
  for item in "${filtered[@]}"; do
    binary=${item%%:*}
    if ! has "$binary" ${binaries[@]+"${binaries[@]}"} && ! has "$binary" ${built[@]+"${built[@]}"}; then built+=("$binary"); fi
  done
  for binary in ${built[@]+"${built[@]}"}; do
    files=()
    for item in "${filtered[@]}"; do
      if [ "${item%%:*}" = "$binary" ]; then files+=("test(/^${item#*:}::/)"); fi
    done
    expr=$(IFS='|'; echo "${files[*]}")
    terms+=("binary(=$binary)&($expr)")
  done
  for binary in ${binaries[@]+"${binaries[@]}"}; do terms+=("binary(=$binary)"); done
  for crate in ${crates[@]+"${crates[@]}"}; do terms+=("package(=$crate)&kind(lib)"); done
  mapfile -t binaries < <(printf '%s\n' ${binaries[@]+"${binaries[@]}"} ${built[@]+"${built[@]}"} | LC_ALL=C sort -u)
fi

args=()
if [ ${#crates[@]} -gt 0 ]; then
  # Beside the unit tests, each binary's crate is named: `--lib` alone would build every crate's.
  packages=("${crates[@]}")
  for name in ${binaries[@]+"${binaries[@]}"}; do
    crate=$(crate_of_binary "$name")
    if [ -n "$crate" ]; then packages+=("$crate"); fi
  done
  mapfile -t packages < <(printf '%s\n' "${packages[@]}" | LC_ALL=C sort -u)
  for crate in "${packages[@]}"; do args+=(-p "$crate"); done
  args+=(--lib)
fi
if [ ${#binaries[@]} -gt 0 ]; then
  for name in "${binaries[@]}"; do args+=(--test "$name"); done
  if [ ${#terms[@]} -gt 0 ]; then args+=(-E "$(IFS='|'; echo "${terms[*]}")"); fi
fi
echo "${args[*]:-}"
