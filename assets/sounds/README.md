# Flottille's sounds

The sounds a notification that rings can have (`docs/design.md`, §11), chosen in Settings,
Notifications:

- `soft-chime.wav`: the default, two low notes that swell in and fade;
- `glass.wav`: a glass tapped, high and thin;
- `pop.wav`: a bubble, one short note that rises;
- `bell.wav`: a small bell;
- `tick.wav`: a tick of a wooden clock.

They are made by [`make.py`](make.py) from sine waves alone, nothing sampled: they are Flottille's
own, under the licence of the repository (AGPL-3.0-only). Mono, 16 bits, 22.05 kHz, 0.6 second at
most, and quiet. The daemon embeds them (`crates/flottille/src/sounds.rs`); the script writes the
phone's copies too (`apps/android/app/src/main/res/raw/`).
