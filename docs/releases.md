# Releases

Flottille is installed from a built package, in seconds, rather than built with `cargo install`.
Every branch that matters publishes its own build, with a version that says where it comes from.

| Branch | Channel | Version (example) | Published as |
|---|---|---|---|
| `main` | stable | `0.3.0` | a GitHub release, tagged `v0.3.0` |
| `dev` | beta | `0.3.0-beta.12` | a pre-release, tagged `v0.3.0-beta.12` |
| `stable/X.Y` | rc (`install.sh` offers none: its builds install by `--version`) | `0.3.2-rc.1`, then `0.3.2` | a pre-release per push, tagged `v0.3.2-rc.1`; its release, marked latest when above the latest (see "Stable lines") |
| `next/X.Y` | next | `0.5.0-next.7` | a pre-release per push and per merge of dev, tagged `v0.5.0-next.7` (see "The next version") |
| `feat/*`, `fix/*` | alpha | `0.3.0-alpha.feat-46-packages.4` | only when its pull request holds the label `alpha` (see "An alpha, when asked"): a pre-release per push to it, once that run's `verify` passed, tagged `v0.3.0-alpha.feat-46-packages.4` like a beta, all deleted with the branch |

Nothing is published anywhere but GitHub's releases of the repository. **Releases are immutable**
(since 2026-11-04): a published version is never replaced, its tag never moved nor its files
changed, so each build is its own release, an alpha's too.

**Each line has a pre-release name of its own**: `-beta.N` is `dev`'s alone, `-rc.N` a stable
line's (a release candidate), `-next.N` the next version's. The beta channel (`install.sh
--channel beta`, `flottille update --channel beta`) reads `-beta.` releases and the latest stable
release, nothing else (below), so a line's build never takes it over; and two lines never publish the same version.
**The next channel** (`install.sh --channel next`, `flottille update --channel next`, **Next** in
the window) reads `-next.` releases only: the one published last of the highest next line still
open (`0.8.0-next.N` over `0.7.0-next.N` when both are). **A next line is closed** once dev's beta
or a stable of its version or above is published (the line was merged into dev, as `is_older`
trusts): its last next would be a step back from that beta, which sorts below it. With no line
open, `--channel next` says `there is no next version right now (its line is in beta
0.7.0-beta.1)`, and so do `install.sh` and the window's Update row; a build of the closed line, or
of the betas after it, that chose next follows dev's betas, as a next build that chose nothing
does, until the next line opens. The releases are read page by page (100 a page, ten at most)
until the page that holds a next build, so alphas and betas cannot push it off the first. There is no channel for `-rc.`: an rc is
installed by its version (`--version 0.3.2-rc.1`). Their binaries say their own channel, `rc` or
`next`, and `flottille update` with no flag stays on the line (see "Updating").

## Releasing

Branches reach `dev` by squash. A release does not: **`main` moves forward to a commit of `dev`**
(a fast-forward), and is then that very commit, with no squash and no merge commit of its own.
`main` is always an ancestor of `dev`.

- **The release pull request `dev → main` is opened for review**, and is never merged with the
  button. The `Release` workflow (`.github/workflows/release.yml`) closes it: started by hand
  (`gh workflow run release.yml --ref dev`, or "Run workflow" on its page, from `dev`), with the
  commit of `dev` to release as its input, a full SHA or `dev` for its head (the default). Once
  `main` is the pull request's head, GitHub shows it merged. Releasing an older commit of `dev`
  leaves the pull request open.
- **What it checks**: it runs from `dev` only; the branch is `dev` or a stable line
  `stable/X.Y` (never `next/*`), and the commit a full SHA or that branch's name, nothing else;
  the commit is on the branch named; for `dev`, `main` is its ancestor. Then it moves `main` through GitHub's API,
  not forced: GitHub refuses anything but a fast-forward, so nothing can be overwritten. Any of
  these refused, nothing moves and the run fails, saying why. Its job holds the token that
  writes `main` and runs no code of any branch: no checkout, no git, only `gh`.
- **Then the stable build**: a ref moved with the workflow's own token starts no `push` run, so
  the `Release` workflow starts `ci.yml` on `main` itself (`workflow_dispatch`, which a workflow's
  token may start), which builds and publishes as on any push. Run again when `main` is already
  the commit, it moves nothing and starts the build again, which publishes nothing already
  published.
- **`main` is not verified twice.** The commit released is a commit of `dev`, whose own push run
  verified it already: on `main`, the job `verified-on-dev` asks GitHub's API, with a token that
  can only read, for a run of `ci.yml` on that very commit, pushed to `dev`, that succeeded; a
  run succeeds only when its `verify` passed. Found, `verify` is skipped on `main`. Not found (no
  such run, a failed one, an error of the API), `verify` runs on `main` itself. `publish` runs
  only when `verify` passed in the run, or was skipped because that run on `dev` was found: never
  on a commit no `verify` passed on.
- **A stable line's commit** (`gh workflow run release.yml --ref dev -f branch=stable/0.3 -f
  commit=stable/0.3`, or a full SHA of the line) **is tagged, and `main` does not move**. The
  version is the one of that commit's release candidate, which CI published on its push once its
  `verify` passed (`v0.3.2-rc.1` releases `0.3.2`): a commit without one is refused. The workflow makes
  the annotated tag `v0.3.2` on it, its message naming the line (`stable/0.3`), through GitHub's
  API (a ref made, never one moved: a tag of that name on another commit is refused), then starts
  `ci.yml` on the tag, which builds and publishes it, marked latest when its version is above the
  release marked latest (see "What CI publishes"). Run again when the tag is
  there on that commit, it makes nothing and starts the build again. On its tag, `verified-on-dev`
  asks for the successful push run of that commit on its line.
- **The tag `vX.Y.Z` is put on the released commit**, the same commit on `main` and on `dev`. No
  tag is pushed by hand.
- **The stable version is the one dev already had**: the version of the beta of that commit,
  without its pre-release (`0.3.0-beta.12` releases `0.3.0`). **Its changelog** lists the commits
  of `dev` between the previous stable tag and it.
- A push to `main` that is not a commit of `dev` (none should happen) publishes nothing and
  fails its run, saying why. A run on a commit already released publishes nothing. So does a run
  on a tag `vX.Y.Z` whose commit is not on `stable/X.Y`, or has no release candidate of
  `X.Y.Z` (`-rc.N`).

**The two first releases were made by squash** (0.1.0 and 0.1.1): each squash on `main` was
tagged `vX.Y.Z`, the head of `dev` it squashed was marked `released/vX.Y.Z`, and a merge of the
squash that changed no file was recorded on `dev` (`chore(repo): record the X.Y.Z release in
dev's history`), so that `main` is in `dev`'s history. Those marks and records stay and are still
read (below); no new release makes either.

## The version

Computed, never typed (`tools/version.sh stable|beta|alpha [--branch <name>] [--at <commit>]`,
for HEAD and its branch by default):

- **It counts from the last release**: the highest stable tag `vX.Y.Z`, compared as versions,
  wherever it is, but the releases of the stable lines (below), and from its own commit on, the commit of `dev` it released (a release made by
  squash: from its mark `released/vX.Y.Z`). The commits counted are those of the build's own
  history that the release does not hold, so a feature branch started before a release counts
  only its own commits after it, and the next version is the one `dev` gets.
  Pre-release tags (`v0.3.0-beta.12`) do not count. Without a stable tag, from `0.0.0` and the
  first commit.
- **The next version** follows the Angular commits counted (`tools/commit-message.sh` is the rule
  they follow), merges left out: `feat` bumps the minor, `fix` and `perf` the patch, a `!` after
  the type or a `BREAKING CHANGE:` footer the major. Nothing that bumps is the next patch.
  **Before 1.0, everything bumps one level less**: a breaking change bumps the minor and a `feat`
  the patch, so the 0.1 line takes the everyday features (0.1.2, 0.1.3…) and the minor moves
  only when the maintainer says so (below). From 1.0 on, `feat` bumps the minor again.
- **`Release-As: X.Y.Z` moves the version by hand.** A footer of that form in the message of a
  commit of dev's own line since the last release (a squash's body) sets the next stable version,
  and the betas and alphas that follow it (`0.2.0-beta.N`). It applies when it is above the
  computed one (equal changes nothing), and it is forgotten once
  released, the next release counting from its tag. **With several, the newest applies** (in one
  message, the last), so a later commit corrects an earlier one, whose message stays for ever: after
  `Release-As: 1.0.0` by mistake, a squash whose body ends with `Release-As: 0.10.0` gives `0.10.0`.
  A newest value below the computed version, or not `X.Y.Z`, is refused: `tools/version.sh` exits 1
  naming the commit, and so fails the build until the next squash corrects it. An older one that is
  wrong so is ignored, with a warning in the build's log. Example: the Specs pull request is developed on `feat/specs` and reaches
  `dev` as one squash whose body ends with `Release-As: 0.2.0`; the next stable is `0.2.0`
  instead of `0.1.x`, the betas after it `0.2.0-beta.N`, and the release after that `0.2.1`.
- **Dev's betas number above the ones a rewrite replaced.** A published release's tag stays
  forever, even once the release is deleted (GitHub's immutable releases take the name for
  good), so when dev's history is rewritten (dev rebuilt as the 0.6 line once the 0.7 work had
  reached it by mistake), its count would give names already taken, or lower than the latest
  beta, which the beta channel and the phone would never install over it. A beta of dev is
  therefore `X.Y.Z-beta.(K + N)`, with `K` the highest `M` of the tags `vX.Y.Z-beta.M` on a
  commit its history does not hold (0 when there is none). It moves nothing else: the stable
  version, an alpha, a line's.
- **Above every stable line.** A version of `dev` (and of its branches) is never at or below a
  release a stable line made: when it would be, it is the next minor above the highest of them,
  so a `v0.3.1` made on `stable/0.3` never makes `dev` compute `0.3.x`. A stable line's releases
  are told from `dev`'s by their tag, annotated and naming the line.
- **On a stable line `stable/X.Y`**, it counts from the highest `vX.Y.*` tag of the line's own
  history (the one it started from, or its latest release), and only the patch moves, whatever
  the commits say: `X.Y.(P+1)-rc.N`, then `X.Y.(P+1)`. The patch is also above every `vX.Y.*`
  tag out of its history (a `v0.3.1` `dev` released makes the line `0.3.2`), so a line never
  takes a version `dev` released. `Release-As` is refused there (exit 1, naming the commit).
  **A line with no commit since its tag publishes nothing**: just cut, or right after its
  release, `tools/version.sh` exits 3 on every channel, and CI's push run skips.
- **On `next/X.Y`** it is `X.Y.0-next.N`, `N` counted as for `dev`, and refused (exit 1) when
  `X.Y.0` is not above the version computed as for `dev`: `next` is always above `dev`.
- Several lines at once each count their own (`stable/0.3`, `dev` at `0.4.0`, `next/0.5`).
- **Only the build's own line is read**: the commits counted, the types that bump and the
  changelog follow first parents only, so a release squash that a record of the releases made by
  squash reaches through its second parent is neither counted nor listed, and a merge is one
  commit of that line.
- **The beta and alpha numbers** count those commits (first parents only, so a merge counts
  once): each squash into `dev` makes the next beta, numbered after the previous one, and the
  first beta after a release is `-beta.1`. The record of the 0.1.1 release counts as one beta of
  0.1.2.
- **An alpha names its branch**: each byte of the name but ASCII letters, digits and dashes is a
  dash, `feat/46-packages` giving `alpha.feat-46-packages.<n>` (the branch's slug). CI, its
  cleanup, `install.sh` and `flottille update` follow that one rule. **Only a branch named
  `feat/` or `fix/` then ASCII letters, digits and dashes has alphas**, so that no two share a slug:
  `feat/a_b` or `feat/a/b`, whose slug would be `feat/a-b`'s, gets its checks and no alpha, and its
  run says why.
- **An alpha's number can go down**: it counts the branch's commits, so a force-push with fewer
  of them gives a lower `N`: a new release, but the highest alpha of the branch (the one
  `install.sh` and `flottille update` take) stays the former one. A force-push with as many
  commits gives a version already published, which is not published again. The numbering stays
  as it is: rewriting a branch is the exception.

`Cargo.toml` keeps its own version; CI gives the computed one to the build
(`FLOTTILLE_BUILD_VERSION`, `FLOTTILLE_BUILD_CHANNEL`, `FLOTTILLE_BUILD_BRANCH`, read by
`crates/flottille/build.rs`). `flottille --version` says the version, the channel and the commit:
`flottille 0.3.0-beta.12 (beta, 3f2a9c1d7b44)`; a build of `stable/X.Y` says `rc`
(`flottille 0.3.2-rc.1 (rc, …)`), a build of `next/X.Y` says `next`. A build CI did not make is `local`:
`flottille 0.1.0 (local, 3f2a9c1d7b44)`.

**The Android app has the repository's version** (`apps/android`, `docs/remote.md`, "The Android
app"): CI gives each build's version (`tools/version.sh`, whatever the channel: stable, beta or an
alpha) to Gradle as the APK's `versionName` (`-Pflottille.version`), and its `versionCode` derives
from it, always rising (`apps/android/version-code.sh`: `(X*10000 + Y*100 + Z) * 10000 + slot`, the
slot ordering an alpha, a beta, a release candidate and the release of one `X.Y.Z`; a minor or a patch
of 100 or more, or a major of 21, is refused and fails the build; so is a beta, a candidate or a next
version past the 2999th of one `X.Y.Z`: two would share a code, and a phone that has the first would
refuse the second). The APK is built by CI, never by
hand and never with the SDK of a computer: the `android` job installs what the project names, builds
it on every pull request that touches the app (and every push), reads the version back out of it,
and keeps it as the artefact `android-apk` (14 days), so a test on a phone installs the CI's build.
**The build holds no key**: Gradle builds the release APK unsigned (no signing configuration reads
the environment), and `apk.sh` signs a copy of it with a key made for the run, to install for a test
(`flottille-<version>-debug-signed.apk`, never released). The release key signs in **`android-sign`**,
a job of its own that runs on a `push`, and on the **release build of `main`** (the `Release`
workflow starts ci.yml on `main` by `workflow_dispatch`, and a commit `main` holds is always a
released commit of `dev`, so the release carries its APK as its beta did), never on a pull request's
run, nor on a run started by hand on any other ref (a stable line's tag included: its release has
no APK yet), in the environment `android-release`. It runs no third-party action and no script of the repository:
it downloads the unsigned APK of the build job (`android-unsigned`), signs it with the runner's own
`apksigner` in one step, the only one that holds the secrets (`--ks-pass env:…`, `--key-pass env:…`),
and uploads `android-signed`. It compares the print of the certificate with the release key's, which
every published APK carries: no phone could install an update of another key, so such an APK is not
kept, the release goes out without it (the desktop's and the hub's files are whole), and the job
`android-key` fails the run to say it. **The day the key changes**, on purpose, the signing gives the history too, or no installed app takes the
update: `apksigner rotate --out lineage --old-signer … --new-signer …` once, with both keys, then each
signing names the old key, `--next-signer` the new one, `--lineage` that file and
`--rotation-min-sdk-version 31` (the app's oldest Android), and every one after it does so for ever.
The print in `ci.yml` becomes the new key's, and the same step checks that the history holds the first
one (`apksigner lineage --in <apk> --print-certs`): `android_apk` fails a new print without both.
`publish` attaches that artefact to the GitHub release of its version,
with the other artefacts, and only that one, and only in the runs that signed (a push, the release
build of `main`): never an APK of a pull request's run, whatever its file is called. A phone that holds a debug-signed build uninstalls it
before the release's. **The app updates itself from these releases** (`docs/remote.md`, "The app's
update"): the tag, the name of the APK and the key never change, since the apps installed look for them.

**What the maintainer sets once** (repository settings, never in the repository; until then the
job signs nothing and says so in a notice, and the release carries no APK):

1. *Settings → Environments → New environment*: `android-release`. Create it before the first push that follows
   the merge: a job that names an environment that does not exist creates it, with no protection.
2. In it, *Deployment branches and tags → Selected branches and tags*, and add these four patterns:
   `main`, `dev`, `stable/*`, `next/*` (the branches whose pushes run CI, and `main`, which the
   release build runs on). No pull request's
   branch, no feature branch and no tag then reaches the environment's secrets.
3. In it, *Environment secrets* (**not** the repository's secrets, which any branch's workflow
   can read): `ANDROID_KEYSTORE_BASE64` (the keystore file, base64), `ANDROID_KEYSTORE_PASSWORD`,
   `ANDROID_KEY_ALIAS` and `ANDROID_KEY_PASSWORD`. No file of the repository holds a key or a
   password.
4. Optional: *Required reviewers* on the environment, to approve each release's signing.

The same four secrets must not exist as repository secrets: the environment's are the only ones
the workflow reads, and the signing step the only one that names them.

## What CI checks

`.github/workflows/ci.yml` judges a commit **once**, and a pull request only by a **fast check**:
about five minutes, not twenty.

- **A pull request** (the required check is its `verify`) runs `check` (formatting and clippy),
  `commit-messages`, and **the tests it touches** (`test-selected`): the test binaries whose
  files it adds or changes (`crates/<crate>/tests/<name>.rs` is the binary `<name>`; so is any file
  of `crates/<crate>/tests/<name>/` that has a `main.rs`). `crates/flottille` links its tests as a
  few **grouped** binaries (`tests/group/<group>.rs`, whose `mod` lines declare the files, which
  stay in `tests/`; `AGENTS.md`, "Adding a test file"): a changed file of a group runs **that
  file's tests only**, the group's binary filtered to `<file>::` (`--test group_x -E
  'binary(=group_x)&(test(/^<file>::/))'`), and a `mod` line added to a group's main adds the file
  it names. The check also takes the binaries whose files name a changed file of `.github/` or
  `tools/` (the tests that read `ci.yml` or run `package.sh` judge a change of them), and those
  listed on a line of its description, `Tests: <name> <name>…`, a binary's name or a grouped
  file's (the developing agent lists those it ran; the description is read when the jobs run, so
  running them again picks up a line written after the push). **The line names files, not whole
  groups**: a group is 1,000 to 3,000 tests on one runner, 30 to 45 minutes where the files that
  matter take under ten. One that names a group is obeyed, with a warning in the run's summary that
  says the files to name instead when the changed files tell. A change of the run sandbox
  (`confine.rs`, `confine/linux.rs`, `mounts.rs`, `landlock.rs`, `ssh_owned.rs`, `runs.rs`) runs
  `real_programs`, which runs real
  programs (`ssh`, `git`, `gh`, `cargo`, `node`, `pnpm`, `curl`) through it. Beside those binaries,
  it runs the **unit tests** of each crate whose `src/` it changes and that has a library (`-p
  <crate> --lib`, the window's included: #991 broke one of them unseen, #1680); each selected
  binary's crate is then named too, so that `--lib` builds those crates' libraries and no other.
  A change of a fake program's `src/` runs that fake's own tests.
  It adds by itself **the test files that name what the change touches** (#2849), whatever `Tests:`
  forgot: each string a changed line of a `src/` holds (an id, a word), and each changed sentence of
  a `locales/`, by what it says and by its key, is looked for in the files of `crates/*/tests`. A
  word held by more than 10 files says nothing; the files are taken the most precise first, a word
  counting for one shared between the files that hold it, and no more than 6 are added (three minutes
  of the runner at the median, nine at most over 81 merges, where the job takes 16). The run's summary says which
  words took each file, **which files were left out** and which words said nothing: read it, and name
  on `Tests:` a file left out that matters. Words do not tell everything: a test that breaks by what
  the program does, not by what it says, is found by `Tests:` or by the whole suite after the merge.
  `flottille` has no library: the unit tests of its binary are the guards' (below), and no other
  binary of the workspace has unit tests. `.github/scripts/pr-tests.sh` decides, from the changes
  and the description, nothing else. A pull request that touches no test and no such source runs `check` alone.
  Beside them, **the guards** (`guards`) run on every pull request the Rust suite runs for,
  whatever it changes: the tests that hold a rule over the whole repository, which no pull
  request's files select (the unit tests of the `flottille` binary, every command's section of
  `docs/cli.md` among them, `window_parity`, and the window's `window_rules`). When a `.rs` file
  changes, they also run every other test that reads the sources and starts nothing, whatever
  `Tests:` says: the binaries of `crates/flottille-window/tests/` (`the_pointer`, `the_rule`…, a
  new one included), and of `group_daemon` those `source_rules` names in
  `.github/scripts/pr-tests.sh`, which chooses them (`pr-tests.sh guards`): the two of `protocol`
  that hold the catalogue of methods, the two of `release` that hold the groups' files. Such a test
  added to `group_daemon` is added to that list. A push
  to a feature branch (`feat/**`, `fix/**`) runs **nothing**: its pull request's run is its run.
  That run builds no package, unless the pull request holds the label `alpha` ("What CI
  publishes").
- **A push** to `dev` (each merge), `main`, `stable/*`, `next/*` or a tag runs **the whole suite**
  (below). It **blocks nothing**: a pull request's `verify` never waits for it, and a failure there
  names the test and the merge that brought it, to be fixed by a pull request of its own while
  merges go on (no freeze of `dev`). What it does gate is the publish of that push (`dev`'s beta,
  a line's release candidate): `publish` waits for its `verify`.

**macOS and Windows** have a workflow of their own, `.github/workflows/systems.yml`: on
`macos-15` and `windows-2025` (images named by their version, as every job's), it runs clippy, then
the unit tests, of every crate the window is made of: `flottille-protocol`, `flottille-system`,
`flottille-face`, `flottille-core`, `flottille-link`, `flottille-client` and `flottille-window`. On
macOS it takes the daemon's crate too: clippy, its unit tests, and the group of its integration tests
that says what the daemon does on every system, `group_systems` (`tests/every_system.rs`, and
`tests/mac_sandbox.rs`, the attacks on the sandbox of macOS). The other
groups rest on Linux, each saying what for at its top. It
runs on each push to `dev`, and on a pull request that touches one of them (of the daemon's crate,
what a system does its own way alone: the macOS runners are few), `Cargo.toml`,
`Cargo.lock`, `.gitattributes` or the workflow; another pull request has no run of it. It is no
required check and nothing is published after it: red, it says that a change made the way to these
systems longer, to be fixed before the merge, or by a pull request of its own when only `dev`'s run
saw it. What a system does its own way goes in `crates/flottille-system`, one small module by
subject; its callers never ask which system they run on. A test that holds on a Unix system only
(modes, links, pipes) is marked `#[cfg(unix)]`; one that rests on Linux, `#[cfg(target_os =
"linux")]`, with its reason.

**A pull request writes no cache**: it reads those dev's pushes write (`save-if` on every
`Swatinem/rust-cache`, and Gradle's downloads saved by a push only), which its own would evict from
the repository's 10 GB while serving it alone.

Every job that installs system packages does it through `tools/apt-install.sh`, never `apt-get`
itself: GitHub's runners sometimes hand an `apt-get update` an incomplete index (`E: Unable to
locate package`), so the script retries the update and the install as one pair, three times with a
wait, and fails with apt's output when the last try does (#1812). `apt_install` refuses a workflow
that calls `apt-get`.

Every job that compiles links with **mold** (`rui314/setup-mold@v1`, which makes it the default
`ld`: no flag changes, so the caches stay valid).

The jobs of the whole suite's run:

- **`check`**: formatting and clippy (on a pull request too).
- **`build-tests`** compiles every test once and packs them, with the fakes they spawn, in a
  nextest archive (`cargo nextest archive`), uploaded as an artifact (kept a day).
- **`test`**, twelve partitions at once: each downloads the archive and runs its twelfth
  (`cargo nextest run --archive-file … --partition count:k/12`) with the `ci` profile, against
  its own checkout of the repository (`--workspace-remap .`, for the files the tests read). A
  partition compiles nothing.
- **`doc-tests`** runs the doc tests once (nextest does not), beside the partitions.
- **`real-browser`** runs the tests that drive the real Playwright MCP (`connections::` of
  `group_remote`: the vault's browser login, a `*.localhost` name on this machine's network),
  which no other job can run: they need Playwright MCP at the version CI tests (the job installs
  `@playwright/mcp@0.0.86`) and its Chromium (`npx playwright install chromium`), the system's
  own Chromium beside it (a plain package of it, not Ubuntu's snap, #1763), and print
  `skipped:` and pass without them. The job installs them
  (and Weston, for the headed tests of #1066, which start one of their own) and sets
  `FLOTTILLE_REAL_BROWSER=required`, which turns each of those skips into a failure, so that a
  change of the browser's sandbox never passes with them skipped; on a machine without the
  variable they stay a skip. A push runs it; a pull request runs it when it changes the
  connections extension, `landlock.rs`, `mounts.rs`, `browsers.rs`, `tests/connections.rs` or
  `ci.yml` (`changes`, its output `browser`). It builds on the cache dev writes, like
  `test-selected`, and its pull request says how long it took.
- **`android`** (`apps/android/ci.sh`) builds the mobile core and runs the app's unit tests and
  its instrumentation tests. A pull request runs it only when it changes the phone's own code:
  `apps/android/`, `crates/flottille-mobile/`, the face's model
  (`crates/flottille-face/`, which the phone's is held to) or `ci.yml`; not for
  `crates/flottille-link/` nor `Cargo.lock` alone, which the core is built from too. A push always
  runs it, and a red one keeps that push's build (dev's beta) from being published: a change of
  those that breaks the phone is seen there, and fixed by a pull request of its own. **The unit tests never fetch**:
  Robolectric would download the `android-all` jar of each SDK it runs on from Maven while the
  tests run, and a hiccup of the network failed a build. The jar is a Gradle dependency
  (`org.robolectric:android-all-instrumented`, in `apps/android/app/build.gradle.kts`), fetched
  by `:app:fetchRobolectricJars`, a step of `ci.sh` of its own (tried three times) that runs before
  any test, and every test task reads it from there with `robolectric.offline=true`: a test that
  needs a jar it was not given fails, it never goes to the network. Gradle's downloads
  (`~/.gradle/caches/modules-2`) are kept from one run to the next: Maven Central answers a jar
  fetched on every run with 429, Too Many Requests. The cache is saved even when the build failed
  (a key with the run's id: a saved cache never changes), `settings.gradle.kts` reads Google's
  mirror of Maven Central before Maven Central, and `gradle.properties` has Gradle retry a
  download.
- **`verify`**, the required check, always concludes. On a push it fails unless `check`,
  `build-tests`, `doc-tests` and every partition passed; on a pull request, unless `check`,
  `guards` and `test-selected` did (`test-selected` skipped, for a pull request that selects nothing, is a
  pass). Skipped is also a pass when `changes` said the Rust suite is not needed, and when `hub`
  or `real-browser` ran, it must have passed.

**A failed test is retried**, twice (`.config/nextest.toml`, the profile `ci`): one that passes
on a retry does not fail the run, and **is not hidden**. Each partition's summary, and `verify`'s
for all of them, has a `Flaky tests` section listing each test with its attempts
(`.github/scripts/flaky-report.sh`, read from nextest's JUnit report), and `verify` raises a
warning: those tests are fixed, not absorbed. A test that fails every attempt fails the run.

## What CI publishes

On a push to `dev`, `stable/*` or `next/*`, on `main` or a stable line's release tag when the
`Release` workflow starts it, and on `next/X.Y` when `forward.yml` merged `dev` into it,
`.github/workflows/ci.yml` runs two jobs beside its checks. A pull request from a branch of the
repository named `feat/…` or `fix/…` (letters, digits and dashes after it, see "The version")
**that holds the label `alpha`** runs them too, for its alpha,
on the **head** commit of the branch, not on the merge commit GitHub makes for the tests (`changes`
decides it: a fork's token cannot write, and a branch of another name never had an alpha).

**An alpha, when asked.** Without the label a pull request builds no package: no `build`, no
`publish`, and `hub` only when it changes the hub. To have one, add the label (`gh pr edit <n>
--add-label alpha`), then push, or run all the jobs of its last `ci` run again (`gh run rerun
<run>`, once that run has ended; the failed jobs alone are not enough): `changes` reads the labels
when it runs, not as they were at the push. Each later push publishes one more, until the label is
removed. Labels that cannot be read publish nothing, with a warning.

The two jobs:

- **`build`** runs the branch's code with a token that can only read. On Ubuntu 22.04, old
  enough a C library (glibc 2.35) that the binary runs on current Arch and Debian stable, it
  computes the version, builds with `cargo build --release --locked -p flottille` and makes:
  - **The archive**: `flottille-<version>-x86_64-linux.tar.gz` (`tools/package.sh`), one folder
    `flottille-<version>/` holding `flottille` (the window included), `LICENSE` and
    `LICENSE-fonts.txt` (the SIL Open Font License of Figtree, DM Mono and Geist, the fonts the
    window carries), `LICENSE-icons.txt` (those of the icons and the marks it draws, MIT and ISC) and
    `share/`: the desktop entry and the icon (`packaging/linux/`, see "The launcher entry"), and its
    SHA-256 sum beside it, `<archive>.sha256`, as `sha256sum --check` reads it. The same files
    give the same archive: no owner, no time of the build. The program in it has no debug
    section (the line tables, half of its weight, which an update would download for nothing), and
    keeps its symbols: a stuck daemon's stacks still name each function.
  - **The debug file**: `flottille-<version>-x86_64-linux.debug.gz`, the debug sections of that
    very program, beside the archive and tied to it by the program's build id and debug link
    (`docs/reference/daemon.md`, "Before ending a stuck daemon"). It ends `.debug.gz`, never
    `.tar.gz`: `install.sh` and `flottille update` take a release's archive by that ending, and
    nobody downloads the debug file but who diagnoses.
  - **The face's fixture**: `face-fixture-<version>.txt`, the very
    `crates/flottille-face/src/phone.txt` the face's model is held to, which a program that
    ports the living face checks itself against (`docs/reference/face.md`).
  - **The notes**: the version, the channel and the commit, how to install it with the
    `install.sh` of that very commit, the system libraries the window needs (fontconfig, freetype,
    xkbcommon and xkbcommon-x11, wayland-client or libxcb, a Vulkan loader and driver), then the
    changelog (`tools/changelog.sh`, "What's new" below): the notes of the pull requests, by
    area, the fixes last, then under `### All changes` the Angular commits counted, oldest first,
    grouped under breaking changes, features, fixes, performance and other changes, each
    `- **<scope>**: <subject>` with the pull request number its squash kept.
- **`publish`**, once `verify` passed on the pushed commit (on `main`, here or on `dev`, see
  "Releasing"; for an alpha, on the pull request's own run, so that no alpha is published for a
  commit whose run is red), runs none of the branch's code: it
  takes what `build` made and alone holds the right to write releases and tags. It runs no git
  and never works inside the artifact's folder, whose files the branch's code made (a
  repository's layout left there would hand git its configuration): only `gh`, naming the files
  it uploads. **First of all, it checks what `build` says**: the branch's own `tools/version.sh`
  computed it, and a broken one could name a stable tag, which every later version would count from.
  The tag must have the one shape its event allows, read from the event alone, and the channel and
  the version be that tag's; anything else fails the job, saying why, with nothing written:
  - `main`: `vX.Y.Z`; a stable line's release tag: that very tag;
  - a push to `dev`: `vX.Y.Z-beta.N`; to `stable/X.Y`: `vX.Y.Z-rc.N` of that `X.Y`; `next/X.Y`:
    `vX.Y.0-next.N` of that `X.Y`;
  - a pull request: `vX.Y.Z-alpha.<slug>.N`, the slug its own branch's.

  Right before writing, it reads the branch's tip again through GitHub's API: a
  deleted branch publishes nothing. **A green run of `dev`, `stable/X.Y` or `next/X.Y` publishes
  its pre-release though the branch moved on** (the suite takes longer than the next merge),
  unless:
  - a higher pre-release of the same branch is already out: the version counts from the commit, so
    it is a later commit's, and the pre-releases stay in order (the beta channel takes the last one
    published). The run says `v0.3.0-beta.13 is already out: v0.3.0-beta.12 is not published`, and
    succeeds. `dev`'s are compared with every beta, a line's with those of its own `X.Y`; one
    `publish` at a time runs per branch;
  - its version was released since the run computed it (the tag `vX.Y.Z` is there): it would hold
    newer code than the release under a lower version, and whoever took it would be offered the
    older code. The run says `v0.3.0 is already out: v0.3.0-beta.13 is not published`, and
    succeeds; the next push gives the next version's. An alpha is held back the same way;
  - the branch no longer holds the commit (its history was rewritten).

  `main`, a line's release tag and an alpha's branch that moved on to another commit publish
  nothing (the later push publishes itself). Then:
  - on `main`, the release `vX.Y.Z` on the commit released, marked latest;
  - on `dev`, the pre-release `vX.Y.Z-beta.N`;
  - on `stable/X.Y`, the pre-release `vX.Y.Z-rc.N`, and on `next/X.Y` the pre-release
    `vX.Y.0-next.N`, their notes installing that very version (`--version`); on a stable line's
    release tag, the release `vX.Y.Z`. The stable channel reads the release marked latest
    (`/releases/latest`), so a line's release is marked latest when its version is above the
    one marked (always so when only the latest line is kept: the fix reaches its users), and
    not when below (an older line's would take the channel back). When the API does not say
    which is latest, nothing is published and the run fails: run again;
  - for a feature branch's pull request that holds the label `alpha`, the pre-release
    `vX.Y.Z-alpha.<branch>.N`, one per push to the pull request, marked pre-release and never
    latest. A branch with no pull request, or whose pull request has no such label, has no alpha.

  **Nothing is replaced**: the release is made with its files in one `gh release create` (an
  immutable release takes none afterwards), and a version already published, of any channel, is
  left as it is (run again, or a branch pushed over to the same number). A release left as a
  draft by a failed upload is deleted and made again. No alpha is pruned while its branch lives:
  they pile up, one per push, until the branch is deleted.

  **The old pre-releases are pruned**: a beta is published per merge into `dev`, a next build or a
  release candidate per push of its line, and the phone reads one page of a hundred releases.
  **`.github/workflows/beta-cleanup.yml`**, a workflow of its own, keeps of each version **the last
  ten betas, the last ten next builds and the last ten release candidates** (`vX.Y.Z-beta.N`,
  `-next.N`, `-rc.N`, by `N`), and **the last two of each once `vX.Y.Z` is released** (a machine or
  a phone may still be on one). It deletes the older, each with its tag
  (`gh release delete --cleanup-tag`), the oldest version first. It is never a job of `ci.yml`: a
  failure (a deletion the settings refuse) or a cancellation there would fail or cancel the push run of `dev`, which
  `verified-on-dev` reads to let `main` skip its verification. It runs every six hours and by
  hand (a release made with the workflow's token starts no `release` run, so there is none to
  wait for), **deletes at most thirty per run, two seconds apart** (each is two writes, and
  GitHub's secondary rate limit refuses a burst), so a pile drains over a few runs and a run with
  nothing to delete is a listing. **A dry run** (`gh workflow run beta-cleanup.yml --ref dev -f
  dry_run=true`) lists in its log every one that is old, and deletes none. It holds the token that
  deletes releases and nothing else (no checkout, no action, nothing of a branch). **A release is never deleted, whatever its name**
  (GitHub's own mark says what is a pre-release), nor is an alpha (`alpha-cleanup.yml`'s). A
  pre-release a newer one has replaced is no longer a build anyone installs: `install.sh` and `flottille update` read the newest, and a
  version is counted from the commits, not from the tags, so pruning moves no number. A stable
  line's commit is released from its own candidate's tag ("Releasing"): one older than the last ten
  can no longer be.

### The hub

`flottille-hub` (`docs/remote.md`, "The hub") is built and published beside Flottille, by the same
two jobs' workflow (`ci.yml`), in jobs of its own. Every release carries, beside Flottille's
archive:

- **A static binary per architecture**, in an archive and its SHA-256 sum:
  `flottille-hub-<version>-linux-x86_64.tar.gz` and `flottille-hub-<version>-linux-aarch64.tar.gz`
  (`tools/package-hub.sh`, the sum as `sha256sum --check` reads it). The folder holds `flottille-hub`,
  `LICENSE`, `compose.example.yml` and `flottille-hub.service`. They are built for the musl targets
  (`x86_64-unknown-linux-musl`, and `aarch64-unknown-linux-musl` cross-compiled with the other
  architecture's C compiler, nothing emulated), so that they run on any Linux of that architecture.
  The aarch64 binary is never run in CI (the runners are x86_64 and nothing is emulated): it is
  built, checked static and packaged, and its image is built, not started.
  Their names do not end `-x86_64-linux.tar.gz`: `install.sh` and `flottille update` take that for
  Flottille's own archive and ignore the hub's.
- **A container image**, for both architectures under one name, `ghcr.io/<owner>/<repository>-hub`
  (the repository's own path, lowercased), tagged with the release's version (`0.4.0-beta.3`) and
  `latest` when that release is the latest (GitHub's `releases/latest` names it; a read that fails
  is red and sends nothing, and the job run again puts the tag on an image already pushed). A job of
  its own pushes it once the release is published; it sends the image the build made and runs
  nothing of the branch. It sends it with
  `skopeo`, not `docker push`, which fails ("unknown blob") when the registry does not list at once
  a layer it just took, and tries three times. A push that still fails is red and says that the
  release itself is out: the job is run again. An alpha has no image (they would pile up). The image
  is `crates/flottille-hub/Dockerfile`: the binary and nothing else (`FROM scratch`), run
  as an unprivileged user, its state in `/var/lib/flottille-hub`. It carries the label `org.opencontainers.image.source` (the repository's own URL, given to the
  build), which links the package to the repository. GHCR makes a new package **private**: it is
  switched to public once, in the package's settings, after the first release that pushes it.

**Running it.** Whichever the way, the hub listens on port **7448** and keeps its key and its member
list in a state folder (`--state`): that folder is what to back up.

- *docker compose*: `crates/flottille-hub/compose.example.yml`, with `FLOTTILLE_HUB_IMAGE` set to
  the image and its version. It publishes 7448 on the host's loopback and keeps the state in a named
  volume, read-only and with no capability; the host's reverse proxy, which holds the certificate and passes HTTP upgrades on, is what
  to open (443). Each device pairs in pair mode, run beside the hub that runs:
  `docker compose -f compose.example.yml exec hub /flottille-hub --state /var/lib/flottille-hub pair
  --public-url https://hub.example.net` prints a code and its QR for one device, holding the
  address the devices reach the hub at (`docs/remote.md`, "Pairing").
- *systemd*: the binary at `/usr/local/bin/flottille-hub` and
  `crates/flottille-hub/flottille-hub.service` in `/etc/systemd/system/`, a service of its own user
  with `/var/lib/flottille-hub` as its state, and no capability, a filtered set of system calls,
  and IP and Unix sockets only. The unit's `ExecStart` gives `--public-url`, the address the devices
  reach the hub at through the proxy (edit it): a hub on the loopback has no address of its own to
  put in a code, and `pair` refuses to print one without. A device pairs with
  `sudo flottille-hub --state /var/lib/flottille-hub pair`, beside the service; its log is in
  `journalctl -u flottille-hub`.
- To reach the hub without a proxy, give it a certificate (`--tls-cert`, `--tls-key`) and open its
  port; the image and the unit are plain on the loopback by default.

**The CI of the hub** is the job `hub` (one run per architecture): it builds the binary, and checks
what the release promises, each as a step named after its scenario:

- `the_static_binary_runs_with_no_shared_library`: `tools/check-static.sh` (`file` says static,
  `ldd` lists no library), and the x86_64 binary is run;
- `the_image_starts_says_how_to_pair_and_answers_on_its_port`: `tools/check-hub-image.sh` starts
  the image as the compose example does (read-only, no capability, no new privilege) on a loopback
  port, finds in its log how to pair a first device, and gets the hub's answer on its port;
- `the_compose_example_is_valid`: `docker compose config` on the example.

It runs on a pull request **only when the hub or its release changes** (`changes`: the hub, `flottille-link`,
`flottille-protocol` and `flottille-system` it is built from, `Cargo.toml`, `Cargo.lock`, `LICENSE`, `ci.yml`,
`release.yml` and the three tools above), and on every push that publishes, and on a pull request that publishes an alpha (the label `alpha`), which holds its archives. `verify`, the required
check, fails when `hub` ran and failed (skipped is fine), so that a red hub is not merged and does
not stop every release afterwards: `publish` waits for it and puts the archives in the same
`gh release create`: a release is whole or is not made.

`.github/workflows/alpha-cleanup.yml` deletes the alphas of a branch, with their tags, when
the branch is deleted (an immutable release may be deleted), and the rolling `alpha-<branch>`
release of the former design when one is still there. Its job runs for a `feat/*` or `fix/*` branch
only: no other has alphas (a `try/*` branch, deleted after each try, takes no runner). It shares the branch's `publish` concurrency group, so it waits for one still running,
which then finds the branch gone, or publishes what the cleanup then deletes. As for the betas, a run
**deletes at most thirty, two seconds apart**. **A sweep finishes what is left** (more than thirty, or a run
that failed half-way), every six hours and by hand, with the same cap: it deletes the alphas whose
slug is no living branch's, and nothing when GitHub does not say which branches live. A branch
whose name has no alpha (`feat/a_b`) deletes none when it goes: its slug may be another's.

Flottille's own archive is x86_64 Linux only; its other targets (aarch64, macOS)
come later, and `flottille update` is refused on macOS until then. The hub's
are both Linux architectures ("The hub").

## The branches

| Branch | What it is |
|---|---|
| `main` | the latest stable released |
| `stable/X.Y` | the fix line of a released `X.Y` (see "Stable lines") |
| `dev` | the next version, `X.Y.0-beta.N` (its minor set by `Release-As`) |
| `next/X.Y` | the version after `dev`'s, started early (see "The next version") |
| `feat/<n>-<topic>`, `fix/<n>-<topic>` | a ticket, from the branch its pull request targets; no push run of its own: its pull request's run judges it, and publishes its alphas when it holds the label `alpha` |

`dev`, `stable/*` and `next/*` take pull requests only, merged by squash (but the merges forward
into `next/*`, below): the `pre-commit` hook refuses a commit on them.

## Stable lines

- **`stable/X.Y` is made from the tag `vX.Y.0` (or the latest `vX.Y.*`) only when a fix must
  reach a released `X.Y`**, and the first line is made from a release whose commit holds this
  `ci.yml` (the one that publishes a line's pushes and its release tag): a line runs its own
  commit's `ci.yml`, and an older one publishes a line's push as an alpha and builds no tag. Only the latest stable line is kept: it ends (is deleted) when
  `X.(Y+1).0` is released, and its users move up with `flottille update`. The machinery counts
  several lines at once right; the policy is what keeps one.
- **It receives only backports of fixes already merged into `dev`**: nothing reaches a line that
  is not in `dev`. Its versions and its release: "The version" and "Releasing" above. Its
  changelog lists the line's commits since its previous tag.
- **A backport by label.** A pull request into `dev` labelled `backport X.Y`, once merged, is
  brought by `.github/workflows/backport.yml`, started by the push of its squash to `dev` (as
  `forward.yml` is), which finds the pull request of that commit and reads its labels; a label
  added after the merge is brought by starting it by hand, `gh workflow run backport.yml -f
  pr=<number>` (or its "Run workflow" button on the Actions page). It does not use
  `pull_request_target`: GitHub blocks that trigger in a public repository unless an Actions
  policy allows it, and every run ended in `startup_failure` since 2 December 2026. It makes the
  cherry-pick of its squash (`-x`: its message ends with where it was picked from) on `backport/<pr>-X.Y`, a
  branch from `stable/X.Y`, and a pull request into the line, titled as the one it brings, merged
  by squash with the same CI. When the pick does not apply, a comment on the pull request merged
  says so, and nothing is opened. Run again after a failure, it finishes what was left: a branch
  made whose pull request was not is given it (and its `ci.yml`), and the work branch
  `backport-work/<pr>-X.Y` of a run cut short is deleted first (a failure in the pick deletes it
  too). It reads the pull request's `merge_commit_sha` as its squash: `dev` stays squash-only, a
  merge commit there would be brought as one. The job holds a token that writes the repository and runs no
  code of any branch: no checkout, no git, the cherry-pick made through GitHub's API (a commit with
  the line's files on the squash's parent, the squash merged into it, the files that gives put on
  the line's tip). A pull request opened with the workflow's token starts no run of its own, so the
  workflow starts `ci.yml` on the branch (`workflow_dispatch`), whose `verify` is the check of the
  pull request's head.
- **A backport by hand**, when the pick does not apply: `git switch -c backport/<pr>-X.Y
  origin/stable/X.Y`, `git cherry-pick -x <squash>`, the conflicts solved, pushed, and a pull
  request into `stable/X.Y`.

## The next version

- **`next/X.Y` is made from `dev` only when the maintainer starts the version after `dev`'s
  early.** It receives the pull requests aimed at that version (squash, the same CI) **and every
  commit of `dev`**, merged forward by `.github/workflows/forward.yml` after each push to `dev`:
  a merge commit `dev → next/X.Y` (`chore(repo): merge dev into next/X.Y`), never a squash, made
  through GitHub's API (no checkout, no code of any branch), then `ci.yml` started on `next/X.Y`.
- **When `dev` does not merge**, the workflow makes the branch `forward/<dev's commit, 12
  characters>-X.Y` at `dev`'s commit and a pull request from it into `next/X.Y`, and says so in its
  run. The conflict is left to resolve there: on that branch, the merge of `dev`'s commit made with
  `next/X.Y` as its first parent (`git switch -C forward/… origin/next/X.Y`, `git merge <dev's
  commit>`, the conflicts solved, `git push origin HEAD:forward/…`, a push forward since the branch
  is at `dev`'s commit), then the pull request merged with a merge commit, never a squash.
  **While a pull request from a `forward/*` branch into `next/X.Y` is open**, a later push to
  `dev` merges nothing and opens nothing (`dev`'s later commits hold the conflict too): its run
  says so and waits for that merge; the push to `dev` after it brings them. Run again after a
  failure, a branch made whose pull request was not is given it.
- **A migration of the store made on `next/X.Y` is a named one** (`NAMED_MIGRATIONS` in
  `crates/flottille-core/src/store.rs`), never a numbered one of `MIGRATIONS`: `dev`'s are
  numbered and merged forward, so a number taken on `next/X.Y` would be the one of `dev`'s next
  migration, which a store of a next build would then skip. A named migration is applied at every
  open after the numbered ones, once (the store keeps its name), whatever comes before it; it
  stays named when `next/X.Y` merges into `dev`. A test holds it
  (`a_next_versions_migration_holds_when_dev_adds_one_after_it`).
- **The `Release` workflow never releases a commit of `next/*`.**
- **When `dev`'s version is released**, `next/X.Y` is merged into `dev` once and deleted, and
  `dev` becomes that version:
  1. release `dev` (`vX.(Y-1).0`, say), as always;
  2. open the pull request `next/X.Y → dev`; its squash's body ends with `Release-As: X.Y.0`, so
     `dev`'s betas are `X.Y.0-beta.N` from it on;
  3. once merged, delete `next/X.Y` (and any `forward/*-X.Y` left).

## GitHub settings

The workflows cannot set these; the maintainer does, once, in the repository's settings (rulesets,
as applied today):

- **`main`**: force-push and deletion blocked. It moves forward by `Release` alone
  (see "Releasing"), never by a pull request.
- **`stable/*`**: pull requests required (with `verify`, `commit-messages` and `shape`), squash
  only, no force-push, no deletion (a line ends by being deleted by the maintainer).
- **`next/*`**: force-push and deletion blocked, **and nothing else**. Pull requests are not
  required there: `forward.yml` merges `dev` into it through the API, and requiring pull
  requests with a bypass for GitHub Actions would let every workflow holding `contents: write`
  write `next/*`. Its pull requests are reviewed as any other, by the maintainer; the forward
  ones are merged with a merge commit, the others by squash.
- **`dev`**: pull requests required (with `verify`, `commit-messages` and `shape`), squash only,
  no force-push, no deletion.
- **Tags `v*`, but the pre-releases'**: a ruleset on `refs/tags/v*`, excluding
  `refs/tags/v*-alpha.*`, `refs/tags/v*-beta.*`, `refs/tags/v*-next.*` and `refs/tags/v*-rc.*`, that
  lets nobody update or delete them. The exclusions are the tags the workflows delete:
  `alpha-cleanup.yml` deletes a branch's alphas, and `beta-cleanup.yml` the old betas, next builds
  and release candidates of a version (a stable release stays protected). **Creating a tag is not restricted**: a personal repository cannot
  give GitHub Actions a bypass, and the CI creates the betas' tags (and `Release` the lines').
- **Bypass**: the repository's admin (the maintainer) only.
- **Labels** `backport X.Y`, one per line kept, and `alpha` ("What CI publishes").

## Installing

```
curl -fsSL https://raw.githubusercontent.com/KristenJestin/flottille/main/install.sh | sh
curl -fsSL https://raw.githubusercontent.com/KristenJestin/flottille/dev/install.sh | sh -s -- --channel beta
curl -fsSL https://raw.githubusercontent.com/KristenJestin/flottille/dev/install.sh | sh -s -- --channel next
curl -fsSL https://raw.githubusercontent.com/KristenJestin/flottille/dev/install.sh | sh -s -- --channel alpha --branch feat/46-packages
```

`main` has an `install.sh` once the first stable release is out; until then take `dev`'s, or the
one each release's notes name, of its own commit. A branch has an alpha to install only once its
pull request held the label `alpha` ("What CI publishes").

`install.sh` needs `curl`, `tar`, `sha256sum` and GNU `sort`, and no root. Its body is one
function called on its last line, so a download cut short runs nothing. It reads the channel's
release from GitHub's API (stable: the latest release; beta: the `-beta.` pre-release published
last, not the highest version (below), or the latest release when its version is above that beta's;
next: the `-next.` pre-release published last of the highest next line still open (above), the
pages read until one holds a next build;
alpha: the **highest version** among the branch's alphas,
`*-alpha.<slug>.<n>` of the 100 newest releases, the slug whole so that `feat-a` never takes
`feat-a-b`'s), downloads
its archive and sum, checks the sum (a wrong one installs nothing),
and puts `flottille` in `~/.local/bin`, written beside it then renamed over it, with `flot` a link
to it, and the launcher entry and the icon in the data folder (below). It refuses while Flottille's daemon runs, as `flottille update` does, and says to stop it
first: it tells by the lock the daemon holds beside its socket (with `flock`, or by the socket
alone where `flock` is missing), without starting or speaking to one. It asks again once the
archive is downloaded, holding that lock over the rename (with `flock`): a daemon started
meanwhile (an open window does, a moment after `daemon stop`) leaves the binary as it was, and
`install.sh` says to close the window, stop it and install again. A release that is not there and a network or GitHub failure are said apart. When the new
binary does not answer `--version` (a system library missing), it is installed all the same and
that is said. It says when `~/.local/bin` is not on `PATH`.

## The launcher entry

On Linux, Flottille is in the desktop's application launcher with its icon, without root, in the
user's XDG data folder (`$XDG_DATA_HOME`, `~/.local/share` by default):

- `applications/flottille.desktop`: it runs `flottille window` by the installed binary's full
  path (so it works when the launcher's `PATH` lacks `~/.local/bin`; a path with a space is
  quoted), with `Terminal=false`, the category `Development` and `StartupWMClass=flottille`, the
  window's app id, which is how the desktop finds the entry's icon for the window.
- `icons/hicolor/scalable/apps/flottille.svg`, and `apps/flottille.png` at 16, 24, 32, 48, 128 and
  256 px; under 32 px it is a drawing of its own, a larger boat with no sea.

The window also sets the 256 px PNG as its own icon, which GPUI uses on X11; Wayland takes the icon
from the entry its app id names.

The package holds them under `share/`, from `packaging/linux/`. **The PNGs are committed**, not
rendered by CI: the archive then needs no renderer, and the same files give the same archive.
They are the brand's (`assets/brand/`): `tools/brand.sh` renders them (`rsvg-convert`) and
`tools/icons.sh` copies them here when the brand's icon changes. The entry
of the package says `Exec=flottille window`; `install.sh` and `flottille update` write it with the
binary's real path (symbolic links resolved, so that the two write the same line whatever the way
the home is reached). **Refusing some characters is Flottille's choice**: the format allows a
`"`, a backtick, `$`, `\` or `%` in an `Exec` line, escaped, but Flottille writes none of them
(nor a newline) rather than escape: a path that holds one gets no entry, and the install or the
update goes on and says so. When the launcher's files cannot be written (a data folder that is
read-only, a full disk), the install and the update still succeed, since the binary is in place,
and say that the entry was not written. After writing an icon, the `icons/hicolor` folder is
dated now, so that a desktop's cache of the icon theme, stale once the folder is newer than it, is
read again.

**The entry and the icons are Flottille's.** `flottille update` rewrites them from the package, so
a local edit of the entry (a changed `Exec`, an added key) is lost at the next update that finds
it different; to start Flottille another way, make your own entry under another name.

`flottille update` writes both again when they differ from the new package's, and points the
entry's `Exec` at the binary it runs from, so a binary that moved is followed; a build that has
none yet gets them. Nothing is rewritten that is already right. A package older than the entry
holds no `share/`: nothing is written, nothing is removed. When there is nothing to update, the
entry's path is still fixed if it is wrong.

Nothing removes Flottille's installed files today (there is no uninstall), so nothing removes the
entry and the icons: to remove Flottille by hand, delete `flottille` and `flot` from
`~/.local/bin`, `applications/flottille.desktop` and the `flottille.*` icons from the data folder.

## Updating

`flottille update [--channel stable|beta|alpha|next] [--branch <name>] [--version <X.Y.Z[-pre]>]
[--force]` replaces the binary it runs from with the channel's latest build (the most recently
published, see "Installing"; an alpha's, the highest version of its branch; **the beta channel's
is the highest version of its latest beta and the latest stable**; the next channel's, the
latest of the highest next line still open): by default the channel last chosen with `--channel` (and, for alpha,
its branch), else the one it was built on (a `local` build takes stable) and the branch it was
built from. A build of a line stays on it: an `rc` build takes the next rc of its line, then that
line's stable release, and later its next fix's rc; a `next` build takes the next `-next.N` of
its line, then dev's betas from that version on once the line is merged into dev (a beta of
the line is not "older" than its last next, though it sorts below it); a build of a line reads the releases page by
page, 100 at a time, until the page of its own version (at most ten pages), as dev's betas fill the first ones. `--channel` (stable, beta,
alpha or next) leaves the line, and is remembered as ever (a next build that chose next follows
the highest next line still open, and dev's betas once its line is merged and none is open); `--branch` goes with `--channel alpha` only. It reads the releases as `install.sh` does, with the user's own `curl`
spawned without a shell, checks the archive's SHA-256 sum (a wrong one replaces nothing), unpacks
it with `tar` in a folder beside the binary and renames the new binary over the old one: the file
is the old one or the new one, never half of one.

- **It refuses while the daemon runs**, and says to stop it first with `flottille daemon stop`
  (its agents stop with it). A daemon left running would go on from a file that is gone, and
  could not start an agent's process, which is this binary too. **It asks again once downloaded**,
  holding the daemon's lock over the rename so that none starts in between: an open window starts
  Flottille again a moment after `daemon stop`. When a daemon holds the lock then (one started
  meanwhile, or one still stopping), the build is **staged** instead (below), and the command says
  so; a build that is not newer (`--force`) cannot be staged: nothing is replaced, and it says to
  close the window, stop the daemon and update again. A client that starts a daemon
  later from a binary replaced while it ran (the window left open) starts it from the new file
  at that path, not from the deleted one.
- **The channel is remembered.** `--channel` (with its branch for an alpha) is kept once the
  update succeeds, in `$XDG_STATE_HOME/flottille/update-channel.json`: it is Flottille's own
  memory, not a setting, so it is not in the configuration. A plain `flottille update` stays on it,
  so `--channel alpha --branch feat/specs` then `--channel beta` goes there and back. `install.sh`
  does not write it: after installing another channel by hand, say `--channel` once. A choice
  remembered wins over the build's line, and `--channel` offers no rc: to follow an rc's line
  again, delete `$XDG_STATE_HOME/flottille/update-channel.json` (`~/.local/state/flottille/`
  when `XDG_STATE_HOME` is not set).
- **Leaving next** for stable or beta installs that channel's latest only when it is newer than
  this build, as for any channel: an older one is refused without `--force`, which says that the
  store is not migrated down. The window says it on the Update row (below).
- **The beta channel never lags behind stable.** It takes the highest version, by version (as the
  comparison below does), of its latest beta and the latest stable release: `0.4.4` is above
  `0.4.4-beta.36`, so a beta machine takes `0.4.4` once it is out, and a later `0.4.5-beta.1`,
  above it, takes it back to the betas by itself. The user chose beta to get things sooner, never
  later than stable. **The machine stays on the beta channel**: the channel remembered is the
  user's choice, the version is only what it gives; "What's new" says the stable's notes when the
  stable is taken. A stable below the running version is never offered (it is said as the latest
  of the channel, see below), as for any channel. The window's Check now and the daemon's
  automatic check say the same, as they read the channel through the same code; the alpha
  channel is unchanged.
- **`--version <X.Y.Z[-pre]>` installs that release exactly**, of any channel, as `install.sh
  --version` does, and goes without `--channel` and `--branch`. A version that does not exist is
  refused with the nearest published ones, and nothing is downloaded. It does not touch the
  channel remembered.
- **The same version is not installed again**: it says so and replaces nothing. **An older one
  is refused**, whether it is the latest of the channel (a numbering change left it below this
  build) or the version asked for. `--force` installs either, and says that **the store is not
  migrated down**: a store a newer build migrated is refused by an older one ("made by a newer
  Flottille"). No release says the schema of its build, so Flottille cannot tell before installing
  that the store would be refused: `--force` is the one guard.

### From the window, applied at the next start

- **The daemon checks** the channel a plain `flottille update` would take (the same rules: its
  line, the channel remembered, an alpha's branch), at its start and every 6 hours, with the
  user's `curl` spawned without a shell, by the code of `flottille update`. That `curl` reads no
  `curlrc` (`-q`, its first argument: a `proxy`, `resolve` or `insecure` there would serve another
  build with a matching sum) and follows only `https`, redirections included (but for the tests'
  server, `FLOTTILLE_RELEASES`). A failure (offline,
  GitHub) is said once in the update's place, never a toast each time. **The check can be turned
  off**: `check = "never"` in `updates.toml` of Flottille's configuration folder
  (`$XDG_CONFIG_HOME/flottille/updates.toml`), or **Updates: Never** in Settings, General,
  Version; `check = "automatically"` (**Check only**), or no file, is the default. With never, the
  daemon makes no request at all, at its start or later; **Check now** checks once. A file that
  cannot be read (not TOML, or another value) means never too, and the section says why. With
  Check only, **nothing is downloaded or applied without the user's click** (Download, Restart to
  update).
- **Install when idle** (`check = "install"`, the third choice of the Updates row, or `flottille
  update --auto install`): the daemon downloads each new build of the channel as soon as it sees it
  (the same download and sum check as Download, every rule of the check kept: the channel, never a
  downgrade, a link at the staging name refused), then restarts to apply it once Flottille is
  **idle**: no agent's turn running; no run going, an agent's or a task the user ran, a task that
  keeps running (`serve`) included (a run is never cut by an update: a stop marks it interrupted,
  and nothing starts it again); no review starting or running, between its passes included; no setup
  step or workspace being made; no download; and no window in the middle of a dialog: a window holds
  the update back while any of its dialogs is open, whichever page draws it (a new task, a
  workspace, a service, an edit of Settings, a confirmation: `update.hold`, on a connection
  of its own to its machine's daemon, taken again when that connection is lost, let go when the last
  dialog closes or the window is gone), as the window starts again with that machine's new build,
  whichever machine it shows. Settings and a project's settings, open as modals, do not hold it
  themselves: every edit in them is a dialog of its own, which holds, and Settings left open would
  hold the update for ever. What's new does not hold it either: it holds no input, and it is opened
  from the update's own button, so that left open it would hold back the install it describes. A
  dialog whose page goes while it is open (a project removed, its machine gone) lets go of the hold
  with its page. An edit dialog left open in Settings when Settings closes by another way than its
  own (a page opened from a notification) still holds until Settings opens again and the dialog is
  closed: Settings keeps what it holds while it is closed. A service of the machine
  (`docs/projects.md`, "Services") does not hold it back: it stops with the daemon, as at any stop,
  and is started again on demand. A session waiting for its user with its process kept does not hold
  it back either: it is resumed after the restart as after any restart, its conversation kept.
  Choosing Check only or Never while the restart waits cancels it (the user's own **Restart when
  idle** stays). While it waits, the update's button has the hollow dot and says `0.4.5-beta.7 will
  be installed when idle`, as its popover's state line and the Update row do; after the restart the
  window says `Updated to 0.4.5-beta.7` in a toast, and What's new is where it always is. A download
  that fails waits for the next check.
- **The window says it**: the update's button, beside the window's name at the head of the list, there only while something is to say: a build waits, downloads or is ready, the restart waits for Flottille to be idle, a check failed, or what is new was not opened (a dot on its corner, a ring while it downloads; its tooltip says the state, `Ready: restart to update` for a build ready). Its popover has the state's line (`0.4.0-beta.124 is available`, then `Downloading…`, then `Ready: applied at the next start`, `Could not check for an update`) and the action of the state (`docs/design.md` §10). The button stays while the daemon checks again after a failure, and a failed check is never a toast. Settings, General, **Version** has the rest: this build's version, channel and commit, the
  channel checked, the state of the update and its actions. **The channel is a choice there**,
  Stable, Beta or Next, in the segmented control of the Channel row, with the line **Next is the
  version after the stable one, built on every change** under it: choosing one remembers it, as
  `--channel` does, and checks for an update at once, the result fading in on the Update row (it
  acts at once, as the page's other choices do; what it finds is downloaded and applied as any
  update, Restart to update asking in the one dialog). Going from beta or next back to stable (or
  from next to beta) with the installed build newer than that channel's latest changes nothing:
  the Update row says **This build is newer than stable X: it stays until a newer one is out, as
  the store is not migrated down**, and a build above this one is offered as any update. A next
  build that chose no channel shows Next, following its line. **An alpha stays in the command line**
  (`--channel alpha --branch <name>`, for trying a pull request): a binary on one shows
  `alpha · <branch>` (an rc, its channel) and **Use Stable**, **Use Beta** and **Use Next**, which
  forget the branch. While it downloads, the Update row
  shows a progress bar (the share received, `69.7 MB of 93.1 MB` beside it, an indeterminate
  stripe when the server does not say the size) and **Cancel** (`update.cancel`: the download
  stops and nothing is staged; it is no failure); done, the bar fills and folds away.
- **Download** (or `flottille update --stage`): the daemon downloads the archive and its sum,
  checks the sum (a wrong one stages nothing), and unpacks it, from the bytes it checked, in a
  folder of its own beside the binary (`.flottille-update-<pid>-<n>`, which no agent may write),
  then moves it beside the installed binary under
  `<binary>.next/` (`flottille.next/`): the binary, the package's `share/` (the launcher entry and
  the icons) and `staged.json`, which says the version, the SHA-256 sum of the binary (written
  again from the archive checked, so the sum is of the archive's binary), the channel
  and `notes`, the release notes of every release of the staged one's kind after this build up to
  it (`[{"version", "published_at", "body"}]`, oldest first). A link at the staging name is
  refused and left as it is; only a build newer than this one is staged. Nothing running is
  touched: the section says **Ready: applied at the next start**.
- **Applied at the next start**: the daemon, before anything else and holding its lock (so no
  other daemon runs from the binary), finds the staging; when it is a folder of the user's with a
  manifest, a binary that is a file (not a link) whose sum is the manifest's, and a version newer
  than its own, it renames the binary over itself, writes the launcher entry as `flottille update`
  does, keeps what it applied in `$XDG_STATE_HOME/flottille/updated.json` (the manifest, with
  `from`, the version it replaced) and starts again from the new file. Anything else at the
  staging name is removed (a link, never what it names) and said in the section.
  A daemon that takes its lock while running from a file an update has since replaced (a client
  started it from the old file while a restart applied the build) starts again from the file at
  its path rather than serve the old version. The window started from the old file starts again from the new one once it sees the daemon's build differ
  from its own, on the page it showed; a window whose binary was not replaced goes on as it is.
- **Restart to update** (it takes the place of Download once the build is ready) asks first, always:
  the one confirmation dialog offers **Restart now** and **Restart when idle**, and nothing is
  applied before one of them is chosen, even with no session running. Restart now: the daemon
  stops, starts again from its binary (which applies the build) and the window comes back on its
  page. When a session's agent has a process (working, or waiting with its process kept), the
  dialog says which sessions stop, as the daemon lists them (`update.show`'s `stops`) (they are
  resumed as after any daemon restart). Restart when idle: the daemon restarts itself once idle (as
  Install when idle reads it), this once, at once when nothing runs; `flottille update --when-idle`
  stages and asks the same.
- **From another machine** (`flottille --machine server update`): the same download, check and
  Restart when idle, asked of that machine by a `runner` of the user's (`docs/remote.md`, "The
  version").
  A newer build installed at the daemon's path while it ran is offered the same way (Restart to
  update, never a Download it would refuse). A restart that cannot start the daemon again leaves
  why, which the next daemon says in the section.
- `install.sh` and `flottille update` stay as they are; `flottille update` while a build is
  staged installs the channel's latest and removes the staged one.

### What's new

After an update, what the user can do now, since the version last run, is a dialog of the window
over the page it is asked from, never one that opens by itself: a dialog that opens at start is a
nuisance. It says it in the user's words, not the developers': the squash subjects of the pull
requests, grouped by scope, were unreadable to the one it is for.

- **The note** is a line of a pull request's description, at the start of its line:
  `Note: <one sentence, capitalised, what the user can do now>` (`Note: Drive another machine from
  the window, each action signed.`). A fix says what no longer goes wrong (`Note: A device can be
  removed while the hub is slow.`). It is short, concrete, with no crate, scope, protocol or pull
  request number in it. A pull request with no `Note:` line (ci, refactor, test, docs, chore, or
  invisible) is not in What's new; its subject stays in the raw list. AGENTS.md and the pull request
  template say it, and the `shape` check warns (never fails) when a `feat` or `fix` touching the
  product (`crates/` but the fakes and tests, `apps/`) has none (`.github/scripts/pr-note.sh`).
- **The body of a release** is built by `tools/changelog.sh` from the notes, read from the merged
  `feat`, `fix` and `perf` pull requests through the API (`gh api`, by the number their squash
  kept). A description can be edited after the merge, and a release's body cannot: only a note
  written by a pull request whose author is the repository's OWNER, a MEMBER or a COLLABORATOR
  (`author_association`) is read, any other pull request has no note (its subject stays in the raw
  list); and one that cannot be read makes the script fail, so the build fails instead of
  publishing a release without its notes. The groups are: `### Remote` (scopes `link`,
  `hub`, `mobile`, `android`, and a change that speaks of remote), `### Window` (`gui`),
  `### Agents` (`agents`, `acp`, `sessions`), `### Tools` (`tools`, `mcp`, `gate`), `### Projects`
  (`workspace`, `git`, `store`), `### Other`, each line `- <the note> (#123)`, oldest first, then
  `### Fixed` for every `fix`, and, after, `### All changes` with the raw list of subjects grouped
  by type (`#### Features`, `- **scope**: text (#123)`). A version's **Highlights** (3 to 5 lines,
  `### Highlights` then `- a line`, at the top) are written by hand into the body of its release,
  none for a beta. A body made before the notes (`### Features`, then the subjects) is still
  read: each subject is a note of Other, with a capital and no scope.

- **The version last run is kept**, in `$XDG_STATE_HOME/flottille/whats-new.json` (Flottille's
  own memory, like the update channel; `~/.local/state/flottille/` without `XDG_STATE_HOME`): the
  daemon, at each start, notes that this build is the one that runs and which ran before it, the
  changes since it (the release notes of every version between, oldest first), and whether What's
  new was opened. A start of the same version changes nothing; a build older than the one that ran
  (`--force`) or the first start with no memory shows nothing new. A jump over several versions
  without opening What's new counts from the first of them: it shows the changes once, not
  beta by beta.
- **The notes come from the release bodies** (`tools/changelog.sh`, above), of every release of the channel's kind between the two versions, as the update
  of the window reads them (`notes`: the staged build keeps them in `staged.json`, `updated.json`
  once applied, and the daemon's next start takes them from there, so What's new needs no network
  at start). A build installed by `install.sh` or `flottille update` has none: the daemon reads
  them once, at its first start, with the update's own `curl` (no `curlrc`, `https` only), and
  keeps them. With the check for updates off the daemon makes no request, and What's new says the
  notes were not read, with **Check again** (also for a read that failed: offline, GitHub); a
  user's `flottille changes --since` reads them whatever the setting.
- **The mark**: at the first start of a newer version, the update's button says
  it with an ink dot (`What's new in 0.4: since 0.4.0-beta.103`), and its popover has a row
  **What's new in 0.4 · since 0.4.0-beta.103** with a dot. The button unfolds and fades in, folds
  away and fades out, and is the only thing that happens: What's new opens when the row is clicked,
  and opening it records it for good (the dots and, with no update waiting, the button go).
  While it is unread, the row ends with a quiet **Dismiss** (an icon button, its tooltip saying
  it), which records it as opening it does without opening it, and with no confirmation: the page
  is still there. The row's dot and Dismiss fold away sideways and fade, the popover staying open.
  Nothing opens it by itself.
- **The dialog** is the kit's modal over the page it is asked from (#1575), 640 px wide, as tall
  as the notes up to the window less the modal's margin, no footer: its title **What's new in
  0.4**, under it, small, one line **since 0.4.0-beta.103 · this build 0.4.0-beta.106 · beta ·
  <commit>**, a close button; its body scrolls under them: when the release has them, its
  **Highlights**, then one section per area (Remote, Window, Agents, Tools,
  Projects, Other, the fixes last as **Fixed**), each a heading with its count and its notes as the
  rows of the kit's list: the sentence, the pull request's number as a quiet link at the end,
  opened by the system's handler. A note that several betas say is said once. At the foot, **All
  changes**, a fold closed by default, holds the raw list of subjects, by type and scope. The
  sections enter one after another, the fold opens and closes, hover and press fade; the scrim
  fades and the dialog fades and rises, the other way when it closes. Escape, a click outside and
  the close button close it, the focus going back to what had it, and the user is on the page
  they were on: it is no page and no place of the history. It opens from that button's popover,
  from Settings, General, Version (stacked over Settings), from the quick switcher's action
  **What's new** and from the link `whats-new` (the place a window names to open first).
- **Found again**: Settings, General, Version has a **What's new** line, **Since 0.4.0-beta.103**,
  for the last update's, as long as there is one.
- `flottille changes [--since <version>]` prints the same areas (`docs/cli.md`), and the daemon
  answers `whatsnew.show` (`docs/protocol.md`).

Defaults taken, to confirm: the dialog keeps the kit's margin around it (24 px each side, not 32) and its close
button's tooltip (`Close (Esc)`); the notes are the first page of the releases (the 100 latest), as the update's; a
failure to read them is not retried by itself, only by **Check again** or the next start; the
Highlights are written by hand into the release's body on GitHub, not in the release pull request
(the script has no place to read them from there); only `feat`, `fix` and `perf` pull requests are
asked for a note.

## For tests

`FLOTTILLE_RELEASES` names another base of the releases' API than
`https://api.github.com/repos/KristenJestin/flottille`, for `install.sh` and `flottille update`
alike: the tests serve a fake one on `127.0.0.1` (`crates/flottille/tests/release.rs`). The tests'
daemons never check for an update on their own: the harness writes `check = "never"` in their
`updates.toml`, and a test of the check removes it. And no test reaches GitHub: the harness gives
every command a `FLOTTILLE_RELEASES` where nothing listens, which a test of the update replaces
with its own server (a test that calls every method, `update.download` included, would otherwise
download the latest release beside the test binary).

## What only a real push proves

The tests run the version and changelog scripts on throwaway repositories, the releases made by
squash and the fast-forward ones after them included, run the `Release` workflow's script and
`ci.yml`'s version step against a throwaway repository (a `gh` standing for GitHub's API), build
the archive from a binary, and run `install.sh` and `flottille update` against a local server in
a throwaway home. What they cannot run is the workflows themselves on GitHub. The pull request of a feature branch with the label `alpha` proves the alpha's: `build` on Ubuntu 22.04,
`publish` with the job's token, from a `pull_request` run, a second push publishing the next alpha beside the first,
GitHub's API answering as the scripts read it. Deleting the branch proves its cleanup. The first merge into `dev` proves the
beta's, and the first `Release` run the move of `main` with the workflow's token, the pull
request shown merged, `ci.yml` started on `main` by it, the stable tag on the commit released and
the release marked latest. The first stable line proves the rest of it: its first push an rc,
its first `Release` run the annotated tag made through the API and `ci.yml` started on the tag,
`verified-on-dev` finding the line's run, the release marked latest above the latest; the first label
`backport X.Y` the workflow on the squash's push, the cherry-pick through the API, its pull
request and the `ci.yml` it starts taken as that pull request's check; the first `next/X.Y` the
merges forward through the API and the `ci.yml` they start.
