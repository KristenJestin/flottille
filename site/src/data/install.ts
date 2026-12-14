/**
 * The short install addresses the site serves, `/install` and `/install/<channel>`, for
 * `curl -fsSL <site>/install/beta | sh`.
 *
 * The installer stays one script, `install.sh` in Flottille's repository: what the site serves
 * is a few lines that download it from the `dev` branch and run it with the channel. Its
 * arguments, channels and behaviour are documented there (`docs/releases.md`).
 */
import { repoUrl } from './links';

/** The channels a short address can name. `install.sh` also has `alpha`, which needs a branch. */
export type Channel = 'stable' | 'beta';

/**
 * The channel `/install` gives. The first stable release (v0.1.1) is out, so `/install` gives
 * the stable. `/install/beta` still gives the beta, and `/install/stable` is an explicit alias.
 */
export const defaultChannel: Channel = 'stable';

/** The real installer, as `curl` downloads it, and as a reader opens it on GitHub. */
export const installerUrl =
  'https://raw.githubusercontent.com/KristenJestin/flottille/dev/install.sh';
export const installerPage = `${repoUrl}/blob/dev/install.sh`;

/** The address of a channel's script on the site (`/install` for the default one). */
export const installPath = (channel?: Channel) => (channel ? `/install/${channel}` : '/install');

/** The one-line command for an address of the site. */
export const installCommand = (site: URL | undefined, channel?: Channel) =>
  `curl -fsSL ${new URL(installPath(channel), site).href} | sh`;

/**
 * The script served at an address: POSIX `sh`, every line of it inside `main`, called on the
 * last line, so that a download cut short runs nothing.
 */
export const installScript = (address: string, channel: Channel) => `#!/bin/sh
# Installs Flottille, ${channel} channel, into ~/.local/bin, without root:
#   curl -fsSL ${address} | sh
# This only downloads Flottille's installer, install.sh of the dev branch of
# ${repoUrl}, and runs it with --channel ${channel}.
# Arguments given after \`sh -s --\` go to it as well. Read it first:
#   ${installerPage}
set -eu

main() {
  command -v curl >/dev/null 2>&1 || {
    echo "install: curl is needed" >&2
    exit 1
  }
  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  curl -fsSL -o "$work/install.sh" -- "${installerUrl}" || {
    echo "install: cannot download ${installerUrl}" >&2
    exit 1
  }
  sh "$work/install.sh" --channel ${channel} "$@"
}

main "$@"
`;
