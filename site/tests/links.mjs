/* Internal links and redirects of the built site: `bun run test:links`.

   Reads dist/ (run `bun run build` first). Every internal href of every page
   must lead to a page or a file of dist/, as Cloudflare serves them: a page is
   an address with a trailing slash (/fr/ is dist/fr/index.html), a file is an
   address with its extension. Without the slash, Cloudflare answers with a
   redirect: it works, but it is not the address the site writes, so it fails
   too. An address that public/_redirects sends elsewhere (a redirect or a
   rewrite, such as /install) is fine as long as its target exists. Every
   target of public/_redirects must exist in dist/.

   A link with a fragment (/#install, #tree) must find that id in its page.
   Absolute links to the site itself (canonical, alternates) count as internal:
   the site is SITE_URL, as astro.config.mjs reads it, built with the same one.

   External links are not tested. */
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { extname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('..', import.meta.url));
const dist = join(root, 'dist');
const site = new URL(process.env.SITE_URL || 'https://flottille.kristenjestin.fr').origin;

if (!existsSync(dist)) {
  console.error('dist/ is missing: run `bun run build` first.');
  process.exit(1);
}

function* files(directory) {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) yield* files(path);
    else yield path;
  }
}

const isFile = (path) => existsSync(path) && statSync(path).isFile();

/* The file dist/ serves at an address (path only), or the reason it serves none. */
function resolveAddress(pathname) {
  const path = decodeURIComponent(pathname);
  if (path.endsWith('/')) {
    const page = join(dist, path, 'index.html');
    return isFile(page) ? { file: page } : { error: 'no page there' };
  }
  if (isFile(join(dist, path))) return { file: join(dist, path) };
  if (extname(path) === '') {
    if (isFile(join(dist, path, 'index.html'))) return { error: 'missing trailing slash' };
    if (isFile(join(dist, `${path}.html`))) return { file: join(dist, `${path}.html`) };
  }
  return { error: 'no file there' };
}

/* public/_redirects: `source target status`, sources and targets that may hold
   `*` or `:name`. */
const redirects = [];
const redirectsPath = join(root, 'public/_redirects');
if (existsSync(redirectsPath)) {
  readFileSync(redirectsPath, 'utf8')
    .split('\n')
    .forEach((text, index) => {
      const line = text.trim();
      if (!line || line.startsWith('#')) return;
      const [source, target] = line.split(/\s+/);
      redirects.push({ source, target, line: index + 1 });
    });
}

/* A pattern as a regular expression: `*` takes the rest, `:name` a segment. */
function patternToRegExp(pattern) {
  const escaped = pattern
    .replace(/[.+?^${}()|[\]\\]/g, '\\$&')
    .replace(/\*/g, '.*')
    .replace(/:[A-Za-z_]\w*/g, '[^/]+');
  return new RegExp(`^${escaped}$`);
}

/* Every address dist/ serves: pages by their folder, files by their name. */
const served = [];
for (const path of files(dist)) {
  const address = `/${relative(dist, path).split('\\').join('/')}`;
  served.push(address.endsWith('/index.html') ? address.slice(0, -'index.html'.length) : address);
}

const failures = [];

for (const { source, target, line } of redirects) {
  const where = `public/_redirects:${line}`;
  if (!target) {
    failures.push(`${where}: redirect without a target: ${source}`);
  } else if (/^https?:\/\//.test(target)) {
    continue;
  } else if (/[:*]/.test(target)) {
    /* A target with a placeholder cannot be looked up: some page must match. */
    const matcher = patternToRegExp(target.split('?')[0]);
    if (!served.some((address) => matcher.test(address))) {
      failures.push(`${where}: no page of dist/ matches the target ${target} of ${source}`);
    }
  } else {
    const { error } = resolveAddress(target.split(/[?#]/)[0]);
    if (error) failures.push(`${where}: target ${target} of ${source}: ${error}`);
  }
}

const redirected = redirects.map(({ source }) => patternToRegExp(source));

/* The ids of a page, read once. */
const idsOf = new Map();
function ids(file) {
  if (!idsOf.has(file)) {
    const html = readFileSync(file, 'utf8');
    idsOf.set(
      file,
      new Set(
        [...html.matchAll(/\sid=(?:"([^"]*)"|'([^']*)'|([^\s>]+))/g)].map(
          (m) => m[1] ?? m[2] ?? m[3],
        ),
      ),
    );
  }
  return idsOf.get(file);
}

let pages = 0;
let links = 0;
for (const path of files(dist)) {
  if (extname(path) !== '.html') continue;
  pages += 1;
  const page = relative(root, path);
  const lines = readFileSync(path, 'utf8').split('\n');
  lines.forEach((text, index) => {
    for (const match of text.matchAll(/\shref=(?:"([^"]*)"|'([^']*)'|([^\s>]+))/g)) {
      let href = match[1] ?? match[2] ?? match[3];
      if (href.startsWith(`${site}/`) || href === site) href = href.slice(site.length) || '/';
      const where = `${page}:${index + 1}: ${href}`;
      if (href.startsWith('#')) {
        /* A section of the same page. */
        links += 1;
        const id = decodeURIComponent(href.slice(1));
        if (id && !ids(path).has(id)) failures.push(`${where}: no id ${id} in the page`);
        continue;
      }
      /* External addresses, mailto:, tel:. */
      if (!href.startsWith('/') || href.startsWith('//')) continue;
      links += 1;
      const [pathname] = href.split(/[?#]/);
      const fragment = href.includes('#')
        ? decodeURIComponent(href.slice(href.indexOf('#') + 1))
        : '';
      const { file, error } = resolveAddress(pathname);
      if (error) {
        if (!redirected.some((matcher) => matcher.test(pathname)))
          failures.push(`${where}: ${error}`);
        continue;
      }
      if (fragment && extname(file) === '.html' && !ids(file).has(fragment)) {
        failures.push(`${where}: no id ${fragment} in ${relative(root, file)}`);
      }
    }
  });
}

if (failures.length) {
  for (const failure of failures) console.error(failure);
  console.error(`\nLinks: ${failures.length} problem(s) in ${pages} pages.`);
  process.exit(1);
}
console.log(
  `Links: ok (${links} internal links in ${pages} pages, ${redirects.length} redirects).`,
);
