# The brand of Flottille

The mark is a boat, one drawing: a tall sail, a small one paler, a hull. In the app it is bare, in
the colour of the text. Outside, the application's icon stands on an orange ground. The SVGs of this
folder are the one source of the drawing; the rest is rendered from them by `tools/brand.sh` and
committed. To change the brand, edit the SVGs and run it again, then `tools/icons.sh` and
`apps/android/icons.sh`.

| Source | For |
| --- | --- |
| `mark.svg` | the boat alone, in `currentColor`: the window's top bar, the site's |
| `icon.svg` | the application's icon from 32 px up (the desktop, the installer, the site): a rounded square, the boat on the sea, the wave before its hull |
| `icon-small.svg` | the icon under 32 px (a tab, the tray, a small list): plain orange, the boat larger, no sea |
| `icon-macos.svg`, `icon-macos-small.svg` | the same two for macOS: the square takes 824 of 1024, over the system's shadow |
| `android-background.svg`, `android-foreground.svg` | the two layers of the phone's icon, on 108: the ground goes to the edge, the boat stays in the circle of 66 that no shape cuts |
| `android-monochrome.svg` | the phone's themed icon, and the sign of a notification: the boat alone |
| `screen.svg` | the scene, without words, on a transparent ground and held to the right, for pages that put a title beside it: the window's Agents column (the lead and the three sub-agents it started) and a request the lead forwarded, waiting for the user |
| `social-preview.svg` | the social preview of the repository (1280 by 640): the icon, the name, the tagline, and the window below them, zoomed out: its top bar, a session's conversation (a request, the lead's answer, the sub-agents it launched, a report folded) and the Agents rail, cut by the lower edge |
| `social-preview-fr.svg` | the same with the French tagline, for French pages |

The scene is drawn, not captured, with the window's palette and words, and invented projects only.
The card says what the window says for a request a sub-agent asked and its lead passed on: the
call, the lead's sentence ("The conversation forwards it: …") and who asked and who forwarded it.
A sub-agent never asks the user directly and never starts an agent of its own
(`docs/design.md` §5.1 and §7), so the scene shows neither.

The icon's colours: the ground `#ff7d4a`, the sea `#e8602c`, the boat white, its small sail at 60 %
(55 % in the mark, 50 % in one colour). The scenes have the window's (`crates/flottille-window/src/design.rs`).

## What is generated

`png/`: the icon at 16 and 24 pixels (from `icon-small.svg`), at 32, 48, 64, 128, 256, 512 and 1024,
`screen.png` (1600 by 1000), `social-preview.png` and `social-preview-fr.png` (1280 by 640).
`icon.ico` is Windows' icon (16 to 256), `icon.icns` macOS's. `tools/brand.sh` needs `rsvg-convert`
(librsvg) and `python3`, and draws the text with the window's fonts only, through a fontconfig made
for the run.

`png/social-preview.png` is uploaded by hand in the repository's settings on GitHub (Settings,
General, Social preview), as GitHub offers no other way.
