# Flottille's sounds

The sounds a notification that rings can have (`docs/design.md`, §11), chosen in Settings,
Notifications. Nobody here made them: they are others' work, given to the public domain (CC0-1.0,
<https://creativecommons.org/publicdomain/zero/1.0/>), which asks for no credit. Here it is.

| Files | From | Author | Licence |
|---|---|---|---|
| `zen-*`, `minimal-*`, `cinematic-*` | [uisfx](https://uisfx.com) | Yuki Capital | CC0-1.0 for the audio ([`uisfx-LICENSE-AUDIO`](uisfx-LICENSE-AUDIO)) |
| `kenney-*` | [Kenney](https://kenney.nl), as [soundcn](https://www.soundcn.xyz) distributes them | Kenney | CC0-1.0 |

**What was done to them**: mixed down to mono, resampled to 44.1 kHz, 16 bits, and their loudness
evened (about -18 dBFS), so that no choice is louder than another. Nothing else.

- **uisfx**: three families, **Zen** (the default), **Minimal** and **Cinematic**. Each has
  `notification`, `mention`, `info`, `success`, `complete`, `reaction`, `warning` and `error`, and all
  but Cinematic `receive`. With a family, each kind of notification has its own sound of it
  (`crates/flottille-core/src/notification_settings.rs`).
- **Kenney**: `notification-pop`, `success-chime`, `confirmation-001` and `-002`, `drop-002`,
  `pep-sound-1` to `-5`, `question-001` to `-004`, `select-003` to `-005`. `confirmation-002` is
  soundcn's `confirmation-003`: its own `-002` and `-004` are the same files as `notification-pop` and
  `success-chime`, and are not listed twice.

The daemon embeds the WAV files (`crates/flottille/src/sounds.rs`). The phone has each as an Ogg
Vorbis file of the same name, its `-` written `_` (`apps/android/app/src/main/res/raw/`).
