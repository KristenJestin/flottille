# The face's fixture

A bot's face (`docs/bots.md`, "Its face") is drawn by the window's code alone
(`crates/flottille-window/src/face`). Another program shows it in one of three ways, from the
cheapest:

- **As data**: `flottille bot list --json` and `bot show --json` give each bot's `appearance` (its
  kind, head, colour and mouth) and its `expression` now, by the window's own mapping;
  `flottille watch` says each change of it as `bot.state` (`docs/protocol.md`, "The bot methods";
  `docs/events.md`).
- **As a still**: `flottille bot face <bot> [--size <px>] [--expression <e>] [--svg | --png]`
  writes the face's resting frame, drawn by the window's geometry (`docs/cli.md`). A tile, a
  launcher's icon or a notification needs no port.
- **Alive** (blinks, its life at rest, changes of expression): the program ports the face once and
  checks its port against **the fixture** of the version it talks to. The fixture is
  `crates/flottille-window/src/face/phone.txt`, attached to every release as
  `face-fixture-<version>.txt` (`docs/releases.md`). The window makes it and is held to it
  (`face/phone.rs`); the phone's port is held to the same file (`FaceFixtureTest`), and an outside
  client does what that test does.

## The file

Plain text, UTF-8, one record a line, its words separated by one space. The first word of a line
is its kind; a client that meets a kind this page does not list reads a fixture newer than its
port.

| Kind | What the line holds |
|---|---|
| `#` | A comment: how the file was made. Skipped. |
| `h` | The heads a bot's look names, in order: `h squircle dome pill …`. Their place in this list is a head's number. |
| `c` | The palette a face's colour is taken from, each as `<name>:<rrggbb>`, the window's shade of it: `c grey:8b8f98 red:e5534b …`. |
| `f` | A few free colours and the shade the rule gives each (below), as `<rrggbb>:<r>,<g>,<b>`: `f 7b4fd6:123,79,214 12ab34:21.857…,207.642…,63.142… …` (a colour inside the band is its own shade). |
| `e` | What a bot's face shows for its state, one line for each of its inputs: `e <state> <waiting> <thinking> <launched> <expression>`, `<state>` `working`, `at_rest`, `offline` or `-` (not read yet), then `1` or `0` for a question of its waiting for the user, its turn streaming a thought and a session it launched working (`flottille_core::bot::face_expression`, `docs/bots.md`, "Its face"). |
| `n` | One number or table of the model, by name: `n <key> <value>…`. |
| `s` | A scenario: `s <name> <field>=<value>…`, followed by its frames. |
| `d` | One frame of the scenario above: `d <scenario> <k> <value>…`, `k` counting from 0. |

### Units

Lengths are in the units of the head's square, 32 a side, x to the right and y down; a face is
shown through the window `VIEW` (`left top side`, beyond the square, for the hop and the sway),
so that a face of `p` pixels has `p / VIEW[2]` pixels a unit. Times are in seconds, angles in
degrees, colours in 0–255 sRGB, opacities and shares 0–1. Booleans are `1` or `0`, and an optional
value is two numbers, `1 v` when present, `0 0` when not. Numbers are written as Rust's `f64`
`Display` writes them (the shortest that reads back the same).

### `n`: the model

Every constant of the model is a line, and so is every table built from the model's types, in
this order:

- **Scalars and tables by their constant's name** (`CHANGE`, `BLINK_CLOSE`, `FUME_EVERY`,
  `VIEW`, `EYE_INK`, `REST`, the glint's `AT`, `RADIUS`, `FIT_*`, `MOUTH_BASE`, `DONE`…): the
  value, or the table's values in their order.
- **`done.<candidate>`**: each candidate of done's face with a mouth (`settled`, `exhale`,
  `squint`, `nod`; `n DONE` is the index of the one in use).
- **`head.<head>`**: the head's kind (0 superellipse, 1 stadium, 2 rounded polygon, 3 egg, 4 bean,
  5 eared, 6 cloud), its own parameters, then `cx cy eyes_y spread base mouth_y`;
  **`head.<head>.outline`**: its outline, `x y` pairs.
- **`eye.<eye>`**: `rx ry`, the upper lid (optional), its slope, the lower lid (optional), of the
  eight eyes (`round`, `wide`, `soft`, `focus`, `sad`, `angry`, `happy`, `sleep`);
  **`eye.<eye>.outline.<lid>`**: its outline with the lids open (`1`) and at `0.85`.
- **`expression.<expression>`**: its eye (by its place in the list above), the stroke's weight, its
  look (`yaw pitch roll gx gy bob hx sx sy drop load`), its idle life (by its place in `breathe
  ponder scan ask none wave sway tremble fume glance`), its blinks (`1 from to double`, or `0 0 0
  0`), then `alpha grey glint calm`.
- **`mouth.<expression>`**: the mouth's shape (`w curve tilt top bottom wave freq phase`),
  `weight alpha`, then its motion: a number (0 breathe, 1 purse, 2 mutter, 3 pop, 4 still, 5 ride,
  6 wobble, 7 clench, 8 settle) and its parameters; **`mouth.<expression>.outline`**: its band.
- **`change.<from>.<to>`**: how long a change between two expressions lasts.
- **`detail.<size>`**: each size's tuning (`mini`, `tiny`, `small`, `medium`, `large`): `eye spread
  weight gain lid glint glint2 mouth mouth_wave`.

### `s` and `d`: the scenarios

A scenario's fields:

| Field | Meaning |
|---|---|
| `seed` | The name the face's randomness is seeded from: its 32-bit FNV-1a hash (`seed_of`). |
| `from`, `to` | The expression it starts with, and the one it changes to. |
| `head`, `size` | Its head, and its size by name. |
| `alive` | `1` with its idle life (a page's header), `0` still (a row). |
| `mouth` | `1` with a mouth from the start. |
| `pre` | Frames drawn every 0.2 s from 0 before the change, not written. |
| `fine`, `coarse` | Frames drawn after the change, `fine` every 0.05 s then `coarse` every 0.4 s, each written. |
| `head2`, `colour2`, `mouth2` | When given: the head, the colour (`r,g,b`) and the mouth (`1`, `0`) it changes to at the same time. |
| `free2` | When given: a free colour (`rrggbb`) it changes to at the same time, in the rule's shade. |

Each face starts in teal (57, 197, 187). A frame's values, in order: the head's tilt, the face's
opacity, the blink, the head's colour (three); four points of the head where it is drawn (its
outline's points at 0, ¼, ½ and ¾ of its length); for each eye its fourth point, its middle point
and its number of points; the number of glints, the first one's first point and share (or `0 0
0`); the number of shimmer slices, the first one's first point and share (or `0 0 0`); the mouth's
number of points and opacity, then its first and middle points (or `0 0 0 0`).

## A free colour

A face's colour is a name of the palette (`c`), drawn in its shade, or any `#rrggbb`, drawn in the
shade one rule gives it, the same in every theme (`free_shade` in `face/model.rs`): its HSL
lightness `l` is held in the band `FREE_LIGHTNESS` (an `n` line), `l'` the nearest point of the
band to `l`. When `l'` is `l`, the shade is the colour itself. Otherwise each channel `v` (0–255)
becomes `(l' + (v / 255 − l) · k) · 255`, where `k` is `(1 − |2l' − 1|) / (1 − |2l − 1|)`, and 0
for a grey of lightness 0 or 1, so that the hue and the saturation stay.

## Checking a port

A port reads the fixture of the version it talks to and:

1. compares its heads and palette with `h` and `c`, and its shade of each free colour of `f`
   within `1e-9`;
2. compares each of its numbers with the `n` line of the same key, within `1e-9` of the larger of
   the value and 1, and fails on a constant of its own that has no line;
3. plays each `s` line as the window does (`play` in `face/phone.rs`): a face of that seed, head,
   size and expression, drawn `pre` times, changed, then drawn at each time of `fine` and
   `coarse`, and compares each frame with its `d` line, within `1e-7` of the larger of the value
   and 1, every `d` line drawn.

A change of the face is a change of the fixture: the window writes it again
(`FLOTTILLE_FACE_FIXTURE=write cargo test -p flottille-window --lib face::phone`), and each port
follows.
