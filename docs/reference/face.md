# A bot's face in another program

A bot's face (`docs/bots.md`, "Its face") is one model (`crates/flottille-face`), painted by the
window (`crates/flottille-window/src/face`) and by the phone, which has no model of its own. Another
program shows it in one of four ways. **The first needs no port and nothing to compute**, and is the
one to take:

- **Alive, played**: `flottille bot face <bot> --sheet <file.png> [--expression <e>] [--size <px>]
  [--scale <n>] --json` writes the face's pictures in one PNG and says which to show, for how long
  ("Alive, with no port", below).
- **As data**: `flottille bot list --json` and `bot show --json` give each bot's `appearance` (its
  kind, head, colour, mouth, eyes, top, mark and temper) and its `expression` now, the daemon's one answer, which the
  window and the phone show too and no client computes;
  `flottille watch` says each change of it as `bot.state`, and what plays over it as
  `bot.reaction` (`docs/protocol.md`, "The bot methods"; `docs/events.md`). **A face says its state
  by its expression and its moves alone**: draw nothing but the head, the eyes, the mouth and what its
  look wears, which says who the bot is, never what it does. An expression the program does not know
  is shown as a face it knows, and a name it does not know of the rest draws nothing.
- **As a still**: `flottille bot face <bot> [--size <px>] [--expression <e>] [--svg | --png]`
  writes the face's resting frame, drawn by the window's geometry (`docs/cli.md`). A tile, a
  launcher's icon or a notification needs no port.
- **Alive, ported** (all of its acts, changes of expression, reactions): the program ports the face once and
  checks its port against **the fixture** of the version it talks to; the prototype
  (`docs/research/face.html`, one page with no dependency) is the drawing itself, its acts (`WAYS`,
  `WRITTEN`) the ones to port. The fixture is
  `crates/flottille-face/src/phone.txt`, attached to every release as
  `face-fixture-<version>.txt` (`docs/releases.md`). The crate makes it and is held to it
  (`phone.rs`), and an outside client does what "Checking a port" says.

**The fixture is the face of before** (`docs/bots.md`, "Two drawings"), which the phone draws until #2717: a
port of it is not the window's face any more. What a bot may wear, its eyes and its temper are not in it: a
port draws the face without them. The faces of before are held to their drawing by
`crates/flottille-face/src/worn.txt`, the new ones by `redrawn.txt` beside it: the box and the area of every
shape of some 240 faces, as the validated prototype draws them.

## Alive, with no port

A program asks for a sheet (`docs/cli.md`, `flottille bot face`), cuts its pictures and plays its
**scenes**: a few short things the face does in that expression, each from picture 0, the face at
rest, back to it, so that any may follow any other. The answer says how to draw them by chance, as
the window does, so that the face is never twice the same. This is the whole player:

```
show picture 0
scene = scenes[0]                                  # what the expression comes with
repeat:
    speed = a random number from tempo[0] to tempo[1]
    for each {image, ms} of scene.play:
        show picture image, for ms * speed milliseconds
    if not loops: stop                             # picture 0 stays
    wait a random time from pause[0] to pause[1]   # picture 0 stays: nothing to draw
    others = the scenes but this one               # never the same twice in a row
    scene = one of others, by chance, each as likely as its weight
```

- **A weight of 0** is a scene that is only the first: what a face does as the expression comes
  (`error`, `blocked`), never drawn again.
- **Each face draws its own chances**, so that two of them never move together.
- **the expression to ask for** is the bot's own (`expression` of `bot list --json`, each change of
  it said by `bot.state`). Every one has a sheet, `offline` too: it is still in the window, so its
  sheet is one picture and one scene played once, with nothing special to do. An expression is played for
  as long as it is the bot's: at the next `bot.state` that says another, that one takes its place,
  from its first scene.
- **a reaction plays over it, once**: `bot.reaction` says `done` or `error`, a moment and not a
  state. Play the first scene of its sheet and no more, then go to the bot's `expression` **then**:
  the last `bot.state` said, which may have come while the reaction played, not the one it
  interrupted. `asking` and `offline` do not wait for its end, and no reaction plays over them.
- **keep the sheets**: on one machine, one version of Flottille gives the same bytes for the same
  look, expression, size and scale. Ask again when the program starts, at `bot.updated` (which says
  every change of a look; that of a bot of another machine says its `machine`), and when Flottille's
  version changes.

What a face does there is written once for each expression (`told.rs`), out of the acts of its life:
**all that the window plays of it** by one of its ways, each temper its own at rest and at work.
Three things are left to the window. An unread message's rocking at full swing and its huff, two long
quick acts, would take the sheet past its bound. Its peek goes under the edge of a picture, which
would cut it. And a bot nobody gave a temper says its line at one pace, where the window has five, and
never sneezes at work.

Played so, a face is still at least two thirds of the time over a while, moves at 30 pictures a
second at most, and has 220 pictures at most (about 5 MB in memory at 76 px: a program that finds it
too much asks for a smaller `--size`). A face that would leave its picture hops lower, sinks less or
sways less, so that no edge cuts it. A change from one expression to another is not in them: the
program goes from one resting face to the other as it likes.

**A face asleep costs little**, for bots that sleep most of the time: it breathes as often as in the
window, a picture of a breath stays a seventh of a second, and only the start of a snore, one scene
in twelve, is quicker than ten a second. One draws two pictures a second on average, six side by
side thirteen.

**A program written for the first answer**, which had one `play` for the whole expression, changes
this:

1. `play` is no longer at the top: it is in each of `scenes`, its entries (`image`, `ms`) as before.
2. Play `scenes[0].play` first, its times multiplied by a number drawn in `tempo`.
3. At its end, instead of starting again, wait a time drawn in `pause` (milliseconds) and draw
   another scene by its `weight`, never the one just played.
4. `loops` false (`done`, `offline`) still means once: `scenes[0]`, then stop. `error` as a reaction is its
   `scenes[0]` too, no longer "until picture 0 comes back".
5. Exit code 4 ("no sheet") no longer comes: every expression has its sheet. Nothing else changes:
   `width`, `height`, `columns`, `frames`, `expression`, `loops`, the PNG and when to ask again. A
   sheet kept from before is asked for again.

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
| `n` | One number or table of the model, by name: `n <key> <value>…`. |
| `a` | The acts an expression lives by: `a <expression> <every from> <every to> <first> <start> <act>:<weight>…`, one act every so many seconds, the first `first` seconds after its change ended, `start` (`none`, or an act) opening it. Unread has none: its acts are weighed by how far it is in its crescendo. |
| `l` | The acts a seed gives: `l <expression> <seed> <when>:<act>.<way>…`, a face of that expression from its start, on a frame of 1/20 s, over two minutes (eleven for unread), each act with when it began and which of its ways it was played, from 1 (the act alone for one written on the spot). |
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

- **Scalars and tables by their constant's name** (`CHANGE`, `BLINK_CLOSE`, `TIRED_AFTER`,
  `VIEW`, `EYE_INK`, `REST`, the glint's `AT`, `RADIUS`, `FIT_*`, `MOUTH_BASE`…): the
  value, or the table's values in their order. `DONE` is done's face: `squash puff_at puff_for
  puff_w puff_h squint squint_at squint_in nod_at nod_for nod_pitch nod_bob`.
- **`head.<head>`**: the head's kind (0 superellipse, 1 stadium, 2 rounded polygon, 3 egg, 4 bean,
  5 eared, 6 cloud), its own parameters, then `cx cy eyes_y spread base mouth_y`;
  **`head.<head>.outline`**: its outline, `x y` pairs.
- **`eye.<eye>`**: `rx ry`, the upper lid (optional), its slope, the lower lid (optional), of the
  nine eyes (`round`, `wide`, `ease`, `keen`, `focus`, `sad`, `stuck`, `happy`, `sleep`);
  **`eye.<eye>.outline.<lid>`**: its outline with the lids open (`1`) and at `0.85`.
- **`expression.<expression>`**: its eye (by its place in the list above), the stroke's weight, its
  look (`yaw pitch roll gx gy bob sy drop squint left right`, the last two each eye moved up or
  down), its blinks (`1 from to double`, or `0 0 0 0`), then `alpha grey glint calm`.
- **`mouth.<expression>`**: the mouth's shape (`w curve tilt top bottom wave freq phase`),
  `weight alpha`, then its motion: a number (0 still, 1 follow, 2 pop, 3 wobble, 4 clench,
  5 settle) and its parameters; **`mouth.<expression>.outline`**: its band.
- **`change.<from>.<to>`**: how long a change between two expressions lasts.
- **`detail.<size>`**: each size's tuning (`mini`, `tiny`, `small`, `row`, `medium`, `large`: 14, 16,
  22, 36, 40 and 128 px): `eye spread weight gain lid glint glint2 mouth mouth_wave`.

### `s` and `d`: the scenarios

A scenario's fields:

| Field | Meaning |
|---|---|
| `seed` | The name the face's randomness is seeded from: its 32-bit FNV-1a hash (`seed_of`). |
| `from`, `to` | The expression it starts with, and the one it changes to. |
| `age` | When given: how many seconds before the change `to` began (a message that came before it was shown). |
| `react` | In place of `to`: the reaction it plays over `from`, which it goes back to. |
| `head`, `size` | Its head, and its size by name. |
| `mouth` | `1` with a mouth from the start. |
| `pre` | Frames drawn every 0.2 s from 0 before the change, not written. |
| `fine`, `coarse` | Frames drawn after the change, `fine` every 0.05 s then `coarse` every 0.4 s, each written. |
| `head2`, `colour2`, `mouth2` | When given: the head, the colour (`r,g,b`) and the mouth (`1`, `0`) it changes to at the same time. |
| `free2` | When given: a free colour (`rrggbb`) it changes to at the same time, in the rule's shade. |

Each face starts in teal (57, 197, 187). A frame's values, in order: the head's tilt, the face's
opacity, the blink, the head's colour (three); four points of the head where it is drawn (its
outline's points at 0, ¼, ½ and ¾ of its length); for each eye its fourth point, its middle point
and its number of points; the number of glints, the first one's first point and share (or `0 0
0`); the mouth's number of points and opacity, then its first and middle points (or `0 0 0 0`).

A face is filled back to front: the head, the eyes, the glints, the mouth. One that is not opaque
(offline) is as dim as a whole: its eyes and its mouth are cut out of its head before they are
filled, not laid over it.

## A free colour

A face's colour is a name of the palette (`c`), drawn in its shade, or any `#rrggbb`, drawn in the
shade one rule gives it, the same in every theme (`free_shade` in `model.rs`): its HSL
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
3. gives each `l` line its acts, by drawing a face of that expression and seed every 1/20 s;
4. plays each `s` line as the window does (`play` in `phone.rs`): a face of that seed, head,
   size and expression, drawn `pre` times, changed, then drawn at each time of `fine` and
   `coarse`, and compares each frame with its `d` line, within `1e-7` of the larger of the value
   and 1, every `d` line drawn.

A change of the face is a change of the fixture: the crate writes it again
(`FLOTTILLE_FACE_FIXTURE=write cargo test -p flottille-face phone::`), and each port
follows.
