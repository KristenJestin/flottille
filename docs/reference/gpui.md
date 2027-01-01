# Reference: GPUI Fast and gpui-kit, what was learned

Lessons from two earlier Rust desktop apps on the same stack (a music player and a video client),
measured on a 16-core Linux machine with a 165 Hz screen. Keep them; they cost a lot to learn.

## The stack

- **gpui-kit** (crates.io, `=1.1.0`, by Longbridge): components (lists, tables, inputs, icons
  Lucide, dialogs) on top of GPUI, Zed's GPU UI engine.
- **GPUI Fast** (`gpui-fast`, 0.1.24 in `Cargo.lock`, by Longbridge): a fork of GPUI in retained
  mode, which redraws only the views that changed. The kit (below) always builds gpui-kit's
  `gpui-fast` feature (no `[patch]` needed): the window has no plain-GPUI build. gpui-kit,
  `gpui-base` and `gpui-fast` move together, the kit first, then here: a version of `gpui-fast`
  alone may break `gpui-base`, and gpui-kit says which one it is made for. They need Rust 1.100.
  `GPUI_VIEW_RETENTION=0` turns retention off to compare or to rule out a stale display.
- **The kit** ([`gpui-design-system`](https://github.com/KristenJestin/gpui-design-system)): the
  components, tokens and motion of the window, shared with other GPUI applications. It is a git
  dependency of `flottille-window` (and of `flottille`'s window tests) pinned to one of its tags,
  never a path: Flottille holds no component of its own beside the window's few (`state.rs`,
  `steps.rs`, `tree.rs`) and the two that are Flottille's alone: the bot's face (`face/`, its
  expressions on the prototype's own curves and the window's clock, its head and colour
  changes on the kit's motion; `AGENTS.md`, "The components live in the kit"), and the boat on the
  water of the page with no bot (`sea.rs`, on the prototype's own springs and the window's clock,
  settled 8.5 s after the last thing that woke it). **Adding or changing a component** is a pull request in the kit, with
  its scenarios in the kit's `tests/` and its rules (its `AGENTS.md`); each push of its branch
  publishes an alpha tag (`vX.Y.Z-alpha.<branch>.N`), its merge into the kit's `main` a beta
  (`vX.Y.Z-beta.N`). Flottille then bumps the `tag` of `gpui-design-system` in both
  `Cargo.toml` files to that tag, in the pull request of the issue that needs it: one line each,
  and `Cargo.lock`. An alpha tag may be pinned while both pull requests are open, never on `dev`:
  the kit deletes a branch's alphas once it is merged, so `dev` pins a beta or a stable only. A screen that needs a component the kit lacks waits for it, never draws its
  own, unless the component is Flottille's alone (the face and the sea, above).
- Results: at rest about 4 draws per second and under 1% of a core; lists of 7,200 rows and grids
  of 720 covers scroll with no frame over the 6 ms budget; animations at full refresh rate.
- Build cost: a release build from scratch takes 8 to 14 minutes at `nice -n 19` with 6 jobs and
  up to 1 GB of memory for GPUI alone; incremental builds take about 5 s. Binary about 55 MB
  (embed only the icons used: `gpui_kit::assets::icon_assets!(Icons, [Play, …])`).
  The kit knows no app: its `Icons` serves the base set of `Icon`, and an app's assets may answer
  the same names with its own drawings. Flottille's do (`crates/flottille-window/src/glyphs.rs`,
  `Assets`), and serve nothing else: **a closed list of 49 icons** in two tones, the second at 20 %,
  an SVG each in `crates/flottille-window/assets/icons/`, their licences beside them. Every file says
  its source and its licence on its first line. A name of the kit that is no file of the list is
  answered by one, turned at most (`ANSWERS`: a chevron that points down is the one that points right,
  turned), or has no drawing (`UNDRAWN`): the window then says it by its words, and uses neither
  stepper of the kit, which draw a minus. Another icon is `Icon::Lucide("name")`, of the list alone:
  **a new one is validated by the maintainer first**, then added with its file. A **state** is no
  icon but a mark, told by its shape (`assets/marks/`: `RUNS`, `RESTS`, `THEM`, and those of
  `state.rs`); a sign is never a character typed in its place, an arrow, a cross, a tick, a chevron.
  The phone draws the same files (`apps/android/…/ui/Icons.kt`). **[test]** `tests/icons.rs`,
  `window_rules.rs`, the phone's `IconsTest`.
  An app tells the kit its name, its themes and the desktops whose theme it follows at `init`
  (`Identity`); the window's is `flottille_window::identity(env)`: Flottille, its own theme
  (`flottille`) and Omarchy (the kit's default `omarchy` feature). The parts that know agents
  (the state marks, the setup step row, the tree's levels) are the window's own: `state.rs`,
  `steps.rs`, `tree.rs`. A scan in the kit (`tests/no_app_word.rs`) keeps it from naming any of
  them.
- CI (Ubuntu): `pkg-config libfontconfig-dev libfreetype-dev libxkbcommon-dev
  libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libxcb1-dev libvulkan-dev`; only fontconfig
  and freetype are linked at build time. Cache the build (`Swatinem/rust-cache`).

## Performance rules (measured)

- **One view per moving part.** Anything that changes often (an animation, a ticking clock, a
  blinking caret, a streaming message) lives in its own small view. Measured: a page with an
  animated card and ~120 cards in one view drew in 6.4 to 7.3 ms per frame with ~50 dropped
  frames; with the card and each row in their own views, 0.8 to 1.8 ms. A factor of 5 to 6.
- **Fast-changing state in its own entity**, read by one small view; in a shared model, every
  tick rebuilds everything that reads it.
- **A view created by `window.use_keyed_state` is observed by the view that rendered it**: its
  `cx.notify()` dirties its ancestors. For a ticking mark inside a large list, the host still
  redraws on each tick; keep tick rates low.
- **The cost of an animation is the number of frames it requests**, not what it draws. Prefer a
  timer at a few Hz in a separate view to a continuous `with_animation` loop (340 ms of drawing
  per second against 22).
- Never notify or write a global during prepaint or paint, nor on every frame.
- **What follows a row of a list is placed after the list is laid out**, in the same frame: a
  `canvas` beside the list, in the view that draws it, reads `ListState::bounds_for_item` in its
  prepaint and prepaints its child there (Quote, #2440). The bounds a row noted when it was
  painted are not enough: a list that only scrolls moves its rows without painting them again.
  A row out of sight is no longer drawn, and a text no longer drawn loses its selection, unless
  the list was given the row's focus handle (`splice_focusable`) and it holds the focus.
- **An animation that is not the work itself settles.** A running agent's spinner turns as long
  as it runs; a wait's pulse (`PULSE_SPAN`) is three cycles and ends on its still dot, and its
  ticker ends with it (#1036: two pulses ticking at 15 Hz drew a page with a request pending
  300 times in ten seconds).
- **A ticker runs only while its view is drawn.** A page the window keeps but no longer shows
  keeps its views alive, and a view notified while off screen still draws the window. Measured
  (#444): fourteen skeletons' pulses left ticking drew a settled session page 140 times a
  second. A ticker stops at the first tick that finds its view was not drawn since the last one
  (`Skeleton`'s pulse does).
- **What is out of sight in a long column is not built**: wrap each row in `in_sight`
  (`sight.rs`), as the sidebar's sessions and a project's workspaces are. A frame costs what the
  window holds, not what shows of it: GPUI Fast goes over every record kept (views, hit boxes, tab
  stops, reads) each time anything moves (#2426). A row built again remembers nothing: what it had
  must not enter as new (`InSight::returns`). A conversation is a list and already does so.
- **A text's selection scope is written only while a text is being selected** (`text_scope.rs`):
  `.text_selection_scope(..)` writes a global each time it is drawn, which every selectable text
  reads, so one text drawn in a scope has all of them built again on every frame.
- **What moves for long goes on the window's clock** (`clock.rs`, `clock::draw_at`), never on
  `request_animation_frame` nor a timer of its own. A frame costs the same whatever moved in it
  (GPUI Fast goes over the whole window's records, so more with a long conversation), and a frame
  asked at each refresh is 165 of them a second on a fast screen: a bot's face at rest took most
  of a core (#2426). The clock draws all that wait for a tick in one frame, thirty a second at
  most, fifteen without the focus; what is no longer drawn asks for no more. A motion that ends
  within `COVER` keeps the screen's rate.
- **What turns or fades for ever on its own is a timed transformation**
  (`svg().with_timed_transformation`, `state.rs`' spinner): GPUI Fast moves it in the frame it
  already has, with no view drawn again. One spinner on the clock drew the whole window thirty
  times a second for as long as an agent worked (#2479). It stands still in the picture GPUI Fast
  keeps of a page that scrolls (`fast/layers`): what holds one says `note_native_view_placement` in
  its prepaint, and the page is drawn as it is (`state.rs`, `kept_live`).
- **What comes many times a second waits for the tick too** (`clock::until_tick`): the pieces of a
  reply are taken together, in its one frame, never one frame each.
- An animation requested in the same view as a list makes the list lose its scroll layer: split
  them.
- A **text input** (`gpui_kit::component::input`) notifies its state on every caret blink: render
  it in its own view, keep its text in a separate entity updated on `Change`.
  A field's colours (ink, placeholder, selection, caret) are not drawn from the palette by the
  input: they are set on it. `gpui_design_system::follow_theme` sets them from `field_style` and
  again at each frame of a theme change; a field made with an `InputEditorStyle` of its own keeps
  the colours of the theme it was made in (a scan refuses it, in the window's sources and in the
  kit's).
- `uniform_list` calls its row closure for row 0 alone to measure, and only for missing rows
  later: side effects in the closure must ignore `0..1` and not count on being called again.
- A list that grows while it is looked at (a streaming conversation): keep the rows in an
  `Arc<[T]>` replaced on change, rows as their own views, and append without rebuilding the
  others.

## Motion in the window: the rule and its checklist

The rule (`AGENTS.md`, `docs/design.md` §10): **everything that moves is animated**, with the
durations and the easing of the kit's `src/motion.rs` (`HOVER` 140 ms, `PRESS` 90 ms,
`ENTER` 240 ms, `PANEL` 280 ms, a stagger of 70 ms for at most eight siblings, a rise of 6 px).
The kit has one helper for each thing that moves; a screen uses them and invents none.

| What moves | The helper |
|---|---|
| a button, a list row, a tree row, a menu item | the component itself (`Button`, `ListRow`, `TreeRow`, `MenuItem`): hover, press, selection fade |
| any other element that is clicked (a link, a card, a chip, a toggle) | `hoverable(element, paint)`: `paint(element, t)` gets the hover `t`, 0 to 1; it sets a background with `p.hover.opacity(t)`, an ink with `mix(from, to, t)`; `pressable(element, paint)` also gives how far it is pressed, over `PRESS` (a field that opens something) |
| the same element when it can also be the chosen one (a selected row, a taken chip) | `selectable(element, chosen, paint)`: `paint` also gets how far it is the chosen one; a choice among buttons is `Button::choice` |
| a state with no pointer: a focus ring, a highlight, a button enabled or not | `fade(id, on, duration, window, cx)` (`Button` fades its own enabled state) |
| a choice among a few words (Ask \| Auto) | `Segmented`: its highlight slides to the one clicked, the inks fade along it |
| words under the pointer on an element that is no button (a row's mark) | `tipped(element, text, height, window, cx)`: the button's anchored tooltip, `<id>-tooltip` |
| a one-line text cut with an ellipsis (a title, a row's line, a fact, a diff line) | `tipped_when_cut(element, text, window, cx)`: the same tooltip, shown only when the text really is wider than its frame (a probe shapes the whole text in the element's font and compares it with the width less its padding; the answer comes one frame late), `<id>-tooltip`; the element needs an id, `overflow_hidden` and `text_ellipsis`. `ListRow`, `TreeRow`, `CardHead`, `FlatRow`, `LabelledLine`, `StepRow`, `PageHeader` and `path_line` do it for their own texts |
| a chevron | `turning(id, open, window, cx)` |
| a page's blocks, a card, anything that shows once | `enter(id, index, element)` |
| a block that comes and goes while its view stays (an empty-list line, the fields a choice needs, a body that unfolds) | `presence(id, present, element).gap(..)`: build it on every frame, outside a `when`; `.gap` is the gap the parent flex puts between its children, which folds with the block, so the parent column must have that `.gap(..)` itself (rule 9); a space the block asks of itself alone is a `.pt(..)` inside it |
| a line that goes away with its text (an error, a refusal) | `presence_of(id, Option<line>, build)`: it still shows the last line while it folds |
| a line whose text changes while its view stays (the folder a setting results in) | `changing(id, text, build)`: it fades back in over `HOVER` when the text differs from the last frame's; build it on every frame |
| a chip whose label changes while it stays in the text (a picture renumbered when one before it is removed) | `TokenField::relabel(id, look, cx)`: no undo step and no `Change`, the caret stays, the chip's ink fades out and back in over `HOVER`; never re-insert the chip to rename it |
| a block whose height follows its content (a field that wraps its text and grows by a line) | `growing(id, element)`: it eases to the new height over `PANEL`, also when it shrinks; build it on every frame; `<id>` is the animated frame, so its bounds are the height drawn |
| the rows of a list that comes from elsewhere | `Listing::sync` on each render, each row drawn inside an `Item`: it unfolds when it arrives, folds away when it leaves (it stays drawn until then), slides when it moves |
| the agents a session launched, under its row in its Agents panel | each is tied to the row above by `tree_tie(row, &Tie, first_line, shown, cx)`, a thin line in `p.line` that comes down and turns right into the row (├ with a line going on below, └ for the last one, a line past it for each ancestor with a sibling below), drawn inside the row so it folds and fades with it; `<row>-tie` says `Branch` or `Last branch`. The Agents panel draws it with `tree_tie_at(.., &TieAt, cx)` from where its rows put their icon (`session.rs`, `mark_at`, `tied`): each level's line under the middle of its parent's icon, the turn ending against the left side of the child's drawn icon at its middle (the icon on the row's first line), a first child's line leaving from under its parent's drawn icon a row up (`TieAt::from`), in `p.line2`; `tree_through` carries the lines past a block between the rows (a review's findings) |
| how far a download or a transfer has come | `Progress::new(id, share)` (`indeterminate(id)` when the size is not known): the fill eases to each reading over `PANEL`, never back; shown and hidden in a `presence`, the bar filling before it folds away |
| a level that folds | `Fold` (a view) or `fold_frame` |
| a part that waits for a slow read, then shows it | `awaiting(id, pending, Skeleton, content)`: the skeleton fades out and the content in at the same place, the height easing from one to the other (to nothing when nothing came); build it on every frame |
| the sidebar's rows and the page, until the daemon first answered | `loading::sidebar()` in a `presence` (shown only while the sidebar has no row at all, from any machine; it folds away when the projects arrive, which rise in) and `loading::veil(..)` over the page (`fade`: the page under it is drawn at once, the skeleton fades out over `PANEL`); both stop when the link cannot reach the daemon, the head of the list then says it reconnects |
| a panel over the page (a menu, a drawer, a modal) | rises a little and fades in, fades out, and stays drawn until it has |

Never in a screen: `.hover(..)` or `.group_hover(..)` (they switch at once; `tests/the_rule.rs`
of the window crate refuses them), a state that changes by swapping one element for another with
nothing between (wrap what appears in `enter`, `presence` or an `Item`), a `Motion` kept by hand
when a helper above does it.

**The guard.** gpui-kit's test support (`test_support()`, `window.find(..)`) says an element's
role, label, bounds and focus, not which listeners it has: no test can walk a view and ask each
interactive element for its hover transition. What a test can hold is held: the instant hover
style is refused in every source of the window (`crates/flottille-window/tests/the_rule.rs`) and
of the kit (its `tests/instant_hovers.rs`), each helper has its own scenarios (the kit's
`tests/everything_moves.rs`: a hover fades and stops, a row arrives, goes and slides, a block
folds, reduced motion jumps, nothing is drawn once it arrived), and the rest is this checklist,
which each window pull request ticks in its description:

- [ ] every element that is clicked fades its hover (a component, `hoverable` or `selectable`);
- [ ] every state that changes (selected, chosen, focused, open, enabled) moves, not jumps;
- [ ] everything that appears, leaves or changes size is an `enter`, a `presence`, a `growing`,
      an `Item` or a `Fold`, and the gap around it goes with it;
- [ ] every list that gains, loses or reorders rows is a `Listing` of `Item`s;
- [ ] every new page, section or panel enters (staggered), and every overlay rises and fades;
- [ ] reduced motion jumps (the helpers do it; a `Motion` kept by hand must pass `reduce`);
- [ ] nothing is redrawn at rest: a scenario ends on `pending_frames == 0`, and a page the pull
      request touches is held by a scenario of `crates/flottille/tests/window_at_rest.rs`, which
      counts the frames drawn over ten seconds of the window's clock once the page settled
      (`window.layout_stats().frames`, none) and the animation frames asked (none);
- [ ] the pull request lists each element it animated, and a capture or a scenario shows one.

## Rules of the window

The window holds together because every screen follows the same rules and builds them from the
same components of the kit, which make the wrong thing hard to write. **[test]** marks a
rule a test holds: the components' scenarios are in the kit's `tests/rules.rs`, the scans
of the window's sources in `crates/flottille-window/tests/window_rules.rs` (each shown a sample of
the wrong code first).

1. **Buttons: four kinds, one size.** Primary (filled accent, at most one per view: Save, Create,
   Send, Allow), Secondary (filled a step over a card: a page's or a section's actions), Quiet (no
   border: Cancel, Deny, lesser actions), Danger (filled fail colour: only the action of a
   confirmation of something destructive). Every text button is 32 px high, on the interface step; an icon
   button is a 32 px square with a tooltip, anchored to it (below, centred, above when there is no
   room below, inside the window; never GPUI's `.tooltip(..)`, which opens under the pointer).
   **[test]** `Button` takes no size, and the kit's `tests/tooltips.rs` holds the
   tooltip. A page header holds at most two secondary buttons, on the title's line, and a "⋯" menu for the rest
   (**[test]** `PageHeader` refuses a third). A destructive action is never a visible button in a
   page or a row: it is a "Remove…" item of a "⋯" menu, last. A label never repeats a name the
   title already says.
   A "⋯" menu (`Menu`) is as wide as its longest label: an entry is one line, cut only when it
   could not fit the window; an entry has an icon of its own, or none where its words say it
   better (the menu refuses two entries with the same one; the destructive entry's is the bin), the
   labels start at one x, and an entry
   offers only what applies (a second, fainter line may say what it acts on, never wrapped).
   **[test]** the kit's `tests/menus.rs`.
   A row's menu (the sidebar's sessions, projects and group headings, the Agents panel's rows)
   has no button: nothing appears on a row under the pointer but its own fill. A right click
   opens it at the pointer, the Menu key or Shift+F10 on the focused row below the row
   (`Menu::context()` with `TreeRow::menu`, `ReorderGroup::menu` or `with_menu`), and the row's
   accessible description says it has one. A "⋯" stays where it is the only way into a section's
   menu, always shown: the Projects header, Workspace in the rail.
   **[test]** the kit's `tests/context_menus.rs`, `window_row_menus.rs`.
2. **One confirmation: a modal dialog.** Its title is the question with the object's name, then
   one sentence of consequence, Cancel and the danger button; Escape and the scrim cancel; when
   the action cannot be done, the dialog says why and its button is disabled. Never a button that
   turns into other buttons in place. **[test]** `Confirm`, and a scan refusing the
   inline-confirmation ids.
   **A dialog opens over the page it is asked from** (#1018): a form or a review is the kit's
   `Modal`, drawn by the shell's one host of dialogs (`modals.rs`) above whichever page is shown,
   never by the page that happens to hold its state, and never after a change of page. The
   section that holds the form's state (`VaultSection`, `ConnectionsSection`) gives its modal to
   the host (`Modals::add`) and opens it through `Modals::open`, whoever asked; a dialog opened
   from a dialog is stacked over it, Escape and Cancel close the top one (the window's root asks
   the kit for the topmost overlay) and the focus goes back to the one below. A dialog that is a
   view of its own (a bot's settings, the quick switcher) is given to the host too
   (`Modals::add_view`), never drawn by the shell beside it. Every dialog of the window goes
   through the one host that restores the focus: a dialog a page draws in its own view (the end of
   a session, the removal of one of its rows) stays there and tells the host through `dialogs.rs`
   (`dialogs::modal`, `dialogs::confirm`), which gives its focus back too. **The host gives the focus back**
   once the last dialog closes, to what had it before the press or the key that opened it (the
   composer, its caret where it was), else to the window: a dialog, wherever its view draws it,
   never does it itself. **[test]** `window_dialog_focus.rs`, `no_dialog_is_drawn_outside_the_host`,
   `crates/flottille-window/tests/no_dialog_is_opened_by_changing_page.rs`, a scan refusing a
   function that changes page and opens a dialog in the same body.
   **An open dialog holds the keyboard** (#2243): Tab and Shift+Tab go round its stops, and no key
   presses what is behind it. The kit's `Modal`, `Confirm` and `Popover` do it. **[test]** the kit's
   `tests/dialog_focus.rs`, `space_behind_an_open_dialog_answers_nothing`.
   **Its buttons are stops too** (#2346): Cancel and the actions, after the fields, Enter and Space
   pressing the one that has the focus; a confirmation opens with the focus on itself, never on the
   danger button. The dialog scrolls to the stop that has the focus when it is out of sight. The
   kit's `Modal` and `Confirm` do it with nothing to say; a part of a dialog that scrolls by itself
   is wrapped in `dialogs::following` (the kit's `FollowFocus`). **[test]** the kit's
   `tests/dialog_buttons.rs`, `window_dialog_focus.rs`.
3. **A toast says what one would not see otherwise** (#2676): what does not show on the screen (copied,
   done on another machine or another page), what can be undone, what failed, what goes on, what a
   bot asks. A success the page shows is said by no toast: the row that comes, goes or changes, the
   dialog that closes. A failure always is, under the field it is of or in a toast. Never a line
   appended under a form. **[test]** `tests/window_rules.rs`: a scan refusing such lines, and `SAID`,
   which holds why each success and each notice that is said is not seen (a new one adds its reason
   there).
   **They stand at the top, in the middle** of the window, as wide as what they say (460 px at most),
   each with its cross; three at most, the newest in front, unfolded by the pointer or the
   keyboard, which stop their time. A success leaves after 4 s; one that can be undone
   (`.undo(say!("common.undo"), f)`) after 6.5 s, the time left around its icon; a failure stays until
   it is closed. What goes on (`Toast::running`) and its end are one toast, by its key (a sign-in in the
   browser). Escape closes the one in front once nothing else is open. **[test]** the kit's
   `tests/toasts.rs`, `window_toasts.rs`.
   **For each removal, a confirmation before or an undo after, never both** (rule 2): a confirmation for
   what is lost, an undo for what can be put back whole (a group of the list, a project or a bot hidden on
   this machine). **[test]** `a_removal_is_asked_before_or_undone_after_never_both`.
   **No toast is over Allow, Deny nor a field**: it goes under them. The kit's fields and the frames of the
   window's (`commands::boxed`) say where they are; what else must stay in reach takes
   `gpui_design_system::toast::uncovered(id)` as a child.
   **A notice is the other toast** (#1002): something told to the user rather than the result of
   what they did (a notification of the centre rung while the window is focused), drawn by the
   same stack (`Toast::notice`). It stays 8 s, or until it is answered when it asks (`.stays()`), a
   bot's with its face (`.leading(..)`), and may be answered where it is: its buttons
   follow rule 1, the refusal quiet (Deny, `.quiet_action`), then the one main answer primary (Allow,
   `.primary_action`); a click on its lines opens what it is about. **[test]** the kit's
   `tests/notice_toast.rs`, and `window_desktop_notifications.rs`.
4. **Every control has a visible label.** A text field has its label above it (a placeholder is
   only an example); a switch draws its label beside it. **[test]** `Field` takes a label;
   `Switch` draws its label and its hint. Which control for which choice: a switch for one thing
   on or off; a segmented control only for two to four short words that switch a mode, a view or
   a level at once (Ask | Auto) or choose between the ways of one dialog, at its top, what is under it
   being the way's (New project: A folder | From nothing), or under the name of what the dialog makes
   (Add a service: An address | A program here), sized to its words, never among the fields of a form; radio choices for two to four kinds
   in a form that each need a line; a select for a list that may grow, more than four options or
   long labels. **[test]** `Segmented` takes at most four choices and a scan refuses it in a
   dialog, but for the ways named in it (`WAYS`). A switch's label names what it turns on, with a verb or a name ("Review changes",
   "Claude"), never its state ("On", "Enabled", "Use"): the switch already draws whether it is
   on. A setting that only means something for one choice (a switch on, a radio chosen) unfolds
   right under it, its label read after the choice's ("Compact automatically", then "When the
   context reaches"), never shown greyed elsewhere on the page. A choice that may be left unsaid
   is a switch ("Wait until it is ready", "Link to it on its run") that unfolds its kinds, never a
   radio with a "None" row; a list that grows with the data is a `ChipPicker`, never a switch per
   item. A long form is sections with a heading and one sentence each: what is required first,
   then one line ("Optional: everything below can stay empty", `commands::optional_line`) instead
   of the word after each label. A field saved on its own shows
   no Save at rest: a secondary Save unfolds beside it once its value differs from the saved one,
   and folds away after it is saved or set back.
5. **A state is said once per view**: an agent's state by its icon on its own row, "needs you" in
   one place. **[test]** on the session page, "needs you" is said at most once.
6. **Where things live**: the project page shows and runs, the project settings configure; a
   setting editable in two places is a defect; a run opens its detail in a drawer.
7. **Lists, one pattern**: a configured item is a row (icon, name, tags, one line) in a
   `ListCard`; a click opens its edit dialog; its "⋯", shown on hover, holds Edit, the moves and
   "Remove…"; an empty list is one dashed line saying what to add and why; reordering is by drag,
   with Move up and Move down in the "⋯". A separator is drawn only between two blocks that exist.
   **[test]** `Card` draws a block's separator only when the block has content.
8. **Words**: paths relative to the project folder or to `~`, never absolute; a remote in its
   short form, labelled; labelled values when there are more than two, never a run of mono values
   separated by dots; a section has a title, a count when it is a list, and one sentence saying
   what it is for (a section that reads alone, a few switches that say it all, has none). The
   window speaks of what the user sees and does, never of how Flottille is built: no *pilot*,
   *pass*, *verifier*, *slot*, *compactor*, *daemon*, *worktree*, *handoff*, no file of the
   configuration, no path of a login file, no name of an environment variable. A help line is
   said once: one that four fields share goes up a level and is said there, one that repeats the
   option chosen goes. Sentence case everywhere. The same gesture has the same verb (**New**
   step, skill, command, task, entry; **Check again** for any read made anew) and the same thing
   the same name everywhere ("Rules for every project" in Settings and in a project). Durations,
   not seconds ("stops after 10 min").
9. **Spacing**: the scale 4, 8, 12, 16, 24, 32, 48 px (`gpui_design_system::space`), and 2, 6, 10,
   14 px for what is set inside a line (`design::step`). **[test]** the
   constants, and a scan refusing any other gap or padding literal in the window crate. A page's
   column is 880 px at most with 32 px between its sections; a dialog is 560 px (640 wide) with
   28 px on its sides.
   **A block that comes and goes holds the space above it itself**: `presence(..).space(g)` (and
   `presence_of`, and `problem_line`'s `above`) is a margin that unfolds and folds away with the
   block, whatever its parent is. The parent is a column without a gap: a gap it had would show at
   once when the block comes and leave with a jump when it goes. What is always there is spaced by
   a column of its own with the gap (the kit's `Field` does it for its label, control and hint),
   or by `spaced(g, child)`; `stack(g)` is the column whose children all hold their space above
   them, pulled up by `g` so that the first lands where its parent (a `Section`'s gap under its
   header, a modal's body) put it. A kit `Section` gaps `MD` between its children and a modal's
   body `LG`, so what a block of theirs needs goes in one column that is their only child. A
   column of blocks that are all folded still takes its slot (the gap above it, and its pull is
   not counted in its parent's height): a `Section`'s column goes through `section_blocks(id,
   open, g, stack(g)..)`, drawn while one of its blocks is shown. The old
   `presence(..).gap(g)` is the parent's gap, only folded with the block, and the window does not
   use it: a block that keeps it (its column holds the rows of a `Listing`, whose `Item::gap` is
   the column's; `section_blocks`, whose parent is the kit's `Section`) is on `KEPT` in
   **[test]** `a_block_has_its_own_space` (`crates/flottille-window/tests/`), which reads the window's sources as syntax trees and refuses
   any other, a `KEPT` entry that matches nothing, and a block with `.space(..)` in a column that
   has `.gap(..)`.
10. **Motion**, as above: everything that appears, leaves, opens, folds or changes state moves
    with the shared durations; a drawer slides from the right; a select's list fades in; a
    radio's dot scales in. **[test]** each component's scenario.
11. **Waiting**: a section that waits for a read shows its skeleton, never an empty space nor a
    spinner alone. What is known is drawn at once and only the slow parts (a forge, a tracker)
    wait, each by its own skeleton, of the size of the line it stands for, replaced in place
    when its read ends or by its reason when it failed. A skeleton is `Skeleton`, wrapped in
    `awaiting`: it pulses slowly (no shimmer), and the content crossfades into it. **[test]**
    the kit's `tests/skeletons.rs`.
12. **The composer's toolbar**: Send is its only primary; a control that applies only in some
    states (Compact) stays in its place, disabled with its reason as tooltip, and a chip that
    exists only in some states goes at the end of the row, after the fixed
    controls, and animates in, so that nothing moves; a short row (under 740 px) gives the chips
    their icons, never an overflow. What the session waits for is no chip: it is the bar joined to
    the composer's top (`limit_bar.rs`, `docs/design.md` §5.9). **[test]** `window_compaction.rs`,
    `window_quota.rs`, `window_rules.rs`.
13. **Tabs by subject; a part gets a tab of its own when it fits.** Settings is a modal over
    the window (the kit's `Modal`, fitting its body; #1145), never a page that replaces it: Escape,
    its close button and a click outside close it, and the window is where it was; an edit inside
    opens its own dialog above it, which Escape closes first. A project's settings are the same
    modal. Settings' tabs are these nine, across the top, in this order: Agents, Approvals, Features, Memory, Notifications, Vault,
    Machines, Usage, General (layout A, #1145; Notifications
    #1003; Memory #1906). **A new part is a section of one of them until it grows sections of its own**: then
    it may become a tab, when it is a subject the user goes to on its own, as Machines (Remote:
    whether it is on, the hub, the devices, the addresses) and Usage did. On a row, a switch is
    for what is on or off, a segmented choice for two to four values that exclude each other (a
    mode, a level), a select beyond four: never a switch for a choice that is not yes or no
    (the compaction's choices of four values are segmented, #1650). Every edit is a dialog,
    never a form typed on the page: a section says the state and holds the buttons, a value on
    its row with Edit beside it (a project's workspaces folder, branch prefix, branch format, pull
    request template, message checks and commit checks too, #1650). **The one exception is a
    document edited in place**, the rules editors: Settings' rules, the Auto judge's and a part's
    guidance, and a project's Instructions, whose Save unfolds once the text changes. **[test]**
    `no_field_of_a_project_s_settings_is_typed_in_place` walks every text field of every tab of a
    project's settings. A project's settings have seven tabs (Repositories,
    Workspaces, Tasks, Instructions, Features, Vault, Notifications); the project page has Work,
    Pull requests, Tickets, Progress for a project with a tracker, and
    Routines in every project, after Progress (#1123), then Memory while the memory is on in the
    project (#1906). The limit is the mess, not a number: the
    tabs stay few enough to read at a glance, and when they are no longer the structure is
    reviewed (#1145). A smaller part stays a row of the Features tab, which opens its page in
    place of the list (`Subpage`), when the user turns it on or off (Review, the
    compaction, Connections, later the handbook), or a section of the tab of its subject; a
    setting every agent shares is a section of a tab that exists. A tab with a single control is a
    section of another.
14. **A feature's page, one pattern.** It starts with the same block, in this order: its switch,
    labelled with what it does ("Review changes", "Compact long
    conversations", "Let a model decide in Auto"); its hint, one sentence of what it does and
    what it costs; its **usage line**, which says where and how it acts, the words found
    elsewhere in the window in bold (`/review`, **Compact**, **Auto**),
    shown even while it is off, so that the user knows what a switch is for before turning it
    on. Off, the page is that block alone, the rest folding away with the switch. In a
    project, the same page holds the project's switch, with the global switch's label (the
    path says the project), and each value a project may set offers **As in Settings** first,
    its second line the value it gives; a value set in the project carries a dot, "set here",
    and a link under it, **Use Settings' value**. On the global page, one line names the
    projects that do otherwise (`notes-app turns it off`, `acme-shop runs Security too`), each
    a link, and only when there is one.
15. **One way to choose a model**: `ModelChoice` (or its button alone, `ModelPicker`), wherever a
    model is chosen (a new session, a running one, a bot, its sessions and its helpers, a routine, the
    judge, the compaction's summary, each of Review's checks, the memory's writer, what comes later).
    One button says the model, its effort and its provider by its mark; it opens a search over
    everything, the providers by their marks, the models of the one looked at, and the effort at the foot.
    Looking at a provider chooses nothing. **No choice of the window has a row named "default"**, for
    a model or an effort: it opens on the value that applies, chosen and marked `recommended`, and
    choosing it back clears the choice (it keeps following the provider, or the feature's rule); in a
    project, the first line is `As in Settings`; a model Flottille picked is the one chosen, marked
    `picked` until its notice is seen. A choice that is not a model (the compaction's `The session's own
    agent`) comes before the models. "No model" is never an entry: a feature is turned off by its
    switch. No sentence of ours is under a model. **A provider that cannot be used stays in sight**, paler,
    and says why in the place of its models, with the way to its row in Settings; one that is enabled and
    cannot start is also said under the choice (`src/not_ready.rs`), folding away once it is ready.
    Nothing is chosen in its place. **The account** is a word at the right of its provider's name, where
    the choice may name one (a new session, a running one, a bot's own model) and only once there are two; their list
    takes the place of the models. What every choice offers besides its models comes from
    `src/model_choice.rs` (`dressed`), never from a screen: **[test]**
    `each_place_that_chooses_a_model_takes_the_one_choice`. Under it, one line of cost ("Each decision
    is a turn of this model, on your own quota."). Several choices in a row are one card with a line each
    and the compact button on the right, the cost said once under the card.
16. **A text stays in its card.** What the user or an agent wrote wraps inside its frame, never
    cut and never past an edge: a text in a flex row has `flex_1` or `min_w_0` (a long word is as
    wide as its letters until it does), and a row that hugs its content right-aligned is a flex
    item of a `w_full` row, not a child of a column that aligns to the end. A one-line text (a
    title, a path, a label) is cut with an ellipsis and has its whole text in a tooltip.
    **[test]** `tests/guard/mod.rs` (`guard::assert_stays_inside(shell, cx, id)`, which waits for
    `id` to be drawn: every observed element under `id` stays between its sides, and the frame
    inside the window) with one
    `a_long_<thing>_stays_inside_its_card` per kind of row, drawn 360 px wide with a long
    unbroken word and a long spaced sentence (`window_cards.rs`, and the suite of each part that
    has its own cards). A text that can leave its card gets an id and `.test_support()`, so that
    the guard sees it; a new card gets its test.
17. **An answer closes the form it was asked from, and no other.** A machine may be slow: the form
    was closed, and opened again for something else, before the answer came. A form's dialog is an
    `Opened` (`src/opening.rs`), never a `bool`: `open(on)` is another opening, `ask(what)` gives
    the `For` the request carries in its `Command` (or its `Then`) and its `Outcome` brings back,
    and `answered(&asked, done)` closes that opening alone and says whether it was still open. If
    not, what is being typed stays, and a refusal is a toast. What was asked travels in the `For`,
    never a secret. A thing saved and not read again since is an `Unread`: Edit on it waits for
    what it is now, never filled with what it was, which its Save would write back. The row says so
    meanwhile (`said_opening`, a tag "Opening…"; the Edit of a card, that word), and going to
    another page or Escape forgets it (`forget_edit`). A form that shows one value has its Edit
    disabled while its save waits. The saves belong to the window, not to the page: every page
    makes its `Unread::of` the same name ("atlas/tasks"), and one made again before the answer
    finds what the one before it saved; a read is numbered (`providers::next_read`), and one
    asked before the last taken is dropped. **[test]** a
    scan refusing any line that closes a form by hand outside `close` and `.on_close(..)`, with
    those that may, listed; one `a_late_<answer>_does_not_close_<form>_opened_since` per form, and one
    `<a form>_of_a_page_made_again_shows_what_was_saved` (`window_page_made_again.rs`).

The components that hold them:

| Component | What it is for |
|---|---|
| `Button::{primary, secondary, quiet, danger, icon}` | rule 1; `.leading(Icon)`, `.icon_only(bool)` (a short row gives a chip its icon), `.disabled(bool)`, `.badge(Badge)` |
| `PageHeader::new(id, title)` | `.path(p)`, `.crumb(el)`, `.below(el)`, `.action(id, label, Option<Icon>, f)` twice at most, `.more(Entity<Menu>)` |
| `Section::new(id, title)` | `.count(c)`, `.sentence(s)`, `.action(Button)`, then its children |
| `Menu::new(..).entry(..).danger(id, label, f)` | a "⋯" menu; danger entries come last, after a line; `.disabled(reason)` makes the entry before it inert while something it needs is missing: its ink fades to the faint one, its second line says why |
| `Menu::new(..).context()` | a row's menu, with no button: `TreeRow::menu(menu)`, `ReorderGroup::menu(menu)` or `with_menu(row, &menu, ..)` open it with a right click at the pointer, or the Menu key or Shift+F10 below the focused row |
| `Swatches::new(id, label).swatch(Swatch::new(key, title, colour))`, `.chosen(i)`, `.on_choose(f)` | a few colours to choose among (a device's): round buttons `<id>-<key>`, the chosen one ringed, the ring moving over `PANEL`; in a `Field` |
| `Confirm::new(id, question)` | `.sentence(s)`, `.action(label)`, `.refused(Option<why>)`, `.open(bool)`, `.on_confirm(f)`, `.on_cancel(f)`; ids `<id>-action`, `<id>-cancel`, `<id>-scrim` |
| `Modal::new(id, title)` | a form dialog: `.sentence(s)`, `.wide()`, `.action(Button)`, `.on_close(f)`; its body scrolls between the title and the buttons when the window is too small, and `.kept(el)` stays in sight under it (a refusal). `.large()` makes it nearly the whole window (a 32 px margin) for looking at something at length: the title and sentence left in the header, `.action(..)`s and a close button (`<id>-close`) on its right, no Cancel and no footer, and the body takes the height left (its owner scrolls it); `.fitting()` is that header around a body of its owner's size: the dialog wraps it (at least `space::DIALOG_FIT_MIN`, 400 px, wide so that the header fits; at most the window less its margin), and its owner keeps the body within the window and animates its size (the picture viewer); `.takes_focus()` so that Escape reaches it. `.search()` makes it a search over the page (the quick switcher): near the top, 640 px, no title drawn (it is its label) and no Cancel, `.above(field)` over the results, `.scroll(&handle)` for the body, `.on_key(f)` for the arrows. While a dialog or a list is open, `keys_held(cx)` says so and the window's shortcuts wait |
| `toast(Toast::success(t).detail(d), cx)` / `Toast::failure` | rule 3; the shell owns the `ToastStack`; `.action(label, f)` adds a secondary button beside the lines (`toast-<n>-action`, then `toast-<n>-action-2`…), whose click runs `f` and closes the toast: for something the user may do with what the toast says (Open a link an agent shares); `.undo(label, f)` is that button on what can be undone; `Toast::running(t).share(s)` is what goes on; `Toast::notice(t)` is rule 3's notice, whose answers are `.quiet_action(label, f)` (Deny) and `.primary_action(label, f)` (the one main answer, Allow), and `.on_open(f)` a click on its lines (`toast-<n>-open`); `toast::withdraw(key, cx)` folds away the one of that key, answered elsewhere; `.keyed(key)` names what it says, so that a toast pushed with the key of one on screen replaces its lines instead of adding a second (`toast::shown(key, cx)` says whether one is on screen): the links an agent shares in a row |
| `Field::new(id, label, control)` | `.optional()`, `.hint(h)`, `.hint_mono()`, `.error(Option<e>)` |
| `Switch::new(id, on, label)` | `.hint(h)`, `.on_click(f)`; the whole row toggles |
| `Tag::new(id, text)` | the small bordered mono word after a title (a state, a kind): the element `<id>`, cut at 160 px with its whole text as a tooltip, fading in when its text changes. `ListRow::tag` and `Section::tag` draw theirs through it; a tag anywhere else (the Changed / New mark of a block of a review) is a `Tag`, never a styled div |
| `ChipPicker::new(id, label, &input, options, chosen)` | a list that grows with the data (a service's or a task's needs, a repository's dependencies) is never a switch per item: it is this multi-select of keys. `ChipOption::new(key, label).detail(line)`, `.placeholder(p)`, `.on_change(f)` (given the whole list, in the order added); chips (`RemovableChip`, each its label, a detail and a remove button) unfold in and fold away, a count after the label, a line when none, a field that opens a menu of what is not chosen yet (searched with `fuzzy`, arrows and Enter add, Backspace removes the last); ids `<id>-chip-<key>`, `<id>-chip-<key>-remove`, `<id>-search`, `<id>-menu`, `<id>-item-<key>`, `<id>-count`, `<id>-none` |
| `Segmented::new(id, label, choices, chosen)` | at most four choices, in a dialog only to choose between its ways; `.unavailable(i)` shows a choice that cannot be taken here, faded over `HOVER` and with no hover, a line beside it saying why |
| `RadioChoices::new(id, label)` | `.choice(key, title, line)`, `.leading(Icon)`, `.chosen(i)`, `.on_choose(f)`; two to four |
| `Select::new(id, options, chosen)` | `SelectOption::new(key, title).line(l)`, `.tone(t)`, `.compact()`, `.fit()`, `.disabled(b)`, `.on_choose(f)`; `.searchable(label)` for a list too long to look through (the sounds): a search field above the options, which filters them by title and `.group(g)`; the composer's mode (`start-mode`, `reply-mode`) is a compact one, Full in `Tone::Fail` |
| `ModelPicker::new(id, chosen)` | rule 15's button and its panel: `.models(entries)`, `.providers(..)`, `.words(..)`, `.effort(e)`, `.account(a)`, `.on_choose(f)`, `.on_account(f)`, `.on_see(f)`; ids `<id>-search`, `<id>-provider-<key>`, `<id>-model-<provider>-<model>` (its `-note`, its `-end`), `<id>-effort-<level>`, `<id>-account`, `<id>-account-<key>`, `<id>-lacks`; the composer (`agent-picker`) and the Reply dock (`session-agent-picker`, its provider only) build it through `composer::agent_picker` |
| `Drawer::detail(id, view, cx)` | a run's detail: 520 px from the right, no scrim, Escape closes; `.show(window, cx)` |
| `Card::new().id(id).block(Block)` | a card whose separators are drawn only between blocks with content |
| `ListCard::new(id).row(ListRow)` | rule 7's list; `.scrolling(&ScrollHandle, max_height)` makes a long one scroll inside its card (the screen keeps the handle: it holds the place and takes it back to the top); `ListRow` has `.mono()`, `.tag(t)`, `.line(l)`, `.more(Entity<Menu>)` (its clicks stay its own), `.below(el)` (labelled values, a reason under the title); `.item(id, placement, row)` draws a row of a `Listing` in its `Item`; a search's result has `.pieces(..)` (what matched, in the accent), `.marked(bool)` (the row the keys move to, its fill moving over `HOVER`) and `.on_enter(f)` (the pointer entered it) |
| `Tabs::new(id, label, chosen).tab(key, words)`, `.counted(key, words, count)`, `.on_choose(f)` | a page of sections shown one at a time (Settings, the project's settings, the project page): as many tabs as sections, a count after the name of a list, the marker slides to the tab chosen over `PANEL`; the page draws the chosen section alone, inside an `enter` that plays again as it is chosen again |
| `Subpage::new(id, label)` | rule 13: a list that opens, in place of itself and inside its tab, the page of one of its rows. `.entry(key, icon, title, tag, line)` draws a row of a `ListCard` (its icon, its name, its state as a tag, said once: `On`, `Off`, `2 on`, and its one line, what it is for, never its state); `.open(Option<key>)`, `.on_open(f)`, `.page(el)`. Above the open page, a path line, `Features / Review`, whose first word is a link back to the list, as Escape is. The page enters sliding from the right while the list leaves to the left, over `PANEL` with a fade; going back does the reverse. The tab keeps the page open while another tab is shown, and a link (a notice, a mode's "unavailable" line, an action of the quick switcher) opens `Settings › Features › Review` directly with the setting in view; ids `<id>-<key>`, `<id>-back` |
| `ModelChoice::new(id, label, choice)` | rule 15 with its label: the button is `<id>-model`, the panel's ids are `ModelPicker`'s; `.follows()` where nothing chosen is a rule (the first recommended model applies, and choosing it back clears), `ModelEntry::recommended()` and `.proposes(effort)` for the values that apply, `ModelEntry::taken(word)` for one another row of a list has, `.effort(Option<effort>)`, `.compact()` for a line of a card, `.cost(line)`, `.inherited(gives)` in a project (its first line `As in Settings`), `.on_choose(f)`; given to `model_choice::dressed` for the providers, their marks (`src/brands.rs`) and the words |
| `Skeleton::new(id)` | rule 11: `.w(px)` (all the room without), `.h(px)` (12 px without), a block in the faint fill that pulses once every `PULSE`, in its own small view; `awaiting(id, pending, skeleton, content)` crossfades it into the content |
| `Progress::new(id, share)`, `Progress::indeterminate(id)`, `.w(px)` | a download or a transfer: a bar 6 px high (all the room without `.w`) whose fill eases to each new share over `PANEL` and never goes back (a lower reading is ignored: a new transfer has a new id), or, with no known size, a stripe that travels along it; reduced motion jumps the fill and stops the stripe; at rest it asks for no frame; `<id>` is the bar, `<id>-fill` the fill or the stripe. The amount received and Cancel are the screen's (`Button::quiet`, text in `p.mute`) |
| `EmptyLine::new(id, Icon, text)` | an empty list; `.action(Button)` |
| `fuzzy::find(query, title, context)` | a search's matching (the window's quick switcher): each word typed in the title, else as a whole in the context, ignoring case, accents and ligatures; a score and the marks, `Match::pieces(title)` for a `ListRow` |
| `space::{XS, SM, MD, LG, XL, XXL, XXXL}`, `COLUMN`, `DIALOG`, `DIALOG_WIDE` | rule 9 |

`cargo run --example components`, in the kit, shows them on one page (`--dialog`, `--confirm`,
`--drawer`, `--menu` open one of them), for a capture in a headless compositor.

## A subject of the settings

The settings are becoming a page (#2699): their subjects at the left, in groups, what the chosen one
holds beside them, and a search that lights the line it finds. It is not shown yet:
`settings::frame::SettingsAsPage`, which the tests and the example of the shell
(`--settings-page <subject>`) set, puts it in the place of the dialog.

**A subject is one file** of `src/settings/subjects/`, and the page (`settings/frame.rs`) knows
nothing of what it holds: writing one changes neither the page nor the list. It says:

- its key, its group, its icon, its name, and the subject it is a part of (`.within("sessions")`);
- **its lines**, `Line::new(place, name)`: what the search finds. `.also(words)` are the other names
  of a setting, the one it had before among them; `.unfold(f)` opens what folds it;
- what it holds, `.draw(f)`: its blocks, one under the other, which the page spaces and has enter.
  Without it the subject is neither listed nor found;
- `.off(f)`, when it is turned off as a whole (its row says "Off"), `.waits(f)`, what waits for the
  user in it (its row says it in orange), and `.read(f)`, what is asked of the daemon as the page
  opens so that its row can say them;
- `.shown(f)`, when it is not there for every machine. The settings drawn are the chosen machine's,
  read and written by the same methods; on All machines, `all_machines.rs` is the one subject.

A subject is drawn in cards (`settings/card.rs`): `SettingsCard`, its name, a sentence and its own
button over it, and a line for each setting in it (`setting(id, name, hint, control)`), parted by a
thin rule; `line_while` is a line that unfolds as it comes and folds away as it goes. An address, a
file or a command is in a `Disclosure`, "Details", as the last line. Machines, Projects and Version
are drawn so (#2708, **[test]** `window_settings_machines.rs`): who works on each machine is
`src/fleet.rs`, read of the window's list, and the two piles are the page's own.

In what it draws, `place(key, element)` is where a line leads: a link (`Reveal::place`) or the search
brings it into sight and lights it. It works in a view of its own too, and is a place that is always
drawn while its line is found. Its sentences are under `settings.subjects.<key>` of `en.yml`. A
project's settings are the same page: `Framed` for their view, and their own list of subjects.
The quick switcher (Ctrl K) finds the same lines, and opens what they lead to: the page, or, until
it is shown, the dialog where the setting is today (`in_dialog` of `settings.rs`; a new place is
added there while the dialog lasts, which `settings/tests.rs` holds).
**[test]** `window_settings_page.rs`, and `settings/tests.rs`, whose `BEFORE` holds the names the
search must still find.

General, Notifications, Bots, Sessions, Reviews and Approvals are drawn so too (#2700). A control with
a state of its own (the models, the mode of a new session) is one function that the dialog's section
and the page's card both call; the rest of a card is the page's. Each text the user writes (what every
bot, every session, every reviewer and the judge are told, what a summary keeps) is the one
`RulesEditor`, whose title and sentence on the page are `page_words`'s: there it is read, and "Edit"
unfolds its field. A model is the control of its line, as any other (`card::model_line`). What rings has one list a kind
(`Shown::heard_as` says what a kind does in one word, `Shown::hears` what choosing another asks of the
daemon, the other kinds left as they are). **[test]** `window_settings_notifications.rs`,
`window_settings_crew.rs`.

Three of them are a view that today's dialog, or the page of the services, draws too: the view asks
`frame::as_page` (the services, whether the settings show them) and draws itself for the subject in
a file of its own (`vault/page.rs`, `memory/settings/page.rs`, `services/page.rs`), with the same
form and the same calls. `vault::page::headed` is the
heading of a card over a list whose rows come and go. The services of a machine are its settings' (`SettingsPage::services`): shown there, their
output is read each second while something is unfolded or open, and what did not change draws
nothing. **[test]** `window_settings_uses.rs`.

**A project's settings are the same page** (#2709): ten subjects of their own, one file each of
`src/project_settings/subjects/`, in the same frame, which the project's page fills (`Framed`) with
the way back to the projects over its list.

- **A value that follows every project's, or is the project's own, is drawn one way**:
  `settings::own::Own`. "As everywhere" under its name leads to its line in Settings; its own, it says
  "Only here", what it is everywhere, and "Follow it" takes it back. A subject never draws that mark
  itself.
- **What few need is under "More"**, the last fold of its subject (`ProjectSettingsPage::more`), and
  its line unfolds it (`open_more`): nothing a project sets is in its file alone. What is typed there
  has one dialog (`project_settings/rare.rs`).
- Its file is the user's to edit by hand: `project.changed` has all of it read again
  (`read_all`), and what is typed in a dialog open stays.

## The look

The window's values are in one module, `crates/flottille-window/src/design.rs`: the colours in both
shades, the faces, the scale of the texts, the radii, the heights, the shadows, the durations and
the curves. `design::init` gives them to the kit (`init_with_tokens`), whose components draw with
them; what the window draws itself takes the same ones by their name:

| What | How |
|---|---|
| a text | `.text_title()` 20, `.text_heading()` 14 and heavier, `.text_reading()` 15 (a message, what is written), `.text_interface()` 14, `.text_detail()` 13, `.text_small()` 12; `.mono_code()` 13 and `.mono_small()` 12 in DM Mono (`design::Scale`): the size, its line and its weight together. A step with a weight of its own (heading, small, title) is said before a `.semibold()` that must win |
| a radius | `design::radius::{SMALL, CONTROL, CARD, DIALOG}`, `BUBBLE` and `TAIL` for a message; what is round is `.rounded_full()` |
| a button's or a field's height | `design::BUTTON` (32), `design::FIELD` (36) |
| a page's header, the column of a talk | `design::HEADER` (64), `design::TALK` (720) |
| where a part of a page stands | the size of the sheet, the page's own room, which the main area measures (`SessionPage::set_sheet`), never the window's: a bot's work (`session/column.rs`) |
| a session over its bot's page | `design::PANEL` (720), 92 % of the sheet at most ("Two pages at once"); a line of a list there, `design::PANEL_LINE` (56) |
| the card of what waits for the user, above the field | `design::asked`: the seat of its icon, its insets, its rule |
| what stands on a raised ground (that panel's) | `design::on_raised(palette)`: a card there is the page's colour |
| a shadow | `design::shadow(Afloat::Menu, &p)`: only what floats has one |
| the list at the left | `design::list`: its widths, open and closed (`slide.rs` says where it is between the two: a part of the list reads `Slide::at` as it is drawn, and asks for no frame of its own), the height of each line, and `BETWEEN`, the 2 px between two lines one can touch, which `tree::lines` and the gap of each `Item` take |
| the quick switcher | `design::switcher`: its field, a bot's line, the seat, the faces and the picture its lines lead with |
| a project's page as its work | `design::project`: its two columns, the lines of its pieces, the seat of who has one |
| a project's picture | `project_picture::drawn(name, side, cx)`: its shapes are assets made from the paths of `flottille_protocol::project_pictures` |
| a colour | a role of `palette(cx)`. A word in the primary is `p.acc_ink()`, a word of what waits for the user `p.wait_ink()`: by day the orange is a fill, never a word. The faintest ink over `card2` or `sel` is `p.faint_over(1.)` |

Figtree is cut at 400, 500, 550 (the words of a button and of a label) and 600, one file each:
GPUI chooses a file by its weight and does not move a variable one. A followed desktop theme keeps
its own colours: a control is painted with roles (`Paints`), never with a colour.
**[test]** `design.rs`'s own (every ink at 4.5:1 on each surface, the figures of one width), and
`a_new_size_or_colour_written_by_hand_is_refused` (`window_rules.rs`).

### What a session did

- **A step is a `Line`** (`session/row/steps.rs`): its icon, its words, what can be done with it while
  the pointer is on it or it is open, what it ends on, its chevron; open, the line and what it opens
  are one block on one ground. An edit, a file of its change and a step are the same one. Its
  sentences are `steps.*` of `en.yml`, with the place of what it is of in them.
- **A long edit is built by pieces of 40 lines, those in sight alone** (`session/edit.rs`): each is an
  `in_sight` whose height is known, and is made as it is laid out, never before.
- **What it changed stands at the right of its talk** (`session/change.rs`), 520 px wide, from a page of
  1,080 px: the rail gives its room first, the talk keeps 560 px. On a smaller page, in the panel over
  a bot's page and on a bot's page, it is over the talk, in a drawer of the same width.

**[test]** `window_session_steps.rs`.

### Two pages at once

A session a bot launched opens over its bot's page (#2685), and both are live: two `SessionPage` of
the same code, drawn by the main area, `session-panel` and `session-under`. What gives way, in order
(`Panel::of`, `WorkPlace::of`, `session/column.rs`), by the sheet:

1. **The bot's work, first.** The bot's page is given what the panel leaves, as its own sheet: with
   less than 1080 px left its work goes over the talk when it is 1180 px high, else in its bubble.
2. **The bot's talk**, down to a page of 560 px, where it still has its face and its field: the sheet is
   1280 px wide or more, and the panel stands beside the page.
3. **The page itself.** On a smaller sheet the panel is over it, with a shadow, and the page under it
   keeps all its room, its work where it was. The panel takes 92 % of the sheet at most.

- **Nothing is one per window that belongs to a page.** The shell holds the page shown and the one
  under it (`Shell::open_pages`): an update, an answer, a tick goes to both or to the one it is of
  (`open_page(id)`), never to "the page". What a page needs of its machine it is given (`Home`,
  `of_machine`), never `machines::shown_machine`, which is the machine of the session in front: the bot
  may be on another.
- **An id is in both pages.** What a page's element keeps between frames is its own, as its path has the
  page's view; a test looks in one of them (`window.within("session-panel")`).
- **The session is the place shown**, the bot's page comes with it, and is the place just before it in
  the history: Back, Escape and the cross all lead there (`shell/over.rs`). The panel takes the focus as
  it opens, and gives it back to what had it.
- **What a session asks is above both fields**: its own, and its bot's, which names it, as everything a
  bot's tree asks is there (`waiting.rs`). Answered in one, it leaves both. Its name on the bot's card
  opens the panel, on the agent that asks.
- **All the sessions of a bot open in that panel too** (#2689): a place of their own
  (`Selection::BotSessions`), between the bot's page and the session chosen there, whose header leads back
  to them (`shell/bot_sessions.rs`). `MainArea::in_panel` says what the panel holds; what is added to it
  goes there, never in another panel.

**A piece of a project's work opens in the same panel** (#2711), over the project's page: `MainArea::layer`
draws both (`piece-panel` and `piece-under`), by the same widths, and it is left the same way
(`shell/pieces.rs`). It is no page: the place shown is the project's, and the history holds the piece beside
it (`Visit::piece`). What someone asks for the piece is answered on **the card of their own page**: the shell
makes that page as it makes any, holds it (`Shell::asker`, one of `open_pages`), and the panel draws its
`AskDock` alone, with the room it has. So an answer has one way in, and no second card is written.

**[test]** `window_session_over_bot.rs`, `window_bot_sessions_all.rs`, `window_project_work.rs`.

## The sentences

Every sentence of the window is in `crates/flottille-window/locales/en.yml`, and a screen says it by
its key (`src/sentences.rs`). `rust-i18n` reads the file when the window is built.

```rust
use crate::sentences::{say, say_count};

say!("settings.judge.title")                                // &'static str
say!("settings.providers.not_checked", title = title)       // String: "%{title} was not checked"
say_count!("settings.sessions.days", days)                  // String: `….one` or `….other`
```

- **The key** says the page, then what the sentence is for, never its English: the words may change
  and the key stays. It is written whole in the call, so that the test finds it. A sentence that two
  pages say for the same thing has one key; `common` holds the words of every page (Save, Off).
- **The sentence** is whole. Two halves joined in the code cannot be translated: a state inside a
  sentence is a sentence per state (`settings.web.key.set`, `….missing`).
- **A count** goes through `say_count!`: `rust-i18n` has no plural, so the two forms are two
  sentences, and which one a count takes is `sentences::is_one`, the rule a language brings.
- **A constant** cannot say a sentence, as the language is known only once the window runs: it is a
  function (`judge_quota()`), or the `say!` where it is shown.
- **It costs nothing to draw.** A view is drawn again at each change, and says its sentences again:
  one with no hole is lent by a table made once (no allocation, a lookup of its key), one with holes
  allocates what `format!` does. That is why the holes are filled by `sentences::filled` and not by
  the library's `t!`, which makes a text of each value first.
- **[test]** `tests/sentences.rs` refuses a sentence written in the code (`NOT_MOVED` is the pages
  that still have some, with how many: a number goes down with each one moved, never up), a key with
  no sentence, a hole the call does not fill, a sentence nobody says, and an allocation. The scans of
  `window_rules.rs` read each `say!` as the sentence it says.

## Accessibility: what a client is told, and how an agent drives the window

A screen reader, or an agent with a tool such as `agent-desktop`, reads the window through the
desktop's accessibility bus and acts in it without the pointer or the screen. GPUI tells it an
element only when it has an id **and** a role: a label alone is dropped. The kit's components say
theirs (its README, "What an accessibility client is told"); what the window draws itself goes
through `crates/flottille-window/src/a11y.rs`:

- **a text that is read** is `.reads(text)`, whole however much of it is drawn. A block that only
  holds others and needs a name is a `Role::Group` with its label (a request's card, a question);
- **a label a client is not told** is `.noted(text)`: what the element is in says these words
  already, or they are kept from it (a one-time code). A label with no role, `noted` aside, is
  refused by `window_rules.rs`;
- **what is clicked** is `.aria_label(name).presses(f)` in place of `.on_click(f)`: a client's
  click runs `f`, never GPUI's own answer, a press at the middle of the element, which may be
  scrolled out of sight. On the page it does nothing while a dialog or a list is open;
- **a message** is an article named by its author (`You`, the bot, the provider), whose last label
  is its whole text. A long reply is several items of the list: the first one drawn is the article
  (`a11y::article`), so that a page at its end still gives the reply from its first word;
- **a state is told once**, by its icon (`StateIcon`), not again by the pill or the words beside it;
- **a field** is `TokenField::label(..)` or `text_input(..)` around gpui-kit's `Input`, which says
  nothing of itself. The fields of the settings' forms are not told yet. A secret is never told: a
  masked field gives no text;
- **the option the keyboard is on**, in a group that holds the focus itself, is
  `.when(on && focus.is_focused(window), |d| d.aria_active_descendant())`: one at most in the
  window. Marked without the focus, those of several groups count at once when the focus is on the
  dialog around them: a debug build panics, a release one tells the last. **[test]**
  `window_rules.rs`;
- **two elements with a role never have the same ids above and on them**: a debug build panics on
  the second once a client is attached. `window_accessibility.rs` goes through the pages with one.

The scenarios are in `crates/flottille/tests/window_accessibility.rs`, over a platform with a
client attached (`tests/kit_common/client.rs`): GPUI's own test platform builds no tree.

### Driving the window

This is for an agent that checks or uses the window **at the user's request**, in a session in
Full: in Ask and Auto the gate refuses `agent-desktop` and its like. A click there is the user's
hand to the daemon, so **the user's answers stay the user's**. For its own session or any other,
such an agent never clicks Allow or Deny, never changes the mode, and never touches the vault's
cards.

**Hold one listener for the length of the work.** Since at-spi2-core 2.61 the desktop turns
accessibility off when the last client's event listener leaves the bus, and the window leaves the
bus with it. A command-line client that listens only while a command runs finds the window with its
first command and loses it after. The window does not hold a listener itself: it would switch
accessibility on for the whole desktop. A small process that does, stopped once the work is done
(Python with PyGObject):

```python
import time
from gi.repository import Gio, GLib

bus = Gio.bus_get_sync(Gio.BusType.SESSION)
address = bus.call_sync("org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus", "GetAddress",
                        None, None, 0, -1, None).unpack()[0]
flags = (Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT
         | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION)
a11y = Gio.DBusConnection.new_for_address_sync(address, flags, None, None)
a11y.call_sync("org.a11y.atspi.Registry", "/org/a11y/atspi/registry", "org.a11y.atspi.Registry",
               "RegisterEvent", GLib.Variant("(sass)", ("object:state-changed:active", [], "")),
               None, 0, -1, None)
while True:
    time.sleep(3600)
```

Then, in another terminal, each command sees the window, which is named `Flottille`:

```
agent-desktop list-windows --app flottille
agent-desktop snapshot --app flottille        # the tree, a ref for each element
agent-desktop click @<snapshot>:<element>     # a session's row, a bot's row
```

What AT-SPI does not carry, on Linux: that a button is disabled or something unfolded, a row's
menu, and **setting a field's text**. The composer is read there but not written: without the
keyboard, which would take the user's focus, a message is sent with the command line
(`flottille agent send`, `flottille bot send`) and its answer read in the window. That is for an
agent run outside Flottille: one of Flottille's is refused `flottille` in every mode, and writes
to another session with its own tools. A
conversation's list draws only what is in view: older messages are told once they are
scrolled to.

## Pitfalls

- **The first frame is drawn before the daemon answers**, so what the daemon owns and the window
  needs at once is copied into a file of the window's (`look.rs`: the theme, `window-appearance.json`
  in the state folder). It is applied before the window opens with reduced motion on for that one
  call (`App::set_reduce_motion`), because the kit's `appear` cross-fades from its default palette
  over `COVER`; the daemon's answer then finds the choice already made and changes nothing. A test
  that starts the window with `flottille_window::start(env, Some(memory), cx)` draws as the program
  does; `init_with` alone starts from the kit's default.

- `use gpui_kit::prelude::*` brings `ParentElement`, `StatefulInteractiveElement`, `AppContext`,
  `FluentBuilder`; `h_flex`/`v_flex` are in `gpui_kit::base`. `.on_click` needs an `.id(..)`.
  Do not name your root view `App`.
- Icons need `.with_assets(...)`, or icon buttons render as empty squares.
- In a scrolling `v_flex`, children with a fixed height shrink: add `.flex_none()`. Rows of a
  `uniform_list` do not stretch: `.w_full()`. Rounded images: put `.rounded(..)` on the `img`
  itself.
- An `absolute` layer with buttons lets clicks through to what is below: `.occlude()`.
- GPUI Fast draws every `deferred` layer in one list sorted by priority, a layer opened from inside
  another included: a list nested in a dialog with a lower priority is drawn under the dialog. The
  window's priorities live in `gpui_design_system::layer` (dialog, list, toast); a new floating
  layer takes one there (a pull request in the kit), never a number of its own.
- A path cut by its frame is copied whole by a "Copy the path" icon button beside it (the edit
  card and the file steps), with a `Toast::success`: the click is the button's own
  (`cx.stop_propagation()`), it neither opens the card nor folds the steps. GPUI wraps a long
  unbroken word (a path, a hash) at any character by itself, so a toast keeps it inside; a
  `whitespace_nowrap` text (a tooltip) must be broken by hand.
- A text view sets the I-beam over its own lines only, so a pointer crossing the gap between two
  paragraphs (or two views) flickers between I-beam and arrow. A selectable text sits in a
  `text_region(id)`, one region that keeps the I-beam from its first line to its last.
- A reply's fenced code block gets its Copy button from the text view's `code_block_actions`
  (`session.rs`, `code_actions`), which puts the block's text as shown on the clipboard. Giving a
  view actions makes it stop drawing the block's language, so the window draws it beside the
  button; the block's right padding keeps its lines clear of the button. A shell block of an agent's
  reply is a Markdown piece of its own (#2445, `run_block.rs`, `cut`), out of the list it is in too,
  so that its foot unfolds under it on the same ground: Copy, then Run, and the commands not started
  dimmed by the piece's highlighter.
- A reply's fenced code block whose info string names a known language is coloured (#1806,
  `highlight.rs`) through the text view's `code_block_highlighter`, in the kit's `Syntax` inks.
  The view asks for a block's colours where it draws it, on the main thread, and reuses them
  while the highlighter is the same `Arc`: each `MarkdownPiece` keeps one, made again only when
  the inks, the count of highlights made or its text while it arrives change. A block not
  highlighted yet is plain and is highlighted once on a background task, kept by language and
  text; the pieces that showed it are then notified, and its colours fade in from the block's ink
  over `HOVER`. A block past `MOST` bytes, of another language, or whose fence is still open in a
  reply still arriving stays plain.
- A reply's ` ```mermaid ` fence (any case) is drawn as a diagram (#1731), in the conversation
  only. gpui-base parses a full replacement of 4 KiB or less on the main thread, plugins
  included, so the `MarkdownPlugin` (`drawn_blocks.rs`) only notes the block: its source, and
  whether its fence ended (its marks, or its list item or quote). The drawing is made where the
  block is drawn, on a background task, and kept by source and colours (`Diagrams`, a global of
  the last 64 sources): a parse, a frame or another session with the same diagram reads it, and a
  theme that changes keeps the old drawing in sight until the new one comes. The plugin's parser
  revision never changes, and only a piece whose text holds a mermaid fence is given the plugin,
  so no other piece is parsed again for it. `diagram.rs` alone knows the renderer, merman
  (`svg`, `layout-dagre` and the flowchart, sequence, state, class, ER and pie kinds; no ELK, no
  export, no system font): Mermaid's `base` theme with the window's colours as its variables (the
  target palette), the `resvg_safe` pipeline (no `<foreignObject>`), the labels measured with the
  window's Figtree as GPUI's text system gives it (`Face`, a host measurer), an SVG at twice its
  size since GPUI rasterises an SVG at its own, drawn by `img()` through the resvg GPUI already
  has. merman writes and reads no file. A source over 12 KB or 400 lines stays its source with the
  reason; merman's interactive limits (a nesting deeper than 256, too many edges, too much layout
  work) and a deadline of 3 s, which cancels the drawing, give theirs. The
  block is the kit's `DrawnBlock` (Diagram | Source, copy, open larger in the picture viewer, the
  source while the fence is open or the drawing is made, the reason when it cannot be drawn). The
  drawing Flottille gives it (`<id>-view`, `<id>-picture`) is its own size narrowed to the card down
  to `READABLE` (12/13: the diagram's 13 px text at the code text's 12), its height following by
  its aspect ratio, in a frame of at most `TALLEST` (480 px) that scrolls: a tall diagram scrolls
  in the card, never shrunk to it. The picture viewer reads an SVG's own size from its view box
  (`diagram::size`), opens it fitted, zooms by steps, Ctrl and the wheel and a pinch around the
  pointer (`anchor`, from the body's middle), says its scale, and pans with the arrows over `PANEL`
  (`glide`).
- A reply's ` ```chart ` fence (any case) is a chart (#1732), another `Kind` of the same plugin.
  `chart.rs` reads its JSON where the block is drawn (it is cheap: no task, no cache), and refuses
  with a reason anything beyond `type` (bar or line), `title`, `unit`, `x` and `series`
  (`name`, `values`, one per label), a bar chart of more than one series (gpui-component's
  `BarChart` draws one), more than six lines, 200 labels or 12 KB. The drawing is the kit's
  `Chart` (gpui-component's charts, their data drawing in over `COVER` and their hover over
  `HOVER`) with its legend, the second face the kit's `ChartTable`, and copy copies the table as
  tab-separated lines (`ChartData::text`).
- Keys: GPUI tries key bindings first, then `on_key_down` from the root down, then gives the
  character to the input. A global shortcut on Space or `/` on the root swallows typing: check
  first whether the input has focus.
- Focus given while building a view is taken back by a root built after it: defer with
  `cx.defer_in(window, …)`.
- A transition is exactly 0 on the first frame of an opening: test the target state too.
- `rgb()` is not `const`: a theme is a set of functions.
- A window without focus is capped at about 30 frames per second
  (`WindowOptions::inactive_frame_interval`).
- `App::on_window_closed` differs between GPUI and GPUI Fast: close the app from
  `Window::on_window_should_close`.

## Testing without a screen (mandatory: never open a window on the user's screens)

- Logic and views: GPUI's own test platform (`TestAppContext`, `add_window_view`,
  `simulate_click`, `executor().advance_clock(..)`, `run_until_parked()`), no window at all. This
  is what CI runs.
- A real window, for screenshots or measurements: a nested headless compositor, never the user's
  session: `weston --backend=headless --renderer=gl --xwayland --shell=kiosk --fake-seat` in its
  own `XDG_RUNTIME_DIR`, the app started with only `DISPLAY=:N` of that Weston (no
  `WAYLAND_DISPLAY`, no session bus: use a private `dbus-daemon` with a config file that has no
  service directories, or the desktop portal attaches to the real session). Plain
  `weston --backend=headless` without Xwayland has no `wl_seat` and GPUI panics. Input by XTEST,
  captures with `weston-screenshooter`. Never kill test processes by pattern (`pkill -f`): keep
  their PIDs.
- Measure on a quiet machine and note the load; a run under load varies threefold.
