// Writes the drawings `crates/flottille-face` is held to (`src/worn.txt`), from the prototype beside
// this file:
//   node docs/research/face-worn-fixture.js > crates/flottille-face/src/worn.txt
//
// A line `w` is a face: its look, its size, its expression, and when (`still`, or the frames of
// 1/20 s drawn before it). The lines after it are what is drawn, back to front:
//   head <x> <y> <roll> <sx> <sy>     how the head is moved
//   fill <rrggbb> <opacity> <n> <points>   an outline of n points
//   eye <stroke> <n> <points>
//   mouth <left> <top> <right> <bottom>    the box it fills, its stroke with it
//   glint <x> <y> <radius> <opacity>
// A point `x,y` is the middle of two points of the outline that follow each other, which its smooth
// curve goes through; an outline of n points, more than eighteen, gives the i n / 8th of them.
"use strict";
const fs = require("fs"), path = require("path"), vm = require("vm");
const source = fs.readFileSync(path.join(__dirname, "face-worn.js"), "utf8");
const { Face, TOPS, MARKS, EYE_KINDS, HEAD_DEFS, TEMPERS, MASCOTS } = vm.runInNewContext(
  `${source}\n({ Face, TOPS, MARKS, EYE_KINDS, HEAD_DEFS, TEMPERS, MASCOTS })`, { Math });

const PALETTE = { grey: "#8b8f98", red: "#e5534b", orange: "#f0883e", yellow: "#e3b341", green: "#57ab5a", teal: "#39c5bb", blue: "#4f8cf7", purple: "#a371f7" };
const STATES = { awake: "n.rest", asleep: "n.doze", busy: "n.busyB", waiting: "n.waitB", unread: "n.newsD2", asking: "asking", error: "n.error", blocked: "n.blocked", loading: "n.loading", offline: "n.offline", done: "n.done" };
/** What a look calls the few things the prototype named otherwise. */
const NAMES = { eyes: { close: "close-set", apart: "wide-set", odd: "mismatched", horizon: "far-sighted" }, top: { cap: "beanie", royal: "crown", bachi: "sailor", whitecap: "white-cap", seadog: "sea-dog" }, mark: { glasses: "round-glasses", square: "square-glasses", beard: "sea-beard", kerchief: "neckerchief", seabeard: "sea-dog", silk: "dandy" }, head: { hand: "deckhand", dog: "sea-dog", fine: "dandy" }, temper: { seadog: "sea-dog" } }, named = (family, v) => NAMES[family][v] || v;
/** What the sailor's prototype added (v13) comes after all the rest, which stays as it was. */
const SAILOR = { eyes: ["horizon"], top: ["bachi", "whitecap", "oilskin"], mark: ["beard", "stubble", "sunburn", "jersey", "kerchief"] };
const before = (part, all) => Object.keys(all).filter((v) => !all[v].own && !SAILOR[part].includes(v));
const out = [], n = (v, d = 3) => String(+v.toFixed(d) || 0);
const seedOf = (name) => { let s = 0x811c9dc5; for (const c of name) s = Math.imul(s ^ c.charCodeAt(0), 0x01000193) >>> 0; return s; };
const range = (a) => [Math.min(...a), Math.max(...a)];

function points(pts) {
  const N = pts.length, at = N <= 18 ? pts.map((_, i) => i) : Array.from({ length: 8 }, (_, i) => Math.floor(i * N / 8));
  return `${N} ` + at.map((i) => { const a = pts[i], b = pts[(i + 1) % N]; return `${n((a[0] + b[0]) / 2, 2)},${n((a[1] + b[1]) / 2, 2)}`; }).join(" ");
}
/** The smooth curve through an outline, four points a piece, as the crate flattens it. */
function smoothed(pts) {
  const N = pts.length, m = (a, b) => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2], all = [];
  pts.forEach((c, i) => { const a = m(pts[(i + N - 1) % N], c), b = m(c, pts[(i + 1) % N]); for (let k = 1; k <= 4; k++) { const t = k / 4, u = 1 - t; all.push([0, 1].map((j) => u * u * a[j] + 2 * u * t * c[j] + t * t * b[j])); } });
  return all;
}
const hex = (rgb) => rgb.startsWith("#") ? rgb.slice(1) : rgb.match(/\d+/g).map((v) => (+v).toString(16).padStart(2, "0")).join("");
function note(b) {
  out.push(`head ${[b.x, b.y, b.roll, b.sx, b.sy].map((v) => n(v, 4)).join(" ")}`);
  // The mouth and the glints never meet: the crate draws the mouth last.
  const mouth = [];
  for (const s of b.list) {
    if (s.slot === "head") continue;
    if (s.c) { if (s.op > 0.001 && s.r > 0.001) out.push(`glint ${n(s.c[0])} ${n(s.c[1])} ${n(s.r)} ${n(s.op)}`); continue; }
    const [x0, x1] = range(s.pts.map((p) => p[0])), [y0, y1] = range(s.pts.map((p) => p[1]));
    if (/^eye/.test(s.slot)) out.push(`eye ${n(s.sw)} ${points(s.pts)}`);
    else if (s.slot === "mouth") { const c = smoothed(s.pts), [l, r] = range(c.map((p) => p[0])), [t, d] = range(c.map((p) => p[1])), w = s.sw / 2; mouth.push(`mouth ${n(l - w)} ${n(t - w)} ${n(r + w)} ${n(d + w)}`); }
    // What cannot be seen is not drawn.
    else if ((s.op ?? 1) > 0.001 && x1 - x0 > 0.01 && y1 - y0 > 0.01) out.push(`fill ${hex(s.fill)} ${n(s.op ?? 1)} ${points(s.pts)}`);
  }
  out.push(...mouth);
}
function face(look, px, expression, seed) {
  const l = { head: "squircle", colour: "teal", eyes: "round", top: "none", mark: "none", temper: "none", mouth: true, ...look }, bot = { ...l, colour: PALETTE[l.colour] };
  return [new Face({ px, seed: seedOf(seed), state: STATES[expression], bot: () => bot }), `head=${named("head", l.head)} colour=${l.colour} eyes=${named("eyes", l.eyes)} top=${named("top", l.top)} mark=${named("mark", l.mark)} temper=${named("temper", l.temper)} size=${px} expression=${expression} seed=${seed}${l.mouth ? "" : " mouth=none"}`];
}
function still(look, px, expression) { const [f, line] = face(look, px, expression, "still"); out.push(`w ${line} still`); note(f.build(0, true)); }

out.push("# What tells one bot from another, as the prototype draws it: written by", "# `node docs/research/face-worn-fixture.js`, which says what each line holds. A jersey and a neckerchief", "# are cut at the head's outline, where the validated page let them pass under the chin of a low head.");
// Each value on two heads: at rest at 128 px, then small, on another head, in another colour and another expression.
const heads = Object.keys(HEAD_DEFS).filter((v) => !HEAD_DEFS[v].own).slice(1), colours = Object.keys(PALETTE), said = ["asleep", "asking", "unread", "error", "busy", "done", "blocked", "waiting", "offline", "loading"];
let k = 0;
const each = (part, v) => {
  still({ [part]: v }, 128, "awake");
  still({ [part]: v, head: heads[k % heads.length], colour: colours[k % colours.length] }, k % 2 ? 36 : 22, said[k % said.length]); k++;
};
for (const [part, all] of [["eyes", EYE_KINDS], ["top", TOPS], ["mark", MARKS]]) for (const v of before(part, all)) each(part, v);
// Each temper at rest and at work, something on its head that trails: within the moves of its first acts.
const trails = ["rabbit", "floppy", "wizard", "athlete", "antenna", "jester"], eyes = ["square", "almond", "sleepy", "odd", "iris", "lashes"];
/** Within the moves of the first `count` acts of a face. */
function film(look, expression, seed, count, shut = false) {
  const [f, line] = face(look, 36, expression, seed); let acts = 0, last = null, wanted = [];
  for (let frame = 0; frame < 2400 && acts <= count; frame++) {
    const b = f.build(frame / 20);
    if (f.act && f.act !== last) { last = f.act; acts++; const len = f.act.def.len / f.act.speed; wanted = acts <= count ? [0.2, 0.6].map((q) => frame + Math.round(q * len * 20)) : []; }
    // Not while a blink has an eye quite shut (but for the first ones written): flat, it has no outline to compare.
    if (!shut && wanted.includes(frame) && b.list.some((s) => /^eye/.test(s.slot) && range(s.pts.map((p) => p[1])).reduce((a, z) => z - a) < 0.05)) wanted.push(frame + 1);
    else if (wanted.includes(frame)) { out.push(`w ${line} frame=${frame}`); note(b); }
  }
}
Object.keys(TEMPERS).filter((v) => !TEMPERS[v].own).forEach((temper, i) => ["awake", "busy"].forEach((expression, j) => {
  film({ temper, top: trails[(i + j) % 6], eyes: eyes[(i + 2 * j) % 6], mark: j ? "brows" : "none", head: heads[(i + 4 * j) % 9] }, expression, `${temper}-${expression}`, 2, true);
}));
// The sailor's pieces, as the others; then what follows the mouth and the lids of the far-sighted, in every expression, and in a turn.
const all = ["awake", ...said];
for (const [part, list] of Object.entries(SAILOR)) for (const v of list) each(part, v);
all.forEach((expression, i) => {
  still({ mark: "moustache", head: heads[i % 9], colour: colours[(i + 3) % 8] }, i % 2 ? 36 : 128, expression);
  still({ eyes: "horizon", mark: ["beard", "stubble", "kerchief", "jersey"][i % 4], top: SAILOR.top[i % 3] }, i % 3 ? 36 : 22, expression);
});
// What was validated before (v12), alive in every expression: the sailor changes none of it.
said.concat("awake").forEach((expression, i) => film({ top: ["cat", "wizard", "bun", "floppy", "royal"][i % 5], mark: ["glasses", "freckles", "muzzle", "whiskers"][i % 4], eyes: ["sleepy", "iris", "round"][i % 3], head: heads[i % 9] }, expression, `before-${expression}`, 2));
// A face without a mouth: what follows it still knows where it would be.
still({ mark: "moustache", mouth: false }, 36, "awake");
for (const mark of ["moustache", "beard", "stubble", "sunburn", "jersey", "kerchief"]) {
  const temper = mark.includes("t") ? "proud" : "grumpy"; film({ mark, temper }, "awake", `${mark}-${temper}`, 2);
}
// The three whole looks: in every expression, then their habits.
for (const { bot } of Object.values(MASCOTS)) {
  for (const expression of all) still({ ...bot, colour: colours.find((v) => PALETTE[v] === bot.colour) }, expression === "awake" ? 128 : 36, expression);
  for (const expression of ["awake", "busy"]) film({ ...bot, colour: colours.find((v) => PALETTE[v] === bot.colour) }, expression, `${bot.top}-${expression}`, expression === "awake" ? 8 : 4);
}
process.stdout.write(out.join("\n") + "\n");
