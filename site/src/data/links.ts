/** Where the page points: the repository, its releases and documents. The installer is in `install.ts`. */

export const repoUrl = 'https://github.com/KristenJestin/flottille';
export const releasesUrl = `${repoUrl}/releases`;
export const docsUrl = `${repoUrl}/blob/dev/docs`;

/** A link that leaves the site. */
export const isExternal = (href: string) => /^https?:\/\//.test(href);
