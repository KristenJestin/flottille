/* The short install addresses of the built site: `bun run test:install`.

   Reads dist/ (run `bun run build` first). For /install and /install/beta:
   public/_redirects serves its built script there, public/_headers gives it a
   text type, `sh -n` parses the script as it is built, and it runs Flottille's
   install.sh with the right channel. It never runs a script: `sh -n` only reads.
   What Cloudflare serves at these addresses is checked by hand with
   `bun run preview` (README, Install). */
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('..', import.meta.url));
const dist = join(root, 'dist');
const site = new URL(process.env.SITE_URL || 'https://flottille.kristenjestin.fr').origin;
const installer = 'https://raw.githubusercontent.com/KristenJestin/flottille/dev/install.sh';

/* Each short address, the file built for it, and the channels it may give.
   /install gives the stable (defaultChannel in src/data/install.ts).
   /install/stable is an explicit alias for the stable channel.
   /install/beta always gives the beta. */
const addresses = [
  { address: '/install', file: '/install.sh', channels: ['stable'] },
  { address: '/install/stable', file: '/install/stable.sh', channels: ['stable'] },
  { address: '/install/beta', file: '/install/beta.sh', channels: ['beta'] },
];

if (!existsSync(dist)) {
  console.error('dist/ is missing: run `bun run build` first.');
  process.exit(1);
}

const read = (path) => (existsSync(path) ? readFileSync(path, 'utf8') : '');
const lines = (text) =>
  text
    .split('\n')
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith('#'));

const rewrites = lines(read(join(root, 'public/_redirects'))).map((line) => line.split(/\s+/));

/* public/_headers: a path on its own line, its headers indented below it. */
const headers = new Map();
let path;
for (const text of read(join(root, 'public/_headers')).split('\n')) {
  if (!text.trim() || text.trim().startsWith('#')) continue;
  if (!/^\s/.test(text)) {
    path = text.trim();
    headers.set(path, []);
  } else if (path) {
    headers.get(path).push(text.trim().toLowerCase());
  }
}
const textType = (address) =>
  [...headers].some(
    ([pattern, values]) =>
      new RegExp(`^${pattern.replace(/[.+?^${}()|[\]\\]/g, '\\$&').replace(/\*/g, '.*')}$`).test(
        address,
      ) && values.some((value) => /^content-type:\s*text\/(plain|x-shellscript)\b/.test(value)),
  );

const failures = [];
for (const { address, file, channels } of addresses) {
  const fail = (message) => failures.push(`${address}: ${message}`);
  const rewrite = rewrites.find(([source]) => source === address);
  if (!rewrite) fail('no rule in public/_redirects');
  else if (rewrite[1] !== file || rewrite[2] !== '200')
    fail(`public/_redirects says ${rewrite.join(' ')}, not ${address} ${file} 200`);
  if (!textType(address)) fail('public/_headers gives it no text/plain type');

  const built = join(dist, file);
  const script = read(built);
  if (!script) {
    fail(`dist${file} is missing`);
    continue;
  }
  if (!script.startsWith('#!/bin/sh\n')) fail(`dist${file} does not start with #!/bin/sh`);
  if (!script.includes(`curl -fsSL ${site}${address} | sh`))
    fail(`dist${file} does not name its own address on ${site}`);
  if (!script.includes(installer)) fail(`dist${file} does not download ${installer}`);
  const channel = script.match(/sh "\$work\/install\.sh" --channel (\w+) "\$@"/)?.[1];
  if (!channel || !channels.includes(channel))
    fail(`dist${file} gives the channel ${channel ?? 'none'}, not ${channels.join(' or ')}`);
  if (!script.trimEnd().endsWith('main "$@"')) fail(`dist${file} does not end by calling main`);
  try {
    execFileSync('sh', ['-n', built], { stdio: 'pipe' });
  } catch (error) {
    fail(`sh -n dist${file}: ${String(error.stderr || error.message).trim()}`);
  }
}

if (failures.length) {
  for (const failure of failures) console.error(failure);
  console.error(`\nInstall: ${failures.length} problem(s).`);
  process.exit(1);
}
console.log(`Install: ok (${addresses.map(({ address }) => address).join(', ')}).`);
