/**
 * The window's tokens, read from a checkout of Flottille and written as CSS variables (`--w-*`)
 * in src/styles/window-tokens.css, which global.css feeds the site's tokens from.
 *
 * Usage:
 *   bun run tokens -- <flottille checkout>           writes the file
 *   bun run tokens -- --check <flottille checkout>   writes nothing, lists what differs
 *
 * Read (never written) in the checkout, under crates/flottille-ui/src/:
 *   theme.rs       the palettes (`Palette::light` under :root, `Palette::base` under .dark) and
 *                  `radius`
 *   color.rs       `mix` and `over`, which a palette may compute a colour with: reproduced here,
 *                  and checked to be still what they were
 *   motion.rs      durations, distances, scales and the ease-out cubic
 *   typography.rs  the faces, the body size, the line heights and the weights
 *   space.rs       the spacing steps and the widths
 *
 * Anything expected and not found, or found in a form this script does not know, stops it with
 * the name of what is missing: it never writes an incomplete file.
 */
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const OUTPUT_NAME = 'src/styles/window-tokens.css';
const OUTPUT = fileURLToPath(new URL(`../${OUTPUT_NAME}`, import.meta.url));
const SOURCE_DIR = 'crates/flottille-ui/src';
const SOURCES = ['theme.rs', 'color.rs', 'motion.rs', 'typography.rs', 'space.rs'] as const;
type Source = (typeof SOURCES)[number];

const USAGE = `Usage:
  bun run tokens -- <flottille checkout>           writes ${OUTPUT_NAME}
  bun run tokens -- --check <flottille checkout>   compares it with what the checkout gives`;

class TokenError extends Error {}
const fail = (message: string): never => {
  throw new TokenError(message);
};

// --- Reading Rust --------------------------------------------------------------------------

/** The text between the braces that follow the first match of `header`. */
function braced(src: string, header: RegExp, file: Source, what: string): string {
  const found = header.exec(src);
  if (!found) return fail(`${file}: ${what} not found`);
  const open = src.indexOf('{', found.index + found[0].length - 1);
  if (open < 0) return fail(`${file}: ${what} has no body`);
  let depth = 0;
  for (let i = open; i < src.length; i++) {
    if (src[i] === '{') depth++;
    else if (src[i] === '}' && --depth === 0) return src.slice(open + 1, i);
  }
  return fail(`${file}: ${what} is not closed`);
}

/** Splits on the commas outside any parentheses or braces. */
function splitTop(text: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === '(' || c === '{' || c === '[') depth++;
    else if (c === ')' || c === '}' || c === ']') depth--;
    else if (c === ',' && depth === 0) {
      parts.push(text.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(text.slice(start));
  return parts.map((p) => p.trim()).filter(Boolean);
}

const withoutLineComments = (text: string) => text.replace(/\/\/.*$/gm, '');
const kebab = (name: string) => name.toLowerCase().replaceAll('_', '-');
const squash = (text: string) => text.replace(/\s+/g, ' ').trim();

type Const = { name: string; type: string; value: string; doc: string };

/** The `pub const NAME: Type = value;` of a text, each with its doc comment. */
function consts(text: string): Map<string, Const> {
  const found = new Map<string, Const>();
  let doc: string[] = [];
  for (const line of text.split('\n')) {
    const docLine = /^\s*\/\/\/\s?(.*)$/.exec(line);
    if (docLine) {
      doc.push(docLine[1]);
      continue;
    }
    const decl = /^\s*pub const (\w+): ([^=]+?) = (.+);\s*$/.exec(line);
    if (decl) {
      const [, name, type, value] = decl;
      found.set(name, { name, type: type.trim(), value: value.trim(), doc: doc.join(' ') });
    }
    doc = [];
  }
  return found;
}

function need(all: Map<string, Const>, names: string[], file: Source, where: string) {
  for (const name of names)
    if (!all.has(name))
      fail(`${file}: ${where} has no \`${name}\` (expected: ${names.join(', ')})`);
}

const NUMBER = /^-?\d+(?:\.\d*)?$/;
function number(text: string, what: string): number {
  const t = text.trim();
  if (!NUMBER.test(t)) return fail(`${what}: \`${t}\` is not a number literal`);
  return Number.parseFloat(t);
}

function pixels(c: Const, file: Source): string {
  const m = /^px\(([\d.]+)\)$/.exec(c.value);
  if (c.type !== 'Pixels' || !m) return fail(`${file}: \`${c.name}\` is not \`px(<number>)\``);
  return `${number(m[1], `${file}: ${c.name}`)}px`;
}

function duration(c: Const, file: Source): string {
  const ms = /^Duration::from_millis\((\d+)\)$/.exec(c.value);
  if (ms) return `${Number(ms[1])}ms`;
  const s = /^Duration::from_secs\((\d+)\)$/.exec(c.value);
  if (s) return `${Number(s[1]) * 1000}ms`;
  return fail(`${file}: \`${c.name}\` is a Duration this script does not read: ${c.value}`);
}

// --- Colours -------------------------------------------------------------------------------

type Rgba = { r: number; g: number; b: number; a: number };
const channel = (v: number, shift: number) => ((v >> shift) & 0xff) / 255;

/**
 * color.rs's `mix` and `over`, reproduced. Their sources are checked to be still the ones this
 * copy follows: a change there stops the script instead of computing a colour the window no
 * longer draws.
 */
function checkColorRs(src: string) {
  const s = squash(src);
  const expected: [string, string][] = [
    ['hex', 'pub fn hex(value: u32) -> Hsla { gpui_kit::rgb(value).into() }'],
    [
      'mix',
      'pub fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla { let (a, b) = (a.to_rgb(), b.to_rgb());',
    ],
    ['mix', 'let lerp = |x: f32, y: f32| (x + (y - x) * t).clamp(0.0, 1.0);'],
    ['mix', 'r: lerp(a.r, b.r), g: lerp(a.g, b.g), b: lerp(a.b, b.b), a: lerp(a.a, b.a),'],
    [
      'over',
      'pub fn over(color: Hsla, alpha: f32, base: Hsla) -> Hsla { mix(base, color.alpha(1.0), alpha) }',
    ],
  ];
  for (const [fn, text] of expected)
    if (!s.includes(text))
      fail(`color.rs: \`${fn}\` no longer reads \`${text}\`; update the script's copy of it`);
}

const lerp = (x: number, y: number, t: number) => Math.min(1, Math.max(0, x + (y - x) * t));
const mix = (a: Rgba, b: Rgba, t: number): Rgba => ({
  r: lerp(a.r, b.r, t),
  g: lerp(a.g, b.g, t),
  b: lerp(a.b, b.b, t),
  a: lerp(a.a, b.a, t),
});

type Colour = { rgba: Rgba; literal: boolean; expr: string };

/** One palette entry: a literal (`hex`, `rgb`, `rgba`) or `mix`/`over` of entries. */
function colour(expr: string, what: string): Colour {
  const e = expr.trim();
  const lit = /^(?:gpui_kit::)?(hex|rgb|rgba)\(0x([0-9a-fA-F]+)\)(?:\.into\(\))?$/.exec(e);
  if (lit) {
    const [, fn, digits] = lit;
    const v = Number.parseInt(digits, 16);
    if (fn !== 'rgba' && digits.length === 6)
      return {
        rgba: { r: channel(v, 16), g: channel(v, 8), b: channel(v, 0), a: 1 },
        literal: true,
        expr: e,
      };
    if (fn === 'rgba' && digits.length === 8)
      return {
        rgba: { r: channel(v, 24), g: channel(v, 16), b: channel(v, 8), a: channel(v, 0) },
        literal: true,
        expr: e,
      };
    return fail(`${what}: \`${e}\` has ${digits.length} digits`);
  }
  const call = /^(mix|over)\(([\s\S]*)\)$/.exec(e);
  if (call) {
    const args = splitTop(call[2]);
    if (args.length !== 3) return fail(`${what}: \`${call[1]}\` takes 3 arguments: ${e}`);
    if (call[1] === 'over') {
      const [c, alpha, base] = args;
      const rgba = mix(
        colour(base, what).rgba,
        { ...colour(c, what).rgba, a: 1 },
        number(alpha, what),
      );
      return { rgba, literal: false, expr: e };
    }
    const [a, b, t] = args;
    return {
      rgba: mix(colour(a, what).rgba, colour(b, what).rgba, number(t, what)),
      literal: false,
      expr: e,
    };
  }
  return fail(`${what}: \`${e}\` is not a colour this script reads (hex, rgb, rgba, mix, over)`);
}

const byte = (v: number) =>
  Math.round(v * 255)
    .toString(16)
    .padStart(2, '0');
const css = ({ r, g, b, a }: Rgba) => `#${byte(r)}${byte(g)}${byte(b)}${a < 1 ? byte(a) : ''}`;

type Token = { name: string; value: string; note?: string };

function palette(theme: string, fields: string[], fn: 'light' | 'base', docs: Map<string, string>) {
  const where = `Palette::${fn}`;
  const body = braced(theme, new RegExp(`pub fn ${fn}\\(\\) -> Self`), 'theme.rs', where);
  const inner = braced(body, /Self\s*\{/, 'theme.rs', `${where}'s \`Self { … }\``);
  const entries = new Map<string, string>();
  for (const part of splitTop(withoutLineComments(inner))) {
    const m = /^(\w+)\s*:\s*([\s\S]+)$/.exec(part);
    if (!m) return fail(`theme.rs: ${where}: cannot read \`${squash(part)}\``);
    entries.set(m[1], m[2]);
  }
  for (const field of fields)
    if (!entries.has(field)) fail(`theme.rs: ${where} has no field \`${field}\``);
  for (const name of entries.keys())
    if (!fields.includes(name))
      fail(`theme.rs: ${where} sets \`${name}\`, which Palette does not declare`);

  const colours = new Map(
    fields.map((f) => [f, colour(entries.get(f) ?? '', `theme.rs: ${where}.${f}`)]),
  );
  // A computed colour's arguments, named by the fields that hold the same literal.
  const nameOf = (expr: string) => {
    const lit = colour(expr, where);
    const names = fields.filter((f) => {
      const c = colours.get(f);
      return c?.literal && css(c.rgba) === css(lit.rgba);
    });
    return names.length > 0 ? names.join('/') : css(lit.rgba);
  };
  return fields.map((field): Token => {
    const c = colours.get(field) ?? fail(`theme.rs: ${where}.${field}`);
    let note = fn === 'light' ? docs.get(field) : undefined;
    if (!c.literal) {
      const call = /^(mix|over)\(([\s\S]*)\)$/.exec(c.expr) ?? fail(where);
      const args = splitTop(call[2]);
      if (call[1] === 'over') {
        const [ink, alpha, base] = args;
        note =
          `${nameOf(ink)} at ${Math.round(number(alpha, where) * 100)}% over ${nameOf(base)}: ` +
          `${where} (theme.rs), \`over\` (color.rs)`;
      } else {
        const [from, to, t] = args;
        note = `${nameOf(from)} moved ${t} toward ${nameOf(to)}: ${where} (theme.rs), \`mix\` (color.rs)`;
      }
    }
    return { name: `--w-${kebab(field)}`, value: css(c.rgba), note };
  });
}

// --- The sources ---------------------------------------------------------------------------

type Tokens = { shared: { title: string; tokens: Token[] }[]; light: Token[]; dark: Token[] };

function readTokens(src: Record<Source, string>): Tokens {
  // theme.rs: the palettes.
  const struct = braced(src['theme.rs'], /pub struct Palette\b/, 'theme.rs', '`struct Palette`');
  const fields: string[] = [];
  const docs = new Map<string, string>();
  let doc: string[] = [];
  for (const line of struct.split('\n')) {
    const t = line.trim();
    if (!t) continue;
    const d = /^\/\/\/\s?(.*)$/.exec(t);
    if (d) {
      doc.push(d[1]);
      continue;
    }
    const f = /^pub (\w+): Hsla,$/.exec(t);
    if (!f) return fail(`theme.rs: Palette: cannot read \`${t}\` (expected \`pub <name>: Hsla,\`)`);
    fields.push(f[1]);
    if (doc.length > 0) docs.set(f[1], doc.join(' '));
    doc = [];
  }
  if (fields.length === 0) fail('theme.rs: Palette declares no colour');
  checkColorRs(src['color.rs']);
  const light = palette(src['theme.rs'], fields, 'light', docs);
  const dark = palette(src['theme.rs'], fields, 'base', docs);

  // theme.rs: the radii.
  const radii = consts(braced(src['theme.rs'], /pub mod radius\b/, 'theme.rs', '`mod radius`'));
  need(radii, ['PILL', 'ROW', 'BUTTON', 'FIELD', 'CARD', 'COMPOSER'], 'theme.rs', '`radius`');
  const radius = [...radii.values()].map((c) => ({
    name: `--w-radius-${kebab(c.name)}`,
    value: pixels(c, 'theme.rs'),
  }));

  // space.rs: the steps, then the widths.
  const spaces = consts(src['space.rs']);
  const steps = ['XS', 'SM', 'MD', 'LG', 'XL', 'XXL', 'XXXL'];
  const widths = ['COLUMN', 'DIALOG', 'DIALOG_WIDE'];
  need(spaces, [...steps, ...widths], 'space.rs', 'space.rs');
  const space = [...spaces.values()].map((c) => ({
    name: `--w-${widths.includes(c.name) ? 'width' : 'space'}-${kebab(c.name)}`,
    value: pixels(c, 'space.rs'),
    note: c.doc || undefined,
  }));

  // motion.rs: durations, then distances and scales, then the curve.
  const moves = consts(src['motion.rs']);
  need(moves, ['HOVER', 'ENTER', 'PANEL', 'COVER', 'STAGGER', 'RISE'], 'motion.rs', 'motion.rs');
  const motion: Token[] = [...moves.values()].map((c) => {
    const name = `--w-motion-${kebab(c.name)}`;
    const note = c.doc || undefined;
    if (c.type === 'Duration') return { name, value: duration(c, 'motion.rs'), note };
    if (c.type === 'usize')
      return { name, value: String(number(c.value, `motion.rs: ${c.name}`)), note };
    if (c.type === 'f32') {
      const n = number(c.value, `motion.rs: ${c.name}`);
      return { name, value: /\bin pixels\b/.test(c.doc) ? `${n}px` : String(n), note };
    }
    return fail(`motion.rs: \`${c.name}\` has a type this script does not read: ${c.type}`);
  });
  const ease = squash(
    braced(
      src['motion.rs'],
      /pub fn ease_out_cubic\(t: f32\) -> f32/,
      'motion.rs',
      '`ease_out_cubic`',
    ),
  );
  if (ease !== 'let t = t.clamp(0.0, 1.0); 1.0 - (1.0 - t).powi(3)')
    fail(`motion.rs: \`ease_out_cubic\` is no longer 1 - (1 - t)³: \`${ease}\``);
  motion.push({
    name: '--w-ease-out-cubic',
    value: 'cubic-bezier(0.33, 1, 0.68, 1)',
    note: '`ease_out_cubic`, 1 - (1 - t)³, as the usual cubic-bezier',
  });

  // typography.rs: faces, sizes, line heights, weights.
  const ty = src['typography.rs'];
  const types = consts(ty);
  need(types, ['UI', 'MONO', 'BODY'], 'typography.rs', 'typography.rs');
  const face = (c: Const) =>
    /^"([^"]+)"$/.exec(c.value)?.[1] ??
    fail(`typography.rs: \`${c.name}\` is not a string literal`);
  const body = types.get('BODY') ?? fail('typography.rs: BODY');
  const uiText = braced(ty, /fn ui_text\(self\) -> Self/, 'typography.rs', '`ui_text`');
  const bodyLeading =
    /\.line_height\(px\(BODY \* ([\d.]+)\)\)/.exec(uiText)?.[1] ??
    fail('typography.rs: `ui_text` has no `line_height(px(BODY * <ratio>))`');
  const mono = braced(ty, /fn mono\(self, size: f32\) -> Self/, 'typography.rs', '`mono`');
  const monoLeading =
    /\.line_height\(px\(\(size \* ([\d.]+)\)\.round\(\)\)\)/.exec(mono)?.[1] ??
    fail('typography.rs: `mono` has no `line_height(px((size * <ratio>).round()))`');
  // gpui's FontWeight constants, which typography.rs names.
  const WEIGHTS: Record<string, number> = {
    THIN: 100,
    EXTRA_LIGHT: 200,
    LIGHT: 300,
    NORMAL: 400,
    MEDIUM: 500,
    SEMIBOLD: 600,
    BOLD: 700,
    EXTRA_BOLD: 800,
    BLACK: 900,
  };
  const weights = [
    ...ty.matchAll(/fn (\w+)\(self\) -> Self \{\s*self\.font_weight\(FontWeight::(\w+)\)/g),
  ].map(([, fn, weight]) => ({
    name: `--w-weight-${kebab(fn)}`,
    value: String(
      WEIGHTS[weight] ?? fail(`typography.rs: \`${fn}\` sets FontWeight::${weight}, unknown here`),
    ),
    note: `\`${fn}()\`, FontWeight::${weight}`,
  }));
  for (const w of ['medium', 'semibold'])
    if (!weights.some((t) => t.name === `--w-weight-${w}`))
      fail(`typography.rs: no \`${w}()\` weight`);
  const typography: Token[] = [
    { name: '--w-font-ui', value: `'${face(types.get('UI') ?? fail('UI'))}'`, note: '`UI`' },
    {
      name: '--w-font-mono',
      value: `'${face(types.get('MONO') ?? fail('MONO'))}'`,
      note: '`MONO`',
    },
    {
      name: '--w-text-body',
      value: `${number(body.value, 'typography.rs: BODY')}px`,
      note: '`BODY`',
    },
    {
      name: '--w-leading-body',
      value: String(number(bodyLeading, 'typography.rs: ui_text')),
      note: '`ui_text`: BODY times this',
    },
    {
      name: '--w-leading-mono',
      value: String(number(monoLeading, 'typography.rs: mono')),
      note: '`mono(size)`: size times this, rounded to a whole pixel by the window',
    },
    ...weights,
  ];

  return {
    shared: [
      { title: 'Radii: `radius` (theme.rs).', tokens: radius },
      { title: 'Spacing steps and widths (space.rs).', tokens: space },
      { title: 'Motion (motion.rs).', tokens: motion },
      { title: 'Type (typography.rs).', tokens: typography },
    ],
    light,
    dark,
  };
}

// --- Writing and checking ------------------------------------------------------------------

function commitOf(checkout: string): string | undefined {
  try {
    const head = execFileSync('git', ['-C', checkout, 'rev-parse', '--short', 'HEAD'], {
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
    }).trim();
    const dirty = execFileSync('git', ['-C', checkout, 'status', '--porcelain', '--', SOURCE_DIR], {
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
    }).trim();
    return dirty ? `${head} (with uncommitted changes in ${SOURCE_DIR})` : head;
  } catch {
    return undefined;
  }
}

/** A token, its note on the line above: a trailing comment would let the formatter wrap a value. */
const line = (t: Token) =>
  `${t.note ? `  /* ${t.note.replaceAll('*/', '* /')} */\n` : ''}  ${t.name}: ${t.value};`;

function render(tokens: Tokens, commit: string | undefined): string {
  const from = commit ? `Flottille at ${commit}` : 'a checkout of Flottille';
  return [
    '/* ---------------------------------------------------------------------------',
    '   Generated by scripts/window-tokens.ts: do not edit, regenerate.',
    `   From ${from}, ${SOURCE_DIR}/:`,
    `   ${SOURCES.join(', ')}.`,
    '     bun run tokens -- <checkout>           writes this file',
    '     bun run tokens -- --check <checkout>   lists what differs from it',
    '   Light is `Palette::light` under :root, dark is `Palette::base` under',
    '   .dark (a .dark wrapper forces it on a subtree). Shapes, spacing, motion',
    '   and type do not change with the theme.',
    '--------------------------------------------------------------------------- */',
    '',
    ':root {',
    ...tokens.shared.flatMap((g, i) => [
      ...(i > 0 ? [''] : []),
      `  /* ${g.title} */`,
      ...g.tokens.map(line),
    ]),
    '',
    '  /* `Palette::light` (theme.rs). */',
    ...tokens.light.map(line),
    '}',
    '',
    '.dark {',
    '  /* `Palette::base` (theme.rs). */',
    ...tokens.dark.map(line),
    '}',
    '',
  ].join('\n');
}

/** The `--w-*` of each rule of a written file, by selector. */
function parseWritten(text: string): Map<string, string> {
  const values = new Map<string, string>();
  const clean = text.replace(/\/\*[\s\S]*?\*\//g, '');
  for (const [, selector, body] of clean.matchAll(/([^{}]+)\{([^{}]*)\}/g))
    for (const [, name, value] of body.matchAll(/(--w-[\w-]+)\s*:\s*([^;]+);/g))
      values.set(
        `${selector.trim()} ${name}`,
        squash(value).replace(/\(\s+/g, '(').replace(/\s+\)/g, ')'),
      );
  return values;
}

function main(argv: string[]): number {
  const args = argv[0] === '--' ? argv.slice(1) : argv;
  const check = args.includes('--check');
  const rest = args.filter((a) => a !== '--check');
  if (rest.length !== 1 || rest[0].startsWith('-')) {
    console.error(USAGE);
    return 2;
  }
  const checkout = resolve(rest[0]);
  const src = {} as Record<Source, string>;
  for (const file of SOURCES) {
    const path = join(checkout, SOURCE_DIR, file);
    if (!existsSync(path)) fail(`${path} not found: is ${checkout} a checkout of Flottille?`);
    src[file] = readFileSync(path, 'utf8');
  }
  const commit = commitOf(checkout);
  const text = render(readTokens(src), commit);

  if (!check) {
    writeFileSync(OUTPUT, text);
    console.log(`window-tokens: wrote ${OUTPUT_NAME} from ${commit ?? checkout}`);
    return 0;
  }
  const versioned = parseWritten(existsSync(OUTPUT) ? readFileSync(OUTPUT, 'utf8') : '');
  const fresh = parseWritten(text);
  const gaps: string[] = [];
  for (const key of new Set([...versioned.keys(), ...fresh.keys()])) {
    const [had, has] = [versioned.get(key), fresh.get(key)];
    if (had !== has)
      gaps.push(`  ${key}: versioned ${had ?? '(none)'}, checkout ${has ?? '(none)'}`);
  }
  if (gaps.length === 0) {
    console.log(`window-tokens: ${OUTPUT_NAME} matches ${commit ?? checkout}`);
    return 0;
  }
  console.error(`window-tokens: ${OUTPUT_NAME} differs from ${commit ?? checkout}:`);
  console.error(gaps.join('\n'));
  console.error(`${gaps.length} difference(s); regenerate with: bun run tokens -- ${rest[0]}`);
  return 1;
}

try {
  process.exitCode = main(process.argv.slice(2));
} catch (error) {
  if (!(error instanceof TokenError)) throw error;
  console.error(`window-tokens: ${error.message}; nothing written`);
  process.exitCode = 2;
}
