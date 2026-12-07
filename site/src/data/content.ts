/**
 * All page copy, by locale, so the components stay layout-only: the words are in
 * `copy/en.ts` and `copy/fr.ts`, the links in `links.ts`, the names listed as they
 * are in `product.ts`, the screenshots in `shots.ts`.
 *
 * Every claim maps back to Flottille's own documents, in the public repository:
 * `README.md`, `docs/design.md` (what Flottille is, the tree, the gate, the
 * window), `docs/tools.md`, `docs/workspaces.md`, `docs/forges.md`,
 * `docs/tickets.md`, `docs/cli.md`, `docs/releases.md` and `docs/vault.md`;
 * Specs, its amendments and Review come from `docs/extensions.md` and their
 * issues, the Next block from the milestones. Nothing here is promised beyond
 * what those say is built, but for what the Next block names as planned.
 */
import { en, type Copy } from './copy/en';
import { fr } from './copy/fr';
import type { Locale } from './i18n';

export type { Copy, Locale };

export const content: Record<Locale, Copy> = { en, fr };
