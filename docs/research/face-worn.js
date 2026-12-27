// The faces of the bots as the maintainer validated them (#2429, prototype v12, then v13 for the
// sailor and what follows the mouth, #2459): its engine, taken as it is from the page, without the
// page. `face.html` beside it is the prototype of the
// expressions; this one adds what tells one bot from another: the eyes, what is on the head, the
// marks and the tempers. `crates/flottille-face` draws them; `face-worn-fixture.js` writes from
// here the drawings it is held to. Three things differ from the page: what a face wears is stiffer
// or looser by a generator of its own (`loose`), so that a face plays the acts it always did; a
// jersey and a neckerchief are cut at the head's outline (`cutAt`), where the page let them pass
// under the chin of a low head; and what only the page used (its words, the loading moves it tried)
// is left out.
"use strict";
// =============================================================================================
// Easing and numbers. Every curve the face moves on is one of these, named in TIMING.
// =============================================================================================
const clamp = (v, a = 0, b = 1) => Math.min(b, Math.max(a, v));
const lerp = (a, b, k) => a + (b - a) * k;
const smooth = (k) => { const q = clamp(k); return q * q * (3 - 2 * q); };
const inCubic = (k) => clamp(k) ** 3;
const outCubic = (k) => 1 - (1 - clamp(k)) ** 3;
/** Overshoot only: arrives past the target and settles back. */
const outBack = (k, s) => { const q = clamp(k) - 1; return 1 + (s + 1) * q ** 3 + s * q ** 2; };
/** Anticipation and overshoot: pulls back a little, goes, passes the target, settles. */
const inOutBack = (k, c) => {
  const q = clamp(k), c2 = c * 1.525;
  return q < 0.5 ? ((2 * q) ** 2 * ((c2 + 1) * 2 * q - c2)) / 2 : ((2 * q - 2) ** 2 * ((c2 + 1) * (2 * q - 2) + c2) + 2) / 2;
};
const bump = (q) => (q <= 0 || q >= 1) ? 0 : Math.sin(Math.PI * q) ** 2;

/** A seeded generator: the same seed, the same story. */
function rng(seed) {
  let s = (Math.imul(seed ^ 0x5bd1e995, 0x27d4eb2d) ^ (seed >>> 13)) >>> 0 || 1;
  return () => { s ^= s << 13; s >>>= 0; s ^= s >>> 17; s ^= s << 5; s >>>= 0; return s / 4294967296; };
}
const within = (r, [a, b]) => a + r * (b - a);
/** Smooth value noise in [-1, 1], two octaves: drifts without ever repeating a visible loop. */
function hash(i, seed) { let h = Math.imul(i ^ Math.imul(seed, 0x9e3779b1), 0x27d4eb2d); h ^= h >>> 15; h = Math.imul(h, 0x85ebca6b); h ^= h >>> 13; return ((h >>> 0) / 4294967296) * 2 - 1; }
function noise1(x, seed) { const i = Math.floor(x), f = x - i; return lerp(hash(i, seed), hash(i + 1, seed), f * f * (3 - 2 * f)); }
const fbm = (x, seed) => 0.65 * noise1(x, seed) + 0.35 * noise1(x * 2.3 + 17.1, seed + 101);

// =============================================================================================
// TIMING — the one table every motion reads (seconds). Copied as is into the model below.
// =============================================================================================
const TIMING = {
  change: { default: 0.5, toAsleep: 1.6, toOffline: 1.3, fromSleep: 0.9, toError: 0.42, toLoading: 0.45 },
  ease: { pose: { curve: "inOutBack", c: 1.0 }, shape: { curve: "outBack", s: 1.3 }, tone: { curve: "smoothstep" }, calm: { curve: "smoothstep", for: ["asleep", "offline"] } },
  blink: { close: 0.07, hold: 0.03, open: 0.16, doubleGap: 0.12, onSaccade: 0.35, intervalBias: 1.5 },
  saccade: { duration: 0.09, curve: "outBack", s: 1.0 },
  headFollow: { delay: 0.08, duration: 0.7, curve: "smoothstep" },
  hop: { anticipate: 0.12, rise: 0.22, fall: 0.2, land: 0.12, settle: 0.29, height: 3.2 },
  shake: { duration: 0.65, hz: 3.2, x: 1.6, rollDeg: 5, easeIn: 0.08 },
  alert: { duration: 0.6 },
  fume: { trembleFrom: 0.33, trembleTo: 0.72, trembleIn: 0.12, trembleOut: 0.08, yawHz: 14, rollHz: 10, yaw: 0.05, rollDeg: 1.6, popRise: 0.07, popFall: 0.17, pop: 0.06, every: [2.6, 5] },
  wake: { duration: 0.6 },
  breath: { period: 4.3, drift: 1.4 },
  variant: 0.4,
  crossFade: 0.4,
  mouth: { growFrom: 0.4, eyesUp: 1.0, blinkNudge: 0.15, blinkSquash: 0.1 },
  loading: {
    wave:   { period: 1.2, amplitude: 1.1, rightLag: 0.15, shimmer: 1.6, shimmerAlpha: 0.32, shimmerWidth: 9 },
  },
};

// =============================================================================================
// Outlines. An eye or a mouth is 24 points: the top edge left→right (13), the bottom right→left
// (11). Eye shapes are drawn as the RIGHT eye (x > 0 is outward); the left eye is its mirror.
// =============================================================================================
const TOP = 12;
function ellipse(rx, ry) {
  const p = [];
  for (let i = 0; i <= TOP; i++) { const s = Math.PI * i / TOP; p.push([-rx * Math.cos(s), -ry * Math.sin(s)]); }
  for (let j = 1; j < TOP; j++) { const s = Math.PI * j / TOP; p.push([rx * Math.cos(s), ry * Math.sin(s)]); }
  return p;
}
/** One round eye, with straight lids cutting into it. The upper lid holds every point
 *  below y = top + topSlope·x, the lower lid every point above y = bottom + bottomSlope·x (null: no lid). */
function lidded(rx, ry, top, topSlope, bottom, bottomSlope) {
  return ellipse(rx, ry).map(([x, y]) => {
    if (top !== null) y = Math.max(y, top + (topSlope || 0) * x);
    if (bottom !== null) y = Math.min(y, bottom + (bottomSlope || 0) * x);
    return [x, y];
  });
}
function cubicPt(p0, p1, p2, p3, t) { const u = 1 - t; return [0, 1].map((a) => u*u*u*p0[a] + 3*u*u*t*p1[a] + 3*u*t*t*p2[a] + t*t*t*p3[a]); }
/** A lens bent either way: `up` raises the top edge at the middle, `down` lowers the bottom. */
function lens(w, up, down, ends = 0) {
  const c = 0.55 * w, p = [], L = [-w, ends], R = [w, ends];
  for (let i = 0; i <= TOP; i++) p.push(cubicPt(L, [-c, ends - 4/3*up], [c, ends - 4/3*up], R, i / TOP));
  for (let j = 1; j < TOP; j++) p.push(cubicPt(L, [-c, ends + 4/3*down], [c, ends + 4/3*down], R, 1 - j / TOP));
  return p;
}
function build(def) {
  let p;
  switch (def.kind) {
    case "ellipse": p = ellipse(def.rx, def.ry); break;
    case "lidded": p = lidded(def.rx, def.ry, def.top ?? null, def.topSlope, def.bottom ?? null, def.bottomSlope); break;
    case "lens": p = lens(def.w, def.up, def.down, def.ends || 0); break;
  }
  return def.at ? p.map(([x, y]) => [x + def.at[0], y + def.at[1]]) : p;
}

// Every eye is the same round eye: only lids cut into it, and "wide" is the same eye larger.
// x > 0 is outward: topSlope > 0 drops the outer corner (sad), < 0 the inner one (angry).
const EYE_DEFS = {
  round: { kind: "ellipse", rx: 3.5, ry: 3.6 },
  wide:  { kind: "ellipse", rx: 4.1, ry: 4.4 },
  soft:  { kind: "lidded", rx: 3.5, ry: 3.6, top: -2.5 },
  focus: { kind: "lidded", rx: 3.5, ry: 3.6, top: -1.4 },
  sad:   { kind: "lidded", rx: 3.5, ry: 3.6, top: -1.0, topSlope: 0.42 },
  angry: { kind: "lidded", rx: 3.5, ry: 3.6, top: -0.9, topSlope: -0.42 },
  happy: { kind: "lidded", rx: 3.5, ry: 3.6, bottom: 0.5 },
  sleep: { kind: "lidded", rx: 3.5, ry: 3.6, top: 0.7, bottom: 1.5 },
};
const EYE = Object.fromEntries(Object.entries(EYE_DEFS).map(([k, d]) => [k, build(d)]));
const mixShape = (a, b, k) => a.map((p, i) => [lerp(p[0], b[i][0], k), lerp(p[1], b[i][1], k)]);

// =============================================================================================
// When each expression is shown in Flottille today, said on its card under "Mouths".
// Mouths (the option "Mouth: on"). Every mouth is one band about a centre line, 24 points in the
// eye order, so any mouth morphs into any other point by point. u runs −1 → 1 across:
//   centre(u) = curve·u² + tilt·u + wave·sin(freq·π·u + phase)     (curve > 0: corners down)
//   top edge  = centre − top·sin s,  bottom edge = centre + bottom·sin s,  x = w·u, u = −cos s
// With curve = wave = 0 and top = bottom = r it is an ellipse w × r: the "o".
// =============================================================================================
const MOUTH_BASE = { w: 1, curve: 0, tilt: 0, top: 0.1, bottom: 0.1, wave: 0, freq: 2, phase: 0 };
function mouthOutline(m) {
  const p = [], mid = (u) => m.curve * u * u + m.tilt * u + m.wave * Math.sin(m.freq * Math.PI * u + m.phase);
  for (let i = 0; i <= TOP; i++) { const s = Math.PI * i / TOP, u = -Math.cos(s); p.push([m.w * u, mid(u) - m.top * Math.sin(s)]); }
  for (let j = 1; j < TOP; j++) { const s = Math.PI * j / TOP, u = Math.cos(s); p.push([m.w * u, mid(u) + m.bottom * Math.sin(s)]); }
  return p;
}
/** One mouth per expression: its resting shape (over MOUTH_BASE), stroke weight, opacity, and its own motion with
 *  every number it uses (seconds and units). The mouth is drawn only when the option is on. */
const MOUTHS = {
  awake:    { shape: { w: 1.3, top: 0.06, bottom: 0.06 }, weight: 1.0, alpha: 1,
              anim: { kind: "still", narrow: 0.06, period: 7 },
              text: "A short flat line. The flat face: made in Flottille, never drawn in the prototype until now." },
  asleep:   { shape: { w: 0.8, top: 0.5, bottom: 0.5 }, weight: 1.0, alpha: 1,
              anim: { kind: "breathe", open: 0.45, narrow: 0.1 },
              text: "A small round “o” that breathes with the head: it opens on the in-breath and closes to a slit on the out-breath." },
  thinking: { shape: { w: 1.2, top: 0.1, bottom: 0.1, tilt: -0.22 }, weight: 1.1, alpha: 1,
              anim: { kind: "purse", follow: 2.2, rate: 0.3, from: 0.05, band: 0.35, pursedW: 0.6, pursedH: 0.5 },
              text: "A short slanted line pushed to one side; it follows the gaze, and now and then purses into a small “o”, as in “hmm”." },
  busy:     { shape: { w: 1.8, top: 0.08, bottom: 0.08 }, weight: 1.1, alpha: 1,
              anim: { kind: "mutter", follow: 0.8, tick: 0.2, open: 0.35, narrow: 0.18 },
              text: "A flat line that mutters while it reads: at each stop of the eyes it opens a hair and closes again." },
  asking:   { shape: { w: 1.1, top: 1.25, bottom: 1.25 }, weight: 1.1, alpha: 1,
              anim: { kind: "pop", from: 0.45, duration: 0.38, s: 2.4, flip: 0.14, flipDuration: 0.42, breath: 1.7, breathe: 0.06 },
              text: "An open round “o” that pops open with the alert, pops again a little each time the head tilts the other way, and breathes." },
  offline:  { shape: { w: 1.4, top: 0.04, bottom: 0.04 }, weight: 0.8, alpha: 0.6,
              anim: { kind: "still", narrow: 0.08, period: 9 },
              text: "A thin, flat, dim line. It barely moves: its width drifts by 8 % over 9 s, like the head, which is still." },
  loading:  { shape: { w: 0.7, top: 0.65, bottom: 0.65 }, weight: 1.0, alpha: 1,
              anim: { kind: "ride", lag: 0.075, bob: 0.7, open: 0.35 },
              text: "A small “o” riding the loading: on the Wave it bobs half a beat after the eyes and opens at the top." },
  error:    { shape: { w: 2.1, curve: 0.7, top: 0.08, bottom: 0.08, wave: 0.2, freq: 2 }, weight: 1.1, alpha: 1,
              anim: { kind: "wobble", drift: 0.55, shake: 0.4, tremble: 0.25, trembleFor: 0.45 },
              text: "A down-turned wavy line, its wave always drifting; it wobbles hard with the shake and again with each small tremble." },
  blocked:  { shape: { w: 1.75, curve: 0.25, top: 0.06, bottom: 0.06, wave: 0.11, freq: 4 }, weight: 1.2, alpha: 1,
              anim: { kind: "clench", jitter: 0.24, jitterHz: 9, squeeze: 0.35, press: 0.25 },
              text: "A tight, clenched zigzag line: it jitters with the tremble and squeezes shorter on the puff, then clenches again." },
};

/** done has no smile and no surprised "o": four ways the whole face says "done, and that's fine". Each candidate has
 *  its mouth (shape over MOUTH_BASE: a short line, curve < 0 lifts its corners the faintest bit) and its motion (anim),
 *  and what the rest of the face does (face). d = seconds since done began; after the hop (TIMING.hop, 0.95 s):
 *   anim.puff  — a brief exhale: by bump((d − at) / len) the mouth goes to a small soft round w × h, its curve to 0;
 *   anim.press — the line starts pressed (w × pw, height × ph) and relaxes: k = 1 − smoothstep((d − at) / len);
 *   anim.squash — widens on the crouch and the landing (× 1 − squash·hop.sy); then it breathes: top, bottom × (1 + breathe·b), w × (1 − narrow·b);
 *   face.squint — the lower lids rise (DONE_SQUINT), by squint·smoothstep((d − squintAt) / squintIn);
 *   face.nod    — the head dips once: pitch + pitch·bump, bob + bob·bump on (d − at) / len;
 *   face.sigh   — the head settles with the exhale: sy − sy·bump, bob + bob·bump on (d − at) / len.
 *  Everything of face is × the done weight (eased over timing.variant), so leaving done mid-motion never jumps. */
const DONE_MOUTHS = {
  settled: { label: "Settled", shape: { w: 1.0, top: 0.1, bottom: 0.1, curve: -0.16 }, weight: 1.1, alpha: 1,
             anim: { squash: 0.6, breathe: 0.25, narrow: 0.05, puff: { at: 0.78, len: 0.5, w: 0.62, h: 0.34 }, press: null },
             face: { squint: 0.75, squintAt: 0.8, squintIn: 0.5, nod: { at: 0.85, len: 0.75, pitch: 0.22, bob: 0.35 }, sigh: null },
             text: "The whole face, softly: after the hop the head gives a small nod while the mouth lets out a short breath, the lower lids rise a little into a content squint (the eyes stay round above), and the mouth rests as a short soft line, its corners lifted a hair." },
  exhale:  { label: "Relieved exhale", shape: { w: 1.05, top: 0.1, bottom: 0.1, curve: -0.2 }, weight: 1.1, alpha: 1,
             anim: { squash: 0.6, breathe: 0.3, narrow: 0.05, puff: { at: 0.72, len: 0.6, w: 0.68, h: 0.42 }, press: null },
             face: { squint: 0.35, squintAt: 0.9, squintIn: 0.5, nod: null, sigh: { at: 0.72, len: 0.9, sy: 0.035, bob: 0.4 } },
             text: "A “phew”: after the landing the mouth puffs very briefly as the head sinks with the breath out, then settles into a short soft line with the faintest upturn at the corners; the lower lids lift a touch." },
  squint:  { label: "Contented squint", shape: { w: 0.95, top: 0.09, bottom: 0.09, curve: -0.12 }, weight: 1.1, alpha: 1,
             anim: { squash: 0.6, breathe: 0.22, narrow: 0.04, puff: null, press: null },
             face: { squint: 1, squintAt: 0.75, squintIn: 0.55, nod: null, sigh: null },
             text: "The eyes do it: the lower lids rise from below into a soft, happy squint, the eyes still round above the cut; the mouth is a short, almost flat line, very slightly curved, that breathes." },
  nod:     { label: "A nod", shape: { w: 1.1, top: 0.09, bottom: 0.09, curve: -0.1 }, weight: 1.1, alpha: 1,
             anim: { squash: 0.6, breathe: 0.22, narrow: 0.05, puff: null, press: { at: 0.85, len: 0.7, pw: 0.78, ph: 0.8 } },
             face: { squint: 0.3, squintAt: 0.9, squintIn: 0.5, nod: { at: 0.85, len: 0.8, pitch: 0.32, bob: 0.5 }, sigh: null },
             text: "“Done.” After the hop the head dips once, a firm small nod; the mouth, a short line pressed a little, relaxes and widens as the head comes back up." },
};
/** The content squint: the lower lid's line in eye units, rising towards the centre (a cheek pushing up). */
const DONE_SQUINT = { y: -0.55, curve: 0.11 };
const DONE_ORDER = Object.keys(DONE_MOUTHS);
MOUTHS.done = DONE_MOUTHS.settled;
/** The mouth table of an expression for a face (done: the face's chosen candidate). */
const mouthOf = (name, face) => name === "done" ? DONE_MOUTHS[face ? face.opt("doneMouth") : settings.doneMouth] : MOUTHS[name];
function settleMouth(D, d, t, live, seed) {
  const A = D.anim, m = { ...MOUTH_BASE, ...D.shape }, e = d >= 0 ? entryBeat("", "done", d) : {};
  if (A.press) { const k = d < 0 ? 0 : 1 - smooth((d - A.press.at) / A.press.len); m.w *= lerp(1, A.press.pw, k); m.top *= lerp(1, A.press.ph, k); m.bottom *= lerp(1, A.press.ph, k); }
  if (A.puff) { const k = d < 0 ? 0 : bump((d - A.puff.at) / A.puff.len); m.w = lerp(m.w, A.puff.w, k); m.top = lerp(m.top, A.puff.h, k); m.bottom = lerp(m.bottom, A.puff.h, k); m.curve *= 1 - k; }
  m.w *= 1 - A.squash * (e.sy || 0);
  if (live) { const b = breathAt(t, seed); m.top *= 1 + A.breathe * b; m.bottom *= 1 + A.breathe * b; m.w *= 1 - A.narrow * b; }
  return m;
}
/** What the rest of the face does for a done candidate at d (still: at rest): head deltas and the squint amount. */
function doneFace(D, d, still) {
  const F = D.face, out = { pitch: 0, bob: 0, sy: 0, squint: F.squint * (still ? 1 : smooth((d - F.squintAt) / F.squintIn)) };
  if (still) return out;
  if (F.nod) { const k = bump((d - F.nod.at) / F.nod.len); out.pitch += F.nod.pitch * k; out.bob += F.nod.bob * k; }
  if (F.sigh) { const k = bump((d - F.sigh.at) / F.sigh.len); out.sy -= F.sigh.sy * k; out.bob += F.sigh.bob * k; }
  return out;
}

// =============================================================================================
// Heads: 48 points, clockwise from the top centre, in the 32-unit square. Each head says where
// its eyes and mouth sit and the base it squashes and tilts about.
// =============================================================================================
const HN = 48;
function superellipse(a, bTop, bBottom, nTop, nBottom, cx, cy) {
  const p = [];
  for (let i = 0; i < HN; i++) {
    const th = -Math.PI / 2 + (2 * Math.PI * i) / HN, c = Math.cos(th), s = Math.sin(th);
    const up = s < 0, n = up ? nTop : nBottom, b = up ? bTop : bBottom;
    p.push([cx + a * Math.sign(c) * Math.abs(c) ** (2 / n), cy + b * Math.sign(s) * Math.abs(s) ** (2 / n)]);
  }
  return p;
}
function stadium(a, r, cx, cy) {
  const L = a - r, P = 4 * L + 2 * Math.PI * r, p = [];
  for (let i = 0; i < HN; i++) {
    let s = (i * P) / HN, x, y;
    if (s < L) { x = s; y = -r; }
    else if ((s -= L) < Math.PI * r) { const t = -Math.PI / 2 + s / r; x = L + r * Math.cos(t); y = r * Math.sin(t); }
    else if ((s -= Math.PI * r) < 2 * L) { x = L - s; y = r; }
    else if ((s -= 2 * L) < Math.PI * r) { const t = Math.PI / 2 + s / r; x = -L + r * Math.cos(t); y = r * Math.sin(t); }
    else { s -= Math.PI * r; x = -L + s; y = -r; }
    p.push([cx + x, cy + y]);
  }
  return p;
}
/** Resample a dense closed outline to HN points spread evenly by length, clockwise from the top centre. */
function resample(dense, cx) {
  let start = 0, best = Infinity;
  dense.forEach(([x, y], i) => { const sc = Math.abs(x - cx) * 4 + y; if (y < dense.reduce((m, p) => Math.min(m, p[1]), Infinity) + 3 && sc < best) { best = sc; start = i; } });
  let ring = [...dense.slice(start), ...dense.slice(0, start)];
  if (ring[1][0] < ring[0][0]) ring = [ring[0], ...ring.slice(1).reverse()];
  const seg = ring.map((p, i) => Math.hypot(ring[(i + 1) % ring.length][0] - p[0], ring[(i + 1) % ring.length][1] - p[1]));
  const total = seg.reduce((a, b) => a + b, 0), out = [];
  let i = 0, acc = 0;
  for (let k = 0; k < HN; k++) {
    const want = (k * total) / HN;
    while (acc + seg[i] < want) { acc += seg[i]; i++; }
    const f = seg[i] ? (want - acc) / seg[i] : 0, a = ring[i], b = ring[(i + 1) % ring.length];
    out.push([lerp(a[0], b[0], f), lerp(a[1], b[1], f)]);
  }
  return out;
}
/** A convex core polygon (clockwise on screen, relative to the centre) grown by a disc of radius r: a polygon with round corners. */
function roundedCore(core, r, cx, cy) {
  const n = core.length, dense = [];
  const normal = (a, b) => { const dx = b[0] - a[0], dy = b[1] - a[1], l = Math.hypot(dx, dy); return [dy / l, -dx / l]; };
  for (let i = 0; i < n; i++) {
    const prev = core[(i - 1 + n) % n], c = core[i], next = core[(i + 1) % n];
    const n0 = normal(prev, c), n1 = normal(c, next);
    let a0 = Math.atan2(n0[1], n0[0]), a1 = Math.atan2(n1[1], n1[0]);
    while (a1 < a0) a1 += 2 * Math.PI;
    for (let j = 0; j <= 16; j++) { const a = lerp(a0, a1, j / 16); dense.push([cx + c[0] + r * Math.cos(a), cy + c[1] + r * Math.sin(a)]); }
    const e0 = [c[0] + r * n1[0], c[1] + r * n1[1]], e1 = [next[0] + r * n1[0], next[1] + r * n1[1]];
    for (let j = 1; j < 24; j++) dense.push([cx + lerp(e0[0], e1[0], j / 24), cy + lerp(e0[1], e1[1], j / 24)]);
  }
  return resample(dense, cx);
}
/** A soft closed curve from a parametric function of t in [0, 2π) starting at the top, relative to the centre. */
function curve(f, cx, cy) {
  const dense = [];
  for (let i = 0; i < 720; i++) { const t = -Math.PI / 2 + (2 * Math.PI * i) / 720, [x, y] = f(Math.cos(t), Math.sin(t), t); dense.push([cx + x, cy + y]); }
  return resample(dense, cx);
}
const spow = (v, e) => Math.sign(v) * Math.abs(v) ** e;
const HEAD_KINDS = {
  superellipse: (d) => superellipse(d.a, d.bTop, d.bBottom, d.nTop, d.nBottom, d.cx, d.cy),
  stadium: (d) => stadium(d.a, d.r, d.cx, d.cy),
  rounded: (d) => roundedCore(d.core, d.r, d.cx, d.cy),
  egg: (d) => curve((c, s) => [d.a * spow(c, 2 / d.n) * (1 + d.taper * s), d.b * spow(s, 2 / d.n)], d.cx, d.cy),
  bean: (d) => curve((c, s) => { const x = d.a * spow(c, 2 / d.n), y = d.b * spow(s, 2 / d.n); return [x, y + (s < 0 ? d.dent * Math.exp(-((x / (d.dentWidth * d.a)) ** 2)) * -s : 0)]; }, d.cx, d.cy),
  eared: (d) => curve((c, s) => { const x = d.a * spow(c, 2 / d.n), y = d.b * spow(s, 2 / d.n); return [x + Math.sign(c) * d.ear * Math.exp(-(((y - d.earY) / d.earWidth) ** 2)) * Math.abs(c) ** 10, y]; }, d.cx, d.cy),
  cloud: (d) => curve((c, s, t) => { const k = 1 + d.puff * Math.cos(d.puffs * (t + Math.PI / 2)); return [d.a * spow(c, 2 / d.n) * k, d.b * spow(s, 2 / d.n) * k]; }, d.cx, d.cy),
};
const HEAD_DEFS = {
  squircle: { label: "Squircle", kind: "superellipse", a: 13, bTop: 12.3, bBottom: 12.3, nTop: 4, nBottom: 4, cx: 16, cy: 16.5, eyesY: 15.6, spread: 6.1, mouthY: 21.6, base: 28.8 },
  dome:     { label: "Dome",     kind: "superellipse", a: 14.6, bTop: 11.6, bBottom: 7.6, nTop: 2.3, nBottom: 4.5, cx: 16, cy: 18.6, eyesY: 17.4, spread: 6.3, mouthY: 22.4, base: 26.2 },
  pill:     { label: "Pill",     kind: "stadium", a: 14.6, r: 10, cx: 16, cy: 16.5, eyesY: 16.2, spread: 6.5, mouthY: 21.4, base: 26.5 },
  circle:   { label: "Circle",   kind: "superellipse", a: 13.4, bTop: 13.4, bBottom: 13.4, nTop: 2, nBottom: 2, cx: 16, cy: 16.4, eyesY: 15.4, spread: 5.8, mouthY: 21.6, base: 29.8 },
  hexagon:  { label: "Soft hexagon", kind: "rounded", core: [[-6.2, -9.2], [6.2, -9.2], [11, 0], [6.2, 9.2], [-6.2, 9.2], [-11, 0]], r: 3.6, cx: 16, cy: 16.5, eyesY: 16, spread: 6.1, mouthY: 21.4, base: 29.3 },
  tv:       { label: "TV",       kind: "rounded", core: [[-9.2, -8.4], [9.2, -8.4], [10.4, 7.8], [-10.4, 7.8]], r: 3.8, cx: 16, cy: 16.6, eyesY: 16.1, spread: 6.2, mouthY: 21.4, base: 28.2 },
  bean:     { label: "Bean",     kind: "bean", a: 14.2, b: 11.4, n: 2.6, dent: 2.2, dentWidth: 0.34, cx: 16, cy: 17.2, eyesY: 17.2, spread: 6.2, mouthY: 22.2, base: 28.6 },
  egg:      { label: "Egg",      kind: "egg", a: 13, b: 13.8, n: 2.2, taper: 0.12, cx: 16, cy: 16.4, eyesY: 17.4, spread: 5.5, mouthY: 23.1, base: 30.2 },
  eared:    { label: "Capsule with ears", kind: "eared", a: 11.8, b: 11.8, n: 3.2, ear: 2.6, earY: -0.4, earWidth: 2.4, cx: 16, cy: 16.6, eyesY: 16.4, spread: 5.4, mouthY: 22.4, base: 28.4 },
  cloud:    { label: "Cloud",    kind: "cloud", a: 13, b: 12.2, n: 3.6, puff: 0.028, puffs: 12, cx: 16, cy: 16.5, eyesY: 16, spread: 5.8, mouthY: 21.6, base: 28.9 },
};
const HEADS = Object.fromEntries(Object.entries(HEAD_DEFS).map(([k, d]) => [k, {
  pts: HEAD_KINDS[d.kind](d),
  eyesY: d.eyesY, spread: d.spread, mouthY: d.mouthY, base: d.base, cy: d.cy,
}]));

// =============================================================================================
// Expressions. look: where the head and eyes rest (yaw, pitch in [-1, 1]; roll in degrees;
// gx, gy gaze in [-1, 1]; bob, hx in units; sx, sy head scale). blink: [[min, max] s, double].
// =============================================================================================
const EXPRESSIONS = {
  // Flottille's own, added after v8: a bot at rest. The numbers are the product's.
  awake:    { label: "At rest — awake (made in Flottille)", eye: "round", weight: 0.6, lid: 0,  look: {},                                             motion: "glance",  blink: [[2.8, 7], 0.15],   tone: { alpha: 1,   grey: 0 },    glint: 1 },
  asleep:   { label: "At rest — asleep",            eye: "sleep",  weight: 1.2,  lid: 0,    look: { pitch: 0.25, bob: 0.8, roll: 3, sy: 0.97 },     motion: "breathe", blink: null,               tone: { alpha: 1,   grey: 0 },    glint: 0.35, calm: true },
  thinking: { label: "Working — thinking",          eye: "soft",   weight: 0.6,  lid: 0,    look: { yaw: -0.12, roll: -3, gx: 0.38, gy: -0.55 },  motion: "ponder",  blink: [[2.4, 6.5], 0.15], tone: { alpha: 1,   grey: 0 },    glint: 1 },
  busy:     { label: "Working — busy",              eye: "focus",  weight: 0.6,  lid: 0,    look: { pitch: 0.18, gy: 0.5 },                     motion: "scan",    blink: [[1.8, 4.8], 0.2],  tone: { alpha: 1,   grey: 0 },    glint: 1 },
  asking:   { label: "A question waiting for you",  eye: "wide",   weight: 0.6,  lid: 0,    look: { pitch: -0.15, roll: -8, bob: -0.4 },          motion: "ask",     blink: [[2.2, 5.2], 0.3],  tone: { alpha: 1,   grey: 0 },    glint: 1.25 },
  offline:  { label: "Offline — asleep and dimmed", eye: "sleep",  weight: 1.2,  lid: 0,    look: { pitch: 0.3, bob: 1, sy: 0.96 },                motion: "none",    blink: null,               tone: { alpha: 0.5, grey: 0.85 }, glint: 0.2, calm: true },
  loading:  { label: "Loading",                     eye: "round",  weight: 0.6,  lid: 0,    look: { load: 1 },                                     motion: "spin",    blink: null,  tone: { alpha: 1,   grey: 0 },    glint: 1 },
  done:     { label: "Event — done",                eye: "happy",  weight: 0.6,  lid: 0,    look: { pitch: -0.1 },                                motion: "sway",    blink: null,               tone: { alpha: 1,   grey: 0 },    glint: 1.2 },
  error:    { label: "Event — error",               eye: "sad",    weight: 0.6,  lid: 0,    look: { pitch: 0.15, bob: 0.3, drop: 0.5 },           motion: "tremble", blink: [[3.5, 7], 0.1],    tone: { alpha: 1,   grey: 0 },    glint: 1 },
  blocked:  { label: "Event — blocked",             eye: "angry",  weight: 0.6,  lid: 0,    look: { pitch: 0.2, bob: 0.4, drop: 0.7 },             motion: "fume",    blink: null,  tone: { alpha: 1,   grey: 0 },    glint: 0.8 },
};
const ORDER = ["awake", "asleep", "thinking", "busy", "asking", "offline", "loading", "done", "error", "blocked"];

/** How long a change takes, by where it goes. */
function changeLength(from, to) {
  const c = TIMING.change;
  if (to === "asleep") return c.toAsleep;
  if (to === "offline") return c.toOffline;
  if (from === "asleep" || from === "offline") return c.fromSleep;
  if (to === "error") return c.toError;
  if (to === "loading") return c.toLoading;
  return c.default;
}

/** Anger: a tremble while the eyes settle, then a quick puff. `d` in seconds. */
function fume(d, phase) {
  const F = TIMING.fume, out = {};
  const on = smooth((d - F.trembleFrom) / F.trembleIn) * (1 - smooth((d - F.trembleTo + F.trembleOut) / F.trembleOut));
  if (on > 0) { out.yaw = F.yaw * Math.sin(2 * Math.PI * F.yawHz * d + phase) * on; out.roll = F.rollDeg * Math.sin(2 * Math.PI * F.rollHz * d + 1.3 * phase) * on; }
  const u = d - F.trembleTo;
  const pop = u < 0 ? 0 : u < F.popRise ? smooth(u / F.popRise) : 1 - outCubic((u - F.popRise) / F.popFall);
  if (pop > 0) { out.sx = F.pop * pop; out.sy = F.pop * pop; }
  return out;
}

/** What a change says on the way: deltas that are nothing at both ends. `d` is seconds since it began. */
function entryBeat(from, to, d) {
  const out = {};
  if (d < 0) return out;
  if (to === "done") {
    const h = TIMING.hop, a = h.anticipate, r = a + h.rise, f = r + h.fall, l = f + h.land, s = l + h.settle;
    let sy = 0, sx = 0, bob = 0;
    if (d < a) { const e = smooth(d / a); sy = -0.12 * e; sx = 0.08 * e; bob = 0.4 * e; }
    else if (d < r) { const e = outCubic((d - a) / h.rise); sy = lerp(-0.12, 0.08, e); sx = lerp(0.08, -0.05, e); bob = lerp(0.4, -h.height, e); }
    else if (d < f) { const e = inCubic((d - r) / h.fall); sy = lerp(0.08, 0, e); sx = lerp(-0.05, 0, e); bob = lerp(-h.height, 0, e); }
    else if (d < l) { const e = outCubic((d - f) / h.land); sy = -0.1 * e; sx = 0.07 * e; }
    else if (d < s) { const e = outBack((d - l) / h.settle, 1.6); sy = lerp(-0.1, 0, e); sx = lerp(0.07, 0, e); }
    Object.assign(out, { sy, sx, bob });
  } else if (to === "error") {
    const x = d / TIMING.shake.duration;
    if (x < 1) { const w = Math.sin(2 * Math.PI * TIMING.shake.hz * d) * (1 - x) ** 2 * smooth(d / TIMING.shake.easeIn); out.hx = TIMING.shake.x * w; out.roll = TIMING.shake.rollDeg * w; }
  } else if (to === "asking") {
    const x = d / TIMING.alert.duration;
    if (x < 1) {
      const dip = x < 0.17 ? smooth(x / 0.17) : 1 - smooth((x - 0.17) / 0.2);
      const up = x < 0.17 ? 0 : bump((x - 0.17) / 0.83);
      out.sy = -0.05 * dip + 0.07 * up; out.sx = 0.04 * dip - 0.03 * up; out.bob = -1.3 * up;
    }
  } else if (to === "blocked") {
    Object.assign(out, fume(d, 0));
  }
  if ((from === "asleep" || from === "offline") && to !== "asleep" && to !== "offline") {
    const q = d / TIMING.wake.duration; out.sy = (out.sy || 0) + 0.07 * bump(q); out.sx = (out.sx || 0) - 0.03 * bump(q);
  }
  return out;
}

// =============================================================================================
// Settings shared by the page, and detail per size
// =============================================================================================
const settings = { asWindow: false, loading: "wave", mouth: "on", doneMouth: "settled", eyes: "round", turn: "turn", head: "squircle", life: true, reduced: false, colour: "#2ec4b6" };
const COLOURS = ["#2ec4b6", "#4ea8ff", "#9b7bff", "#ff6b8b", "#f4a259", "#7bd389", "#e6e8ee"];
const NEUTRAL = [138, 143, 152];
const EYE_INK = "#111318";
const hex = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
const rgbStr = (c, grey) => `rgb(${c.map((v, i) => Math.round(lerp(v, NEUTRAL[i], grey))).join(",")})`;

/** Tuned for 22 px first (the sidebar rows): bigger eyes a touch further apart, deeper lids, heavier lines,
 *  wider gestures, and a glint drawn a little larger. No glint at 16 px, where it would be a speck;
 *  a second, smaller glint from 40 px. lid scales every lid cut towards the eye's centre (< 1: deeper). */
const DETAIL = {
  16:  { key: 16,  eye: 1.19, spread: 1,    weight: 1.5,  gain: 1.2,  lid: 0.8,  glint: 0,    glint2: false, mouth: 1.25, mouthWave: 0.35 },
  22:  { key: 22,  eye: 1.2,  spread: 1.04, weight: 1.32, gain: 1.12, lid: 0.85, glint: 1.3,  glint2: false, mouth: 1.35, mouthWave: 0.8 },
  40:  { key: 40,  eye: 1.05, spread: 1,    weight: 1.08, gain: 1.04, lid: 0.95, glint: 1,    glint2: true,  mouth: 1.3,  mouthWave: 1 },
  128: { key: 128, eye: 1,    spread: 1,    weight: 1,    gain: 1,    lid: 1,    glint: 1,    glint2: true,  mouth: 1.25, mouthWave: 1 },
};
/** v10. The outlines an eye may start from; the lids cut them all the same way. */
const EYE_FORMS = {
  round: ellipse,
  square: (rx, ry) => ellipse(1, 1).map(([x, y]) => [rx * spow(x, 0.38), ry * spow(y, 0.38)]),
  almond: (rx, ry) => ellipse(1, 1).map(([x, y]) => [1.08 * rx * x, 0.98 * ry * y * Math.max(0, 1 - x * x) ** 0.3 - 0.8 * x]),
};
function buildForm(def, form) {
  const base = EYE_FORMS[form](def.rx, def.ry);
  return base.map(([x, y]) => { if (def.top !== undefined) y = Math.max(y, def.top + (def.topSlope || 0) * x); if (def.bottom !== undefined) y = Math.min(y, def.bottom + (def.bottomSlope || 0) * x); return [x, y]; });
}
const FORMS_BY = {};
function formsFor(det, form) { return FORMS_BY[form + det.key] ||= Object.fromEntries(Object.entries(EYE_DEFS).map(([k, d]) => [k, buildForm({ ...d, top: d.top === undefined ? undefined : d.top * det.lid, bottom: d.bottom === undefined ? undefined : d.bottom * det.lid }, form)])); }
const EYES_BY = {};
/** The eye shapes for one size: every lid cut moved towards the centre by DETAIL.lid. */
function eyesFor(det) {
  return EYES_BY[det.key] ||= Object.fromEntries(Object.entries(EYE_DEFS).map(([k, d]) => [k, build(d.kind === "lidded"
    ? { ...d, top: d.top === undefined ? undefined : d.top * det.lid, bottom: d.bottom === undefined ? undefined : d.bottom * det.lid } : d)]));
}
const detailFor = (px) => DETAIL[px <= 16 ? 16 : px <= 22 ? 22 : px <= 40 ? 40 : 128];

// =============================================================================================
// One face
// =============================================================================================
/** The glints, in eye radii from the round eye's centre. glint (per expression) scales them: above 1 larger
 *  (asking, done), below 1 smaller and dimmer (asleep, offline). */
const GLINT = { at: [0.34, -0.4], radius: 0.22, opacity: 0.88, follow: 0.18, lidPower: 0.7, dimSize: 0.75, second: { at: [-0.3, 0.42], radius: 0.42, opacity: 0.5 },
  fit: { margin: 0.09, steps: 8, push: 0.8, fadeFrom: 0.35, fadeBand: 0.3 } };
/** The eye's visible outline as drawn (the quadratic through the midpoints), sampled 3 points a segment. */
function curveOf(pts) {
  const n = pts.length, out = [], m = (a, b) => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
  for (let i = 0; i < n; i++) {
    const a = m(pts[(i - 1 + n) % n], pts[i]), c = pts[i], e = m(pts[i], pts[(i + 1) % n]);
    for (let k = 0; k < 3; k++) { const t = k / 3, u = 1 - t; out.push([u * u * a[0] + 2 * u * t * c[0] + t * t * e[0], u * u * a[1] + 2 * u * t * c[1] + t * t * e[1]]); }
  }
  return out;
}
/** Signed distance from p to a closed outline (inside > 0), and the nearest point on it. */
function edgeDistance(poly, p) {
  let best = Infinity, near = p, inside = false;
  for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
    const a = poly[j], b = poly[i], dx = b[0] - a[0], dy = b[1] - a[1], l = dx * dx + dy * dy;
    const t = l ? clamp(((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l) : 0, q = [a[0] + t * dx, a[1] + t * dy], dd = Math.hypot(p[0] - q[0], p[1] - q[1]);
    if (dd < best) { best = dd; near = q; }
    if ((a[1] > p[1]) !== (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]) inside = !inside;
  }
  return { d: inside ? best : -best, near };
}
/** A glint fitted to what the lids leave of the eye: from its place on the round eye it is pushed away from the
 *  nearest edge until it clears it by margin (rx·fit.margin), its radius is what room is left (never more than r0),
 *  and it fades out as that room falls below fadeFrom of r0. Continuous in every input: no jump between frames. */
function fitGlint(poly, at, r0, rx) {
  const F = GLINT.fit, mg = rx * F.margin;
  let c = at;
  for (let k = 0; k < F.steps; k++) {
    const { d, near } = edgeDistance(poly, c), need = r0 + mg - d;
    if (need <= 0.001) break;
    const vx = c[0] - near[0], vy = c[1] - near[1], l = Math.hypot(vx, vy) || 1, sgn = d >= 0 ? 1 : -1;
    c = [c[0] + sgn * vx / l * need * F.push, c[1] + sgn * vy / l * need * F.push];
  }
  const room = edgeDistance(poly, c).d - mg, r = Math.max(0, Math.min(r0, room));
  const k = r0 > 0 ? smooth((r / r0 - F.fadeFrom) / F.fadeBand) : 0;
  return { c, r, fade: k };
}
const SVGNS = "http://www.w3.org/2000/svg";

/** A closed curve through the midpoints of an outline, each point a control. */
function smoothPath(pts) {
  const n = pts.length, f = (v) => v.toFixed(2), m = (a, b) => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
  const first = m(pts[n - 1], pts[0]);
  let d = `M${f(first[0])} ${f(first[1])}`;
  for (let i = 0; i < n; i++) { const c = pts[i], e = m(c, pts[(i + 1) % n]); d += `Q${f(c[0])} ${f(c[1])} ${f(e[0])} ${f(e[1])}`; }
  return d + "Z";
}

// =============================================================================================
// v9. Everything above is v8's engine, untouched. Below: the proposal.
//
// EVENTS. An expression is a resting look plus a few acts. An act is a short score that starts and
// ends at nothing, so between two acts no frame is drawn. A score is made of three kinds of line:
//   gaze: [at, x, y]                         the eyes jump there (saccade), the head follows
//   env:  [channel, at, rise, hold, fall, amount]   a value that goes up, holds, comes back
//   osc:  [channel, at, length, hz, amount]         a tremble that dies out
// Channels: the head's (yaw pitch roll gx gy bob hx sx sy lid squint eyL eyR) and the mouth's
// (mOpen mWide mCurve mRound mDx mDy mPhase).
// =============================================================================================
const FOLLOW_ACT = 0.42;
const ACTS = {
  // at rest
  aside:     { len: 2.3, aside: true, mirror: true, gaze: [[0, 1, 1], [1.5, 0, 0]] },
  slowBlink: { len: 0.9, env: [["lid", 0, 0.2, 0.16, 0.34, 1], ["squint", 0, 0.2, 0.3, 0.38, 0.5]] },
  hum:       { len: 1.9, mirror: true, env: [["roll", 0, 0.34, 0.12, 0.34, 4.5], ["roll", 0.86, 0.34, 0.12, 0.4, -4.5], ["mOpen", 0.1, 0.14, 0.2, 0.16, 0.34], ["mOpen", 0.95, 0.14, 0.24, 0.2, 0.34], ["mWide", 0.1, 0.14, 1.0, 0.2, -0.3], ["squint", 0, 0.3, 1.2, 0.35, 0.35]] },
  breath:    { len: 2.4, env: [["sy", 0, 0.8, 0.1, 0.9, 0.045], ["sx", 0, 0.8, 0.1, 0.9, -0.018], ["bob", 0, 0.8, 0.1, 0.9, -0.4], ["mRound", 1.0, 0.25, 0.2, 0.5, 0.55]] },
  sleepBreath: { len: 4.3, env: [["sy", 0, 1.9, 0.1, 2.3, 0.05], ["sx", 0, 1.9, 0.1, 2.3, -0.022], ["bob", 0, 1.9, 0.1, 2.3, -0.5], ["mOpen", 0, 1.9, 0.1, 2.3, 0.4]] },
  // hears a message: over any face
  mmhm:      { len: 1.05, env: [["pitch", 0, 0.16, 0, 0.2, 0.55], ["bob", 0, 0.16, 0, 0.2, 1.1], ["pitch", 0.46, 0.16, 0, 0.3, 0.4], ["bob", 0.46, 0.16, 0, 0.3, 0.8], ["sy", 0, 0.14, 0.5, 0.35, 0.03], ["mOpen", 0.1, 0.1, 0.05, 0.15, 0.2]] },
  // works
  readLine:  { len: 1.6, gaze: [[0, -0.62, -0.05], [0.24, -0.2, -0.05], [0.48, 0.24, -0.05], [0.72, 0.62, -0.05], [1.04, 0, 0]],
               env: [["mOpen", 0.02, 0.07, 0.02, 0.1, 0.36], ["mOpen", 0.27, 0.07, 0.02, 0.1, 0.5], ["mOpen", 0.51, 0.07, 0.02, 0.1, 0.3], ["mOpen", 0.75, 0.07, 0.02, 0.12, 0.45], ["mWide", 0, 0.1, 0.8, 0.15, -0.18]] },
  mutter:    { len: 1.3, env: [["mOpen", 0, 0.07, 0.02, 0.09, 0.5], ["mOpen", 0.2, 0.07, 0.03, 0.1, 0.7], ["mOpen", 0.5, 0.06, 0.02, 0.09, 0.4], ["mOpen", 0.7, 0.07, 0.04, 0.12, 0.62], ["mWide", 0, 0.1, 0.75, 0.18, -0.28], ["pitch", 0.2, 0.2, 0, 0.3, 0.2], ["roll", 0, 0.3, 0.3, 0.4, 2.5]] },
  // waiting, candidate A (v8's thinking)
  across:    { len: 3.2, gaze: [[0, -0.86, 0.04], [2.4, 0, 0]], env: [["roll", 0.05, 0.5, 1.8, 0.5, 6]] },
  hm:        { len: 1.6, env: [["mRound", 0, 0.2, 0.8, 0.3, 1], ["roll", 0, 0.35, 0.5, 0.4, -3], ["lid", 0.1, 0.25, 0.6, 0.3, 0.22]] },
  // waiting, candidate B: watches others work
  goesBy:    { len: 2.6, env: [["gx", 0, 0.8, 0.7, 0.8, 1.32], ["yaw", 0.1, 0.85, 0.6, 0.85, 0.7], ["roll", 0.1, 0.85, 0.6, 0.85, 3.5], ["mRound", 0.75, 0.2, 0.3, 0.25, 0.7]] },
  followsNod: { len: 1.5, env: [["bob", 0, 0.2, 0, 0.26, 0.8], ["pitch", 0, 0.2, 0, 0.26, 0.4], ["bob", 0.55, 0.2, 0, 0.3, 0.6], ["pitch", 0.55, 0.2, 0, 0.3, 0.3]] },
  glanceBack: { len: 1.9, gaze: [[0, 0.62, -0.1], [1.1, 0, 0]] },
  // has a message for you
  leanIn:    { len: 1.7, env: [["sx", 0, 0.35, 0.5, 0.5, 0.05], ["sy", 0, 0.35, 0.5, 0.5, 0.07], ["pitch", 0, 0.35, 0.5, 0.5, 0.2], ["mWide", 0.1, 0.25, 0.5, 0.4, -0.2]] },
  youAwayYou: { len: 2.4, mirror: true, gaze: [[0, 0.75, 0.55], [0.95, 0, 0]], env: [["bob", 1.05, 0.14, 0, 0.18, -0.9], ["squint", 1.0, 0.2, 0.5, 0.4, 0.3]] },
  aboutTo:   { len: 1.5, env: [["mOpen", 0.1, 0.16, 0.16, 0.2, 0.5], ["sy", 0, 0.28, 0.2, 0.4, 0.05], ["bob", 0, 0.28, 0.2, 0.4, -0.5], ["mWide", 0.75, 0.15, 0.2, 0.3, 0.35]] },
  hm2:       { len: 1.5, mirror: true, gaze: [[0, 0.42, -1.35], [0.95, 0, 0]], env: [["opR", 0, 0.12, 0.8, 0.2, 1], ["opL", 0.05, 0.14, 0.7, 0.2, 0.45], ["roll", 0, 0.25, 0.6, 0.3, -5], ["mRound", 0.1, 0.12, 0.4, 0.18, 1], ["mOpen", 0.18, 0.12, 0.16, 0.18, 0.3]] },
  nono:      { len: 1.15, osc: [["hx", 0.05, 1.0, 2.6, 0.7]], env: [["yaw", 0, 0.14, 0, 0.16, -0.5], ["yaw", 0.2, 0.15, 0, 0.17, 0.55], ["yaw", 0.42, 0.15, 0, 0.17, -0.5], ["yaw", 0.64, 0.15, 0, 0.22, 0.32], ["mOpen", 0.05, 0.07, 0.05, 0.1, 0.75], ["mWide", 0.05, 0.07, 0.05, 0.1, -0.4], ["mOpen", 0.46, 0.07, 0.06, 0.12, 0.85], ["mWide", 0.46, 0.07, 0.06, 0.12, -0.45], ["lid", 0, 0.12, 0.75, 0.2, 0.28]] },
  // has a message, candidate D: cannot keep still
  puffAway:  { len: 2.5, mirror: true, gaze: [[0, 0.8, -0.35], [1.35, 0, 0]], env: [["mRound", 0.2, 0.25, 0.45, 0.12, 0.9], ["mOpen", 0.2, 0.25, 0.45, 0.12, 0.22], ["sx", 0.2, 0.25, 0.45, 0.14, 0.05], ["sy", 0.95, 0.12, 0.05, 0.4, -0.05], ["bob", 1.5, 0.13, 0.02, 0.15, -1.7], ["sy", 1.8, 0.07, 0, 0.16, -0.05]] },
  hops:      { len: 1.15, env: [["sy", 0, 0.09, 0, 0.08, -0.07], ["bob", 0.1, 0.14, 0.02, 0.15, -2.1], ["sy", 0.4, 0.06, 0, 0.1, -0.08], ["bob", 0.5, 0.12, 0.02, 0.14, -1.5], ["sy", 0.77, 0.07, 0, 0.18, -0.06], ["roll", 0.1, 0.16, 0.1, 0.2, 5], ["roll", 0.5, 0.16, 0.1, 0.25, -5]] },
  // D2: the same man, further
  tapTap:    { len: 0.62, env: [["bob", 0, 0.07, 0, 0.08, -1.5], ["sy", 0.14, 0.04, 0, 0.06, -0.07], ["bob", 0.22, 0.07, 0, 0.09, -1.7], ["sy", 0.38, 0.05, 0, 0.15, -0.08], ["pitch", 0.36, 0.08, 0, 0.16, 0.3]] },
  hopHop:    { len: 1.2, mirror: true, env: [["sy", 0, 0.08, 0, 0.08, -0.1], ["bob", 0.09, 0.14, 0.02, 0.15, -3], ["sy", 0.4, 0.05, 0, 0.09, -0.11], ["bob", 0.49, 0.13, 0.02, 0.15, -2.7], ["sy", 0.79, 0.06, 0, 0.2, -0.1], ["roll", 0.09, 0.16, 0.05, 0.2, 7], ["roll", 0.5, 0.16, 0.05, 0.24, -7], ["mWide", 0.05, 0.1, 0.7, 0.2, -0.25]] },
  leanGrow:  { len: 1.7, env: [["sx", 0, 0.3, 0.75, 0.22, 0.09], ["sy", 0, 0.3, 0.75, 0.22, 0.1], ["pitch", 0, 0.3, 0.75, 0.22, 0.35], ["grow", 0.1, 0.55, 0.45, 0.2, 0.17], ["mWide", 0.1, 0.2, 0.75, 0.2, -0.35], ["bob", 1.3, 0.07, 0, 0.12, -0.9]] },
  huffWell:  { len: 3, mirror: true, gaze: [[0, 0.55, -1.3], [1.75, 0, 0]], env: [["roll", 0, 0.3, 1.2, 0.2, 7], ["sx", 0.25, 0.4, 0.35, 0.12, 0.09], ["mWide", 0.25, 0.3, 0.45, 0.1, -0.5], ["mOpen", 1.12, 0.09, 0.22, 0.2, 0.42], ["mWide", 1.12, 0.09, 0.22, 0.2, -0.5], ["sy", 1.1, 0.14, 0.15, 0.3, -0.06],
               ["bob", 1.75, 0.1, 0.02, 0.15, -2.4], ["sy", 2.02, 0.06, 0, 0.18, -0.07], ["grow", 1.75, 0.12, 0.5, 0.3, 0.18], ["roll", 1.85, 0.16, 0.45, 0.3, -9], ["mOpen", 1.95, 0.08, 0.05, 0.12, 0.6]] },
  bigSigh:   { len: 2.6, env: [["sy", 0, 0.45, 0.05, 0.3, 0.05], ["sy", 0.65, 0.45, 0.3, 0.9, -0.07], ["bob", 0.6, 0.5, 0.3, 0.9, 1.4], ["pitch", 0.6, 0.5, 0.3, 0.9, 0.35], ["lid", 0.55, 0.35, 0.5, 0.8, 0.5], ["mRound", 0.6, 0.15, 0.4, 0.4, 0.9]] },
  // done, error, held, loading
  joy:       { len: 1.7, mirror: true, env: [["sy", 0, 0.08, 0, 0.08, -0.08], ["bob", 0.09, 0.15, 0.02, 0.16, -2.2], ["sy", 0.42, 0.06, 0, 0.14, -0.07], ["roll", 0.05, 0.2, 0.05, 0.22, 8], ["roll", 0.48, 0.22, 0.05, 0.24, -7], ["roll", 0.95, 0.2, 0.05, 0.3, 4], ["mOpen", 0.05, 0.1, 0.3, 0.2, 0.55], ["squint", 0, 0.2, 1.1, 0.35, 0.3]] },
  ohno:      { len: 2.3, osc: [["hx", 0.55, 1.1, 3, 1.7], ["roll", 0.55, 1.1, 3, 7]], env: [["mRound", 0, 0.1, 0.35, 0.2, 1], ["mOpen", 0, 0.1, 0.35, 0.2, 0.75], ["opL", 0, 0.08, 0.35, 0.25, 1], ["opR", 0, 0.08, 0.35, 0.25, 1], ["bob", 0.55, 0.4, 0.6, 0.7, 1], ["sy", 0.55, 0.4, 0.6, 0.7, -0.05], ["mPhase", 0.6, 1.5, 0, 0, 12.56637]] },
  nod:       { len: 0.9, env: [["pitch", 0, 0.26, 0.04, 0.4, 0.34], ["bob", 0, 0.26, 0.04, 0.4, 0.6], ["squint", 0, 0.3, 0.1, 0.45, 0.25]] },
  tremble:   { len: 0.75, osc: [["hx", 0, 0.55, 5.5, 0.7], ["roll", 0, 0.55, 5.5, 2]], env: [["mPhase", 0, 0.7, 0, 0, 6.28318]] },
  sigh:      { len: 1.9, env: [["bob", 0, 0.6, 0.1, 0.9, 0.8], ["sy", 0, 0.6, 0.1, 0.9, -0.04], ["lid", 0, 0.5, 0.3, 0.7, 0.3], ["mWide", 0, 0.6, 0.1, 0.9, -0.2]] },
  huff:      { len: 0.85, osc: [["yaw", 0, 0.5, 12, 0.05], ["roll", 0, 0.5, 9, 1.4]], env: [["sx", 0.5, 0.07, 0, 0.2, 0.045], ["sy", 0.5, 0.07, 0, 0.2, 0.045], ["mWide", 0.46, 0.08, 0, 0.24, -0.35]] },
  wave:      { len: 1.0, env: [["eyL", 0, 0.24, 0, 0.28, -2], ["eyR", 0.2, 0.24, 0, 0.28, -2], ["mDy", 0.38, 0.22, 0, 0.26, -0.9]] },
};
/** When an act really moves (a glance that holds draws nothing): [from, to] pairs, computed once. */
function timed(a) {
  a.moves = [
    ...(a.gaze || []).map(([at]) => [at, at + 0.17 + FOLLOW_ACT]),
    ...(a.env || []).flatMap(([, at, rise, hold, fall]) => [[at, at + rise], [at + rise + hold, at + rise + hold + fall]]),
    ...(a.osc || []).map(([, at, len]) => [at, at + len]),
  ];
  a.len = Math.max(0, ...a.moves.map(([, b]) => b)) + 0.05;
  return a;
}
Object.values(ACTS).forEach(timed);
/** Scores written on the spot from the bot's own seed: no two alike, the same bot always says the same ones. r() is in [0, 1). */
const pickFrom = (r, a) => a[Math.floor(r() * a.length)];
const WRITTEN = {
  /** A phrase: syllables of uneven length and opening, each round ("o"), flat ("e") or plain ("a"), the eyes going along the line, a nod on some. */
  phrase: (r, { syllables, open, nods, breath, pace = 1, low, lifted }) => {
    pace *= within(r(), [0.85, 1.2]);
    const n = Math.round(within(r(), syllables)), env = [], gaze = [];
    let at = 0.02, x = -0.62; const reach = 1.24 / Math.max(1, n - 1);
    for (let i = 0; i < n; i++) {
      const last = i === n - 1, long = last || r() < 0.25, hold = long ? within(r(), [0.07, 0.14]) : within(r(), [0.01, 0.04]), kind = pickFrom(r, ["o", "a", "a", "e"]), v = within(r(), open) * (kind === "e" ? 0.6 : 1);
      const up = 0.055 * Math.min(1.2, pace), down = 0.075 * Math.min(1.3, pace);
      env.push(["mOpen", at, up, hold, down, v], ["mWide", at, up, hold, down, { o: -0.52, a: -0.3, e: 0.06 }[kind]]);
      if (r() < nods) env.push(["pitch", at, 0.08, 0.02, 0.16, 0.26], ["bob", at, 0.08, 0.02, 0.16, 0.75]);
      gaze.push([at, x, -0.05]); x += reach * within(r(), [0.7, 1.15]);
      at += (0.13 + hold + (r() < 0.2 ? 0.1 : within(r(), [0, 0.03]))) * pace;
    }
    if (low) env.push(["lid", 0, 0.15, at, 0.2, 0.18], ["pitch", 0, 0.2, at, 0.25, 0.25]);
    if (lifted) env.push(["opL", 0, 0.1, at * 0.8, 0.2, 1], ["opR", 0.05, 0.1, at * 0.7, 0.2, 0.8], ["pitch", 0, 0.12, at * 0.8, 0.2, -0.35]);
    if (r() < 0.4) env.push([r() < 0.5 ? "opL" : "opR", at * 0.4, 0.1, 0.25, 0.18, 0.7]);
    env.push(["roll", 0, at * 0.45, 0, at * 0.5, within(r(), [-4, 4])]);
    // He does not always read from the left.
    if (r() < 0.3) for (const g of gaze) g[1] = -g[1];
    gaze.push([at + 0.04, 0, 0]);
    // The breath in, before the next one.
    if (breath) env.push(["sy", at, 0.16, 0.02, 0.2, 0.03], ["mRound", at, 0.12, 0.04, 0.16, 0.5]);
    return timed({ len: at + 0.6, gaze, env });
  },
  /** From one foot to the other, the head loose, now and then whistling. */
  rock: (r) => {
    const n = 2 + Math.floor(r() * 4), env = [], beat = within(r(), [0.34, 0.42]); let side = r() < 0.5 ? 1 : -1;
    for (let i = 0; i < n; i++, side = -side) { const at = i * beat, k = within(r(), [0.8, 1.1]); env.push(["roll", at, beat * 0.8, 0.02, beat * 0.9, 11 * side * k], ["hx", at, beat * 0.8, 0.02, beat * 0.9, 1.5 * side * k], ["yaw", at + 0.08, beat * 0.8, 0.02, beat * 0.9, -0.22 * side], ["bob", at + beat * 0.5, beat * 0.35, 0, beat * 0.4, 0.8]); }
    const len = (n + 1) * beat + 0.2;
    if (r() < 0.45) { env.push(["mRound", 0, 0.15, len - 0.55, 0.2, 1]); for (let i = 0; i < n; i++) env.push(["mOpen", i * beat + 0.1, 0.1, 0.04, 0.12, 0.2]); }
    return timed({ len, env });
  },
};
/** After this long unread he is tired. The page has ninety seconds stand for ten minutes, and starts again half a minute later. */
const TIRED_AFTER = 90, TIRED_FOR = 32;
const isTired = (s) => s % (TIRED_AFTER + TIRED_FOR) >= TIRED_AFTER;
/** Swings from one foot to the other: the head goes on at the end of each, and hangs there. */
function swings(r, n, beat, roll, hx, loll) {
  const env = []; let side = r() < 0.5 ? 1 : -1;
  for (let i = 0; i < n; i++, side = -side) {
    const at = i * beat, k = within(r(), [0.85, 1.1]);
    env.push(["roll", at, beat * 0.8, 0.02, beat * 0.9, roll * side * k], ["hx", at, beat * 0.75, 0.02, beat * 0.9, hx * side * k], ["yaw", at + beat * 0.25, beat * 0.8, 0.02, beat * 0.8, -0.3 * loll * side], ["bob", at + beat * 0.5, beat * 0.35, 0, beat * 0.4, 0.9 * loll]);
    if (loll) env.push(["roll", at + beat * 0.6, beat * 0.3, 0, beat * 0.45, 4 * loll * side], ["gx", at + beat * 0.2, beat * 0.7, 0, beat * 0.8, -0.28 * loll * side]);
  }
  return timed({ len: (n + 1.4) * beat, env });
}
/** D2: which act, by how far he is in his crescendo. Its length is drawn each time, fifteen to thirty seconds with its peak. */
function impatient(face, t) {
  const r = face.rand, s = t - face.since;
  if (isTired(s)) return "bigSigh";
  if (!face.round || s < face.round.at) face.round = { at: s, rise: within(r(), [10, 21]), peak: within(r(), [5, 9]) };
  const R = face.round, c = s - R.at, k = smooth(c / R.rise); face.eager = k;
  if (c > R.rise + R.peak) { face.round = null; return "bigSigh"; }
  const w = (calm, mid, top) => k < 0.5 ? lerp(calm, mid, k * 2) : lerp(mid, top, k * 2 - 1);
  return drawAct(face, [["sway", w(6, 2.4, 0.8)], ["swing", w(2.5, 4, 5)], ["tapTap", w(1.5, 2, 2)], ["huffWell", w(0.3, 2.2, 1.6)], ["leanGrow", w(0.2, 2, 2.2)], ["hopHop", w(0, 0.8, 3)], ["youAwayYou", w(1.2, 0.8, 0.2)], ["peek", w(0.2, 0.5, 0.5)]]);
}
Object.assign(WRITTEN, {
  sway: (r) => swings(r, count(r, 1, 4), within(r(), [0.5, 0.75]), within(r(), [2.5, 5]), within(r(), [0.4, 0.9]), 0),
  swing: (r, score, face) => { const k = face.eager || 0; return swings(r, count(r, 2, 6), lerp(0.4, 0.26, k) * within(r(), [0.85, 1.2]), lerp(9, 14, k) * within(r(), [0.75, 1.1]), lerp(1.2, 2, k), 0.5 + 0.5 * k); },
});
// ---------------------------------------------------------------------------------------------
// CHANCE. An act has several ways to be played (a score, or a function that writes one), and each time its numbers
// are drawn again: which side, how far, how fast, how many. The act itself is drawn by weight: never the same twice in
// a row, never the same two in turn. Everything comes from one generator, seeded by one number given from outside.
// ---------------------------------------------------------------------------------------------
const count = (r, a, b) => a + Math.floor(r() * (b - a + 1));
const times = (n, f) => Array.from({ length: n }, (_, i) => f(i)).flat();
const hopEnv = (at, v) => [["sy", at, 0.07, 0, 0.08, -0.08], ["bob", at + 0.09, 0.14, 0.02, 0.15, -v], ["sy", at + 0.39, 0.06, 0, 0.14, -0.07]];
const oneSide = (r, at, rise, hold, fall, v) => ["opL", "opR"].map((k) => [k, at + within(r(), [0, 0.09]), rise, hold, fall, v * within(r(), [0.5, 1])]);
const WAYS = {
  // at rest
  aside: [ACTS.aside,
    (r) => ({ aside: true, mirror: true, gaze: [[0, 0.8, 1], [within(r(), [0.6, 1]), -0.7, 1], [within(r(), [1.6, 2.3]), 0, 0]] }),
    (r) => ({ aside: true, mirror: true, gaze: [[0, 1, 1], [0.5, 1.35, 1.2], [within(r(), [1.3, 2.6]), 0, 0]], env: [["mWide", 0.4, 0.2, 0.5, 0.3, -0.3]] })],
  slowBlink: [ACTS.slowBlink, { env: [["lid", 0, 0.2, 0.1, 0.25, 1], ["lid", 0.75, 0.16, 0.06, 0.3, 1]] }, { env: [["lid", 0, 0.35, 0.55, 0.45, 1], ["sy", 0.1, 0.5, 0.2, 0.6, 0.025], ["squint", 0.6, 0.3, 0.3, 0.4, 0.5]] }],
  hum: [ACTS.hum,
    (r) => { const n = count(r, 3, 5), b = within(r(), [0.32, 0.46]); return { mirror: true, env: [...times(n, (i) => [["roll", i * b, b * 0.8, 0.03, b * 0.9, i % 2 ? -4 : 4], ["mOpen", i * b + 0.05, 0.1, 0.06, 0.12, within(r(), [0.18, 0.42])]]), ["mRound", 0, 0.15, n * b, 0.2, 0.7]] }; },
    (r) => ({ mirror: true, env: [["yaw", 0, 0.5, 0.3, 0.6, 0.35], ["roll", 0, 0.5, 0.3, 0.6, 5], ...times(count(r, 2, 4), (i) => [["mOpen", 0.2 + i * 0.27, 0.08, 0.05, 0.1, within(r(), [0.2, 0.45])]])] })],
  breath: [ACTS.breath, { env: [["sy", 0, 0.5, 0.05, 0.5, 0.03], ["bob", 0, 0.5, 0.05, 0.5, -0.3], ["mRound", 0.55, 0.12, 0.15, 0.25, 0.7]] }, { env: [["sy", 0, 1.1, 0.35, 0.8, 0.055], ["bob", 0, 1.1, 0.35, 0.8, -0.5], ["lid", 0.7, 0.4, 0.4, 0.5, 0.45], ["mRound", 1.4, 0.2, 0.3, 0.5, 0.8]] }],
  lookUp: [{ mirror: true, gaze: [[0, 0.3, -1], [1.5, 0, 0]], env: [["mRound", 0.4, 0.2, 0.6, 0.3, 0.6]] }, (r) => ({ mirror: true, gaze: [[0, -0.4, -0.8], [0.5, 0, -1], [0.95, 0.45, -0.75], [within(r(), [1.5, 2.2]), 0, 0]] })],
  // rare ones
  yawn: [{ env: [["mRound", 0, 0.4, 0.9, 0.35, 1], ["mOpen", 0.15, 0.5, 0.6, 0.35, 1.15], ["lid", 0.3, 0.4, 0.7, 0.4, 0.85], ["pitch", 0, 0.6, 0.5, 0.5, -0.6], ["sy", 0, 0.7, 0.4, 0.5, 0.06], ["lid", 2, 0.12, 0.05, 0.2, 1]] },
    { mirror: true, env: [["mRound", 0, 0.5, 1.2, 0.4, 1], ["mOpen", 0.2, 0.6, 0.8, 0.4, 0.95], ["lid", 0.2, 0.5, 1, 0.4, 0.95], ["roll", 0.1, 0.7, 0.7, 0.6, 9], ["sy", 0, 0.8, 0.6, 0.5, 0.07]] }],
  sneeze: [{ env: [["pitch", 0, 0.55, 0.12, 0.08, -0.7], ["sy", 0, 0.55, 0.12, 0.08, 0.06], ["lid", 0.15, 0.4, 0.4, 0.3, 0.9], ["mRound", 0, 0.4, 0.3, 0.06, 1], ["mOpen", 0.1, 0.4, 0.2, 0.06, 0.5], ["bob", 0.72, 0.06, 0.05, 0.3, 2.2], ["pitch", 0.72, 0.06, 0.05, 0.35, 0.8], ["mOpen", 0.74, 0.05, 0.05, 0.15, 0.7]], osc: [["roll", 1.05, 0.5, 5, 5]] },
    { env: [["pitch", 0, 0.3, 0.05, 0.1, -0.45], ["pitch", 0.5, 0.4, 0.1, 0.08, -0.75], ["lid", 0.1, 0.25, 0.1, 0.2, 0.6], ["lid", 0.55, 0.3, 0.45, 0.3, 0.95], ["mRound", 0, 0.3, 0.8, 0.06, 0.9], ["bob", 1.08, 0.06, 0.05, 0.32, 2.4], ["mOpen", 1.08, 0.05, 0.07, 0.16, 0.8]], osc: [["hx", 1.4, 0.5, 5, 1.2]] }],
  // dozes
  sleepBreath: [ACTS.sleepBreath, { env: [["sy", 0, 1.5, 0.3, 1.9, 0.04], ["bob", 0, 1.5, 0.3, 1.9, -0.4], ["mOpen", 0.2, 1.4, 0.3, 1.6, 0.3], ["mWide", 1.9, 0.4, 0.2, 0.6, -0.3]] }],
  deepBreath: [{ env: [["sy", 0, 2.3, 0.5, 2.6, 0.075], ["sx", 0, 2.3, 0.5, 2.6, -0.03], ["bob", 0, 2.3, 0.5, 2.6, -0.8], ["mOpen", 0.3, 2, 0.4, 2.2, 0.65]] }, (r) => ({ env: times(2, (i) => [["sy", i * 2.1, 0.9, 0.05, 1.1, 0.045], ["bob", i * 2.1, 0.9, 0.05, 1.1, -0.45], ["mOpen", i * 2.1, 0.9, 0.05, 1.1, within(r(), [0.25, 0.55])]]) })],
  shift: [{ env: [["roll", 0, 1, 2.6, 1.2, -8], ["sy", 0.2, 0.6, 0, 0.8, 0.03]] }, { env: [["roll", 0, 0.9, 1.4, 1, 6], ["pitch", 0, 0.9, 1.4, 1, 0.3], ["mWide", 0.5, 0.2, 0.3, 0.3, 0.3]] }],
  snort: [{ env: [["pitch", 0, 1.3, 0, 0.09, 0.8], ["bob", 0, 1.3, 0, 0.09, 1.3], ["bob", 1.36, 0.08, 0, 0.3, -1], ["opL", 1.4, 0.1, 0.5, 0.7, 0.55], ["opR", 1.46, 0.1, 0.35, 0.7, 0.5], ["mOpen", 1.36, 0.06, 0.1, 0.3, 0.5]] }, { mirror: true, env: [["roll", 0, 1.6, 0, 0.12, 11], ["roll", 1.75, 0.2, 0.1, 0.5, -3], ["opR", 1.7, 0.12, 0.6, 0.8, 0.6], ["mWide", 1.7, 0.1, 0.3, 0.4, -0.3]] }],
  // talks to himself, besides his phrases
  hm2: [ACTS.hm2, (r) => ({ mirror: true, gaze: [[0, -0.55, -1.2], [0.55, 0.5, -1.3], [within(r(), [1.1, 1.6]), 0, 0]], env: [...oneSide(r, 0, 0.12, 0.95, 0.2, 1), ["mRound", 0.6, 0.12, 0.35, 0.18, 1], ["mOpen", 0.65, 0.1, 0.2, 0.18, 0.35]] }), (r) => ({ mirror: true, gaze: [[0, 0.75, -0.6], [1.25, 0, 0]], env: [["opR", 0, 0.12, 1, 0.2, 1], ["lid", 0.35, 0.15, 0.5, 0.2, 0.2], ["roll", 0, 0.3, 0.8, 0.3, 7], ["mWide", 0.1, 0.15, 0.9, 0.2, -0.45], ["mDx", 0.2, 0.15, 0.7, 0.2, 0.9]] })],
  nono: [ACTS.nono, (r) => { const n = count(r, 2, 5), b = within(r(), [0.17, 0.25]); return { mirror: true, env: [...times(n, (i) => [["yaw", i * b, b * 0.7, 0, b * 0.8, (i % 2 ? 0.5 : -0.5) * (1 - i / (n + 2))]]), ["mOpen", 0.05, 0.07, 0.05, 0.1, 0.7], ["mWide", 0.05, 0.07, 0.05, 0.1, -0.4], ["lid", 0, 0.12, n * b, 0.2, 0.3]] }; }, { env: [["roll", 0, 0.18, 0, 0.2, -5], ["roll", 0.28, 0.18, 0, 0.2, 5], ["roll", 0.56, 0.18, 0, 0.25, -3], ["mWide", 0, 0.1, 0.7, 0.2, 0.25], ["lid", 0, 0.1, 0.8, 0.2, 0.4]] }],
  aha: [(r) => ({ env: [...oneSide(r, 0, 0.08, 0.7, 0.25, 1), ["grow", 0, 0.1, 0.6, 0.25, 0.12], ...hopEnv(0.02, 1.8), ["mRound", 0.05, 0.08, 0.3, 0.15, 1], ["mOpen", 0.05, 0.08, 0.25, 0.15, 0.6], ["pitch", 0.75, 0.1, 0, 0.2, 0.35], ["pitch", 1.05, 0.1, 0, 0.25, 0.3]] }), (r) => ({ mirror: true, gaze: [[0, 0.3, -1.4], [0.7, 0, 0]], env: [...oneSide(r, 0, 0.1, 0.55, 0.2, 1), ["roll", 0, 0.12, 0.45, 0.25, 8], ["mOpen", 0.1, 0.07, 0.25, 0.12, 0.85]] })],
  // waiting A
  across: [ACTS.across, (r) => ({ gaze: [[0, -0.5, 0.05], [0.8, -0.95, 0.25], [within(r(), [1.9, 3]), 0, 0]] }), { gaze: [[0, -0.4, 0.7], [1.5, 0, 0]], env: [["roll", 0.05, 0.4, 0.9, 0.5, 4], ["mWide", 0.3, 0.2, 0.7, 0.3, 0.2]] }],
  hm: [ACTS.hm, { env: [["mRound", 0, 0.12, 0.25, 0.15, 0.9], ["mRound", 0.6, 0.12, 0.4, 0.25, 1], ["roll", 0, 0.3, 0.8, 0.4, 3]] }, { gaze: [[0, 0.1, -0.15], [1.2, 0, 0]], env: [["mDx", 0, 0.2, 0.8, 0.3, -1.2], ["lid", 0, 0.25, 0.7, 0.3, 0.3]] }],
  ponder: [(r) => ({ gaze: [...times(count(r, 2, 4), (i) => [[i * 0.6, within(r(), [-0.9, 0.05]), within(r(), [-0.1, 0.5])]]), [2.6, 0, 0]] }), { gaze: [[0, -0.46, 0.75], [0.8, -0.86, 0.1], [1.9, 0, 0]], env: [["mRound", 0.9, 0.2, 0.5, 0.3, 0.8]] }],
  // waiting B
  goesBy: [ACTS.goesBy, (r) => { const h = within(r(), [0.1, 1.2]); return { env: [["gx", 0, 1.15, h, 0.75, 1.32], ["yaw", 0.12, 1.15, h, 0.75, 0.72], ["gy", 0.2, 0.5, h, 0.7, -0.35], ["pitch", 0.6, 0.3, 0.1, 0.4, 0.25]] }; }, (r) => ({ env: [["gx", 0, 0.45, 0.3, 0.1, 0.6], ["gx", 0.7, 0.55, within(r(), [0.3, 0.9]), 0.7, 1.3], ["yaw", 0.1, 0.6, 0.2, 0.3, 0.3], ["yaw", 0.75, 0.6, 0.5, 0.75, 0.7], ["mRound", 1.2, 0.15, 0.3, 0.25, 0.8]] })],
  zips: [(r) => ({ gaze: [[0, 1.3, 0], [within(r(), [0.8, 1.6]), 0, 0]], env: [["yaw", 0.06, 0.3, 0.5, 0.5, 0.4], ["grow", 0, 0.1, 0.4, 0.3, 0.08], ["mOpen", 0.08, 0.08, 0.15, 0.2, 0.4]] }), { gaze: [[0, 1.3, 0.1], [0.45, 0.1, 0], [0.9, 1.3, -0.1], [1.7, 0, 0]] }],
  passesOver: [{ env: [["gx", 0, 0.7, 0, 0.7, 0.8], ["gy", 0, 0.7, 0, 0.7, -1], ["gx", 0.7, 0.7, 0.4, 0.8, 0.55], ["pitch", 0.1, 0.7, 0, 0.7, -0.5], ["yaw", 0.1, 1.2, 0.4, 0.9, 0.65], ["roll", 0.1, 0.9, 0.2, 0.9, 5]] }, { env: [["gx", 0, 1, 0.3, 0.9, 1.3], ["gy", 0.1, 0.5, 0, 0.5, 0.75], ["yaw", 0.1, 1.05, 0.2, 0.9, 0.7], ["mRound", 1, 0.2, 0.2, 0.3, 0.7]] }],
  followsNod: [ACTS.followsNod, (r) => ({ env: times(count(r, 1, 4), (i) => [["bob", i * 0.36, 0.14, 0, 0.2, 0.7], ["pitch", i * 0.36, 0.14, 0, 0.2, within(r(), [0.2, 0.45])]]) }), { mirror: true, env: [["roll", 0, 0.35, 0.8, 0.4, 7], ["pitch", 0.4, 0.16, 0, 0.25, 0.35], ["mWide", 0.2, 0.2, 0.7, 0.3, 0.25]] }],
  glanceBack: [ACTS.glanceBack, (r) => ({ gaze: [[0, 0.65, -0.15], [within(r(), [0.5, 1.6]), 0, 0]], env: [["opL", 0.05, 0.12, 0.4, 0.2, 0.8], ["pitch", 0.35, 0.12, 0, 0.2, 0.3]] }), { gaze: [[0, 0.65, 0.5], [0.8, 0.65, -0.2], [1.6, 0, 0]] }],
  // has a message, the calm ones
  leanIn: [ACTS.leanIn, { env: [["sx", 0, 0.18, 0.2, 0.25, 0.045], ["sy", 0, 0.18, 0.2, 0.25, 0.05], ["sx", 0.7, 0.2, 0.5, 0.4, 0.06], ["sy", 0.7, 0.2, 0.5, 0.4, 0.08], ["pitch", 0.7, 0.2, 0.5, 0.4, 0.2]] }, { mirror: true, env: [["roll", 0, 0.4, 0.8, 0.45, 7], ["sy", 0, 0.4, 0.8, 0.45, 0.05], ["grow", 0.1, 0.4, 0.6, 0.4, 0.08]] }],
  youAwayYou: [ACTS.youAwayYou, (r) => ({ mirror: true, gaze: [[0, -0.8, 0.2], [0.7, 0.8, 0.3], [within(r(), [1.3, 1.9]), 0, 0]], env: [["mWide", 0.2, 0.2, 0.9, 0.3, -0.3]] }), (r) => ({ mirror: true, gaze: [[0, 0.35, -0.7], [1.2, 0, 0]], env: [["mRound", 0.2, 0.2, 0.6, 0.2, 0.9], ...hopEnv(1.25, within(r(), [0.7, 1.5]))] })],
  aboutTo: [ACTS.aboutTo, (r) => ({ env: [...times(count(r, 2, 3), (i) => [["mOpen", 0.1 + i * 0.4, 0.12, 0.05, 0.16, within(r(), [0.25, 0.6])]]), ["sy", 0, 0.3, 0.6, 0.5, 0.045]] }), { mirror: true, gaze: [[0.55, 0.7, 0.2], [1.5, 0, 0]], env: [["mOpen", 0, 0.14, 0.2, 0.12, 0.5], ["mWide", 0.6, 0.15, 0.6, 0.3, 0.4], ["sy", 0, 0.25, 0.1, 0.3, 0.05]] }],
  peek: [{ env: [["bob", 0, 0.5, 0.7, 0.12, 5], ["sy", 0, 0.5, 0.7, 0.12, -0.12], ["bob", 1.32, 0.1, 0.02, 0.2, -2.4], ["grow", 1.3, 0.1, 0.5, 0.3, 0.15], ["squint", 0.2, 0.3, 0.7, 0.1, 0.5]] }, { mirror: true, env: [["hx", 0, 0.5, 0.6, 0.2, 2.4], ["roll", 0, 0.5, 0.6, 0.2, 15], ["grow", 0.4, 0.3, 0.3, 0.3, 0.12], ["mRound", 0.4, 0.2, 0.3, 0.2, 0.8]] }],
  // cannot keep still
  puffAway: [ACTS.puffAway, (r) => ({ mirror: true, gaze: [[0, 0.85, 0.1], [within(r(), [1.1, 1.7]), 0, 0]], env: [...times(count(r, 2, 3), (i) => [["mRound", 0.15 + i * 0.36, 0.1, 0.06, 0.12, 0.9], ["sx", 0.15 + i * 0.36, 0.1, 0.05, 0.12, 0.045]]), ["roll", 0, 0.4, 0.7, 0.4, 6]] }), { mirror: true, gaze: [[0, -0.6, -0.9], [0.9, 0.5, -0.9], [1.7, 0, 0]], env: [["mRound", 0.2, 0.2, 1.1, 0.2, 1], ["mOpen", 0.5, 0.1, 0.1, 0.15, 0.25], ["mOpen", 0.95, 0.1, 0.1, 0.15, 0.25]] }],
  hops: [ACTS.hops, (r) => ({ env: hopEnv(0, within(r(), [1.6, 2.8])) }), (r) => ({ mirror: true, env: [...times(3, (i) => hopEnv(i * 0.34, [1.6, 1.1, 0.7][i])), ["roll", 0, 0.5, 0.2, 0.5, 6]] })],
  tapTap: [ACTS.tapTap, (r) => { const b = within(r(), [0.19, 0.25]); return { env: times(count(r, 3, 5), (i) => [["bob", i * b, 0.07, 0, 0.09, -within(r(), [0.9, 1.7])], ["sy", i * b + 0.13, 0.04, 0, 0.06, -0.06]]) }; }, (r) => ({ mirror: true, env: times(count(r, 2, 4), (i) => [["roll", i * 0.23, 0.08, 0, 0.12, i % 2 ? -6 : 6], ["bob", i * 0.23, 0.08, 0, 0.1, -1.2]]) })],
  hopHop: [ACTS.hopHop, (r) => ({ mirror: true, env: [...hopEnv(0, 3), ...hopEnv(0.44, 2.2), ...hopEnv(0.86, 1.4), ["hx", 0, 0.4, 0.2, 0.6, 1.8]] }), { mirror: true, env: [...hopEnv(0, 1.6), ...hopEnv(0.46, 3.2), ["yaw", 0.5, 0.14, 0.05, 0.25, 0.6], ["roll", 0.5, 0.14, 0.05, 0.25, -8]] }],
  leanGrow: [ACTS.leanGrow, { mirror: true, env: [["sx", 0, 0.25, 0.2, 0.15, 0.06], ["sy", 0, 0.25, 0.2, 0.15, 0.07], ["grow", 0, 0.25, 0.2, 0.15, 0.1], ["sx", 0.65, 0.2, 0.7, 0.2, 0.09], ["sy", 0.65, 0.2, 0.7, 0.2, 0.1], ["grow", 0.65, 0.2, 0.7, 0.2, 0.17], ["roll", 0.65, 0.2, 0.7, 0.2, 8]] }, { env: [["sx", 0, 0.7, 0.5, 0.15, 0.1], ["sy", 0, 0.7, 0.5, 0.15, 0.1], ["pitch", 0, 0.7, 0.5, 0.15, 0.4], ["grow", 0.2, 0.7, 0.3, 0.2, 0.17], ["opL", 0.2, 0.3, 0.8, 0.2, 1]], osc: [["hx", 0.75, 0.5, 7, 0.7]] }],
  huffWell: [ACTS.huffWell, (r) => ({ mirror: true, gaze: [[0, -0.7, -1.1], [0.55, 0.6, -1.25], [1.6, 0, 0]], env: [["sx", 0.4, 0.4, 0.3, 0.12, 0.08], ["mWide", 0.4, 0.3, 0.4, 0.12, -0.5], ["mOpen", 1.15, 0.09, 0.15, 0.2, 0.45], ...hopEnv(1.6, 2), ["roll", 1.65, 0.16, 0.5, 0.35, within(r(), [6, 11])]] }), (r) => ({ mirror: true, gaze: [[0, 0.9, 0.3], [1.5, 0, 0]], env: [["roll", 0, 0.35, 0.9, 0.18, 10], ["lid", 0.1, 0.3, 0.8, 0.12, 0.35], ["mRound", 0.3, 0.2, 0.6, 0.15, 0.9], ["grow", 1.5, 0.1, 0.5, 0.3, 0.17], ["opL", 1.5, 0.08, 0.5, 0.3, 1], ["mOpen", 1.6, 0.08, 0.06, 0.12, within(r(), [0.4, 0.7])]] })],
  bigSigh: [ACTS.bigSigh, { mirror: true, env: [["roll", 0.2, 0.7, 0.6, 0.9, 9], ["bob", 0.3, 0.6, 0.5, 0.9, 1.6], ["sy", 0.3, 0.6, 0.5, 0.9, -0.06], ["mRound", 0.3, 0.2, 0.6, 0.4, 0.8], ["lid", 0.2, 0.4, 0.8, 0.7, 0.45]] }, { env: [["sy", 0, 0.7, 0.1, 0.4, 0.06], ["lid", 0.5, 0.4, 0.9, 0.6, 0.9], ["sy", 1, 0.5, 0.4, 0.8, -0.05], ["bob", 1, 0.5, 0.4, 0.8, 1.3], ["mOpen", 1, 0.2, 0.3, 0.4, 0.4], ["mWide", 1, 0.2, 0.3, 0.4, -0.4]] }],
  // done
  joy: [ACTS.joy, (r) => ({ env: [["pitch", 0.1, 0.2, 0.05, 0.3, 0.45], ["bob", 0.1, 0.2, 0.05, 0.3, 0.9], ["pitch", 0.75, 0.18, 0.02, 0.35, 0.3], ["bob", 0.75, 0.18, 0.02, 0.35, 0.6], ["squint", 0, 0.25, 1.4, 0.4, 0.35], ["sy", 1.35, 0.35, 0.1, 0.5, within(r(), [0.03, 0.05])], ["mRound", 1.6, 0.15, 0.15, 0.35, 0.6]] }), (r) => { const n = count(r, 4, 6), b = within(r(), [0.24, 0.31]); return { mirror: true, env: [...times(n, (i) => [["roll", i * b, b * 0.8, 0, b * 0.9, (i % 2 ? -9 : 9) * (1 - i / (n + 3))], ["hx", i * b, b * 0.8, 0, b * 0.9, (i % 2 ? -1.3 : 1.3) * (1 - i / (n + 3))], ["bob", i * b + b * 0.4, b * 0.4, 0, b * 0.4, -1]]), ["mOpen", 0.05, 0.1, 0.45, 0.2, 0.5], ["squint", 0, 0.2, n * b, 0.4, 0.3]] }; }],
  nod: [ACTS.nod, (r) => ({ env: times(count(r, 2, 3), (i) => [["pitch", i * 0.34, 0.12, 0, 0.18, 0.28], ["bob", i * 0.34, 0.12, 0, 0.18, 0.5]]) })],
  // error
  ohno: [ACTS.ohno, { env: [["opL", 0, 0.08, 0.7, 0.5, 1], ["opR", 0.05, 0.08, 0.6, 0.5, 1], ["mRound", 0, 0.1, 0.5, 0.4, 1], ["mOpen", 0, 0.1, 0.3, 0.5, 0.8], ["bob", 0.5, 1, 0.5, 0.7, 2], ["sy", 0.5, 1, 0.5, 0.7, -0.09], ["sx", 0.5, 1, 0.5, 0.7, 0.03], ["pitch", 0.5, 1, 0.5, 0.7, 0.4], ["mPhase", 0.8, 1.6, 0, 0, 12.56637]] },
    { mirror: true, gaze: [[0, -0.8, 0], [0.34, 0.8, 0], [0.68, -0.7, 0.1], [1.05, 0, 0]], env: [["opL", 0, 0.08, 0.95, 0.3, 1], ["opR", 0.04, 0.08, 0.9, 0.3, 1], ["mWide", 0, 0.1, 0.9, 0.3, 0.12], ["mPhase", 0, 1.2, 0, 0, 12.56637], ["bob", 1.1, 0.4, 0.4, 0.6, 1.2]], osc: [["roll", 1.1, 0.8, 4, 7]] }],
  tremble: [ACTS.tremble, { osc: [["roll", 0, 0.8, 4, 3]], env: [["lid", 0, 0.2, 0.4, 0.3, 0.3], ["mPhase", 0, 0.9, 0, 0, 6.28318]] }],
  sigh: [ACTS.sigh, { mirror: true, env: [["yaw", 0, 0.5, 0.6, 0.7, 0.35], ["pitch", 0, 0.5, 0.6, 0.7, 0.4], ["bob", 0, 0.5, 0.6, 0.7, 0.8], ["mWide", 0.3, 0.3, 0.4, 0.5, -0.25]] }],
  lookDown: [{ mirror: true, gaze: [[0, 0.4, 0.8], [1.6, 0, 0]] }, { mirror: true, gaze: [[0, 0.6, 0.3], [0.8, -0.5, 0.6], [1.8, 0, 0]], env: [["mWide", 0.4, 0.3, 0.6, 0.4, -0.2]] }],
  // held
  huff: [ACTS.huff, { env: [["sx", 0, 0.35, 0.25, 0.12, 0.06], ["sy", 0, 0.35, 0.25, 0.12, 0.03], ["mWide", 0, 0.3, 0.3, 0.1, -0.45], ["mOpen", 0.62, 0.07, 0.1, 0.2, 0.35], ["sy", 0.62, 0.12, 0.05, 0.35, -0.05]] }, { mirror: true, env: [["roll", 0, 0.12, 0.05, 0.2, 5], ["roll", 0.35, 0.12, 0.05, 0.3, -4], ["lid", 0, 0.12, 0.6, 0.3, 0.2]] }],
  sulk: [{ mirror: true, gaze: [[0, 0.8, 0.1], [2, 0, 0]], env: [["mDx", 0.2, 0.3, 1.2, 0.4, -0.7]] }, { mirror: true, gaze: [[0, 0.5, -0.8], [1.3, 0, 0]], env: [["lid", 0.2, 0.3, 0.6, 0.3, 0.25], ["mWide", 0.2, 0.2, 0.7, 0.3, -0.3]] }],
  // getting ready
  wave: [ACTS.wave, { env: [["eyL", 0, 0.2, 0.05, 0.22, -2.4], ["eyR", 0.14, 0.2, 0.05, 0.22, -2.4], ["mDy", 0.28, 0.2, 0, 0.25, -1], ["sy", 0, 0.3, 0, 0.35, 0.025]] }],
  waveBack: [{ env: [["eyR", 0, 0.24, 0, 0.28, -1.7], ["eyL", 0.2, 0.24, 0, 0.28, -2.2], ["mDy", 0.38, 0.22, 0, 0.26, -0.9]] }, { env: [["eyR", 0, 0.3, 0, 0.3, 1.5], ["eyL", 0.2, 0.3, 0, 0.3, 1.2], ["mDy", 0.4, 0.25, 0, 0.3, 0.6]] }],
  swap: [(r) => ({ env: [["eyL", 0, 0.2, within(r(), [0.3, 1]), 0.25, -1.3], ["eyR", 0.04, 0.2, within(r(), [0.3, 1]), 0.25, 1.3], ["roll", 0, 0.3, 0.4, 0.3, 4]] }), (r) => ({ env: [["eyR", 0, 0.25, 0.3, 0.3, -1.6], ["mDy", 0.1, 0.25, 0.2, 0.3, -0.6], ["lid", within(r(), [0.3, 0.6]), 0.1, 0.03, 0.18, 1]] }), { mirror: true, gaze: [[0, 0.7, 0], [0.5, -0.7, 0], [1, 0, 0]], env: [["eyL", 0, 0.2, 0, 0.25, -1.4], ["eyR", 0.5, 0.2, 0, 0.25, -1.4]] }],
  juggle: [(r) => { const b = within(r(), [0.26, 0.36]); return { env: [...times(count(r, 2, 3), (i) => [["eyL", i * b * 2, b * 0.9, 0, b, -2], ["eyR", i * b * 2 + b, b * 0.9, 0, b, -1.8]]), ["mRound", 0, 0.2, b * 3, 0.3, 0.5]] }; }, { env: [["eyL", 0, 0.18, 0.02, 0.2, -1.8], ["eyR", 0.03, 0.18, 0.02, 0.2, -1.8], ...hopEnv(0, 0.9), ["mOpen", 0.1, 0.1, 0.1, 0.15, 0.25]] }],
};
/** The kinds of phrase of the one who talks to himself: never two of a kind in a row. */
Object.assign(WRITTEN, {
  rush: (r, s) => WRITTEN.phrase(r, { ...s, syllables: [s.syllables[1], s.syllables[1] + 4], open: s.open.map((v) => v * 0.75), nods: 0.1, pace: 0.72 }),
  list: (r, s) => WRITTEN.phrase(r, { ...s, syllables: [3, 4], nods: 1, pace: 1.7 }),
  grumble: (r, s) => WRITTEN.phrase(r, { ...s, open: s.open.map((v) => v * 0.6), nods: 0.05, pace: 0.95, low: true }),
  exclaim: (r, s) => WRITTEN.phrase(r, { ...s, syllables: [2, 3], open: s.open.map((v) => v * 1.12), nods: 0.8, pace: 1.35, lifted: true }),
});
/** The same act, never the same numbers. */
function vary(D, r) {
  const f = () => within(r(), [0.75, 1.25]), head = within(r(), [0, 0.07]), dx = f(), dy = f(), hold = D.gaze && D.gaze.length > 1 ? within(r(), [-0.12, 0.7]) : 0, cut = hold ? D.gaze.at(-1)[0] - 0.02 : Infinity;
  const late = (at) => at + (at >= cut ? hold : 0);
  const lines = (list) => (list || []).map(([k, at, a, b, c, v]) => {
    if (k === "mPhase") return [k, late(at), a, b, c, v];
    const spans = at < cut && at + a <= cut && at + a + b >= cut;
    return [k, late(at) + (["roll", "yaw", "hx", "pitch"].includes(k) ? head : 0), a, spans ? b + hold : b, c, Math.abs(v) >= 0.95 && ["lid", "mRound", "opL", "opR"].includes(k) ? v : v * f()];
  });
  return timed({ aside: D.aside, mirror: D.mirror, jy: within(r(), [-0.4, 0.35]), gaze: (D.gaze || []).map(([at, x, y]) => [late(at), x * dx, y * dy]), env: lines(D.env), osc: (D.osc || []).map(([k, at, len, hz, v]) => [k, at + head, len * f(), hz * f(), v * f()]) });
}
/** A pause: mostly short ones, now and then a long one. */
const pause = (r, [a, b]) => r() < 0.12 ? within(r(), [b * 1.3, b * 2.4 + 0.4]) : lerp(a, b, r() ** 1.4);
const RARE = new Set(["yawn", "sneeze", "aha", "peek", "snort"]);
/** The next act: by weight, never the last one again, never a b a b. */
function drawAct(face, acts) {
  const r = face.rand, H = face.past, n = H.length;
  // One in a dozen is a rare one, and never one of the last eight.
  const rare = acts.filter(([k]) => RARE.has(k) && !H.includes(k)), odd = rare.length > 0 && r() < 0.085;
  let can = (odd ? rare : acts.filter(([k]) => !RARE.has(k))).filter(([k]) => k !== H[n - 1] && !(n > 2 && k === H[n - 2] && H[n - 1] === H[n - 3]));
  if (!can.length) can = acts;
  let pick = r() * can.reduce((s, [, w]) => s + w, 0), name = can.at(-1)[0];
  for (const [k, w] of can) if ((pick -= w) < 0) { name = k; break; }
  return name;
}
function playAct(face, name, score) {
  const r = face.rand; face.past.push(name); if (face.past.length > 8) face.past.shift();
  let def, way = 0;
  if (WAYS[name]) {
    const ways = WAYS[name], last = face.lastWay[name], fresh = last === undefined || (ways.length === 2 && r() < 0.5);
    // Another way than last time; with two ways only, not always, or they would take turns.
    way = Math.floor(r() * (fresh ? ways.length : ways.length - 1)); if (!fresh && way >= last) way = (way + 1) % ways.length;
    face.lastWay[name] = way; def = vary(typeof ways[way] === "function" ? ways[way](r) : ways[way], r);
  } else def = WRITTEN[name](r, score, face);
  if (face.log) face.log.push(name + (WAYS[name] ? way + 1 : ""));
  return def;
}
/** How restless D is, by the minutes the message has waited: calm, then more and more, then it settles. */
function restless(min) { const up = smooth((min - 0.5) / 2.5), down = smooth((min - 8) / 3); const k = up * (1 - down); return { every: lerp(down > 0.5 ? 3.4 : 2.2, 0.6, k), size: lerp(0.55, 1.05, k), k, word: down > 0.6 ? "settled" : min < 1 ? "just arrived" : k > 0.9 ? "restless" : down > 0 ? "calming down" : "growing impatient" }; }
/** The page runs these minutes twelve times faster, and starts again after fourteen. */
const MINUTES = (s) => (s * 12 / 60) % 14;

Object.assign(EYE_DEFS, {
  ease:  { kind: "lidded", rx: 3.5, ry: 3.6, top: -1.85 },
  keen:  { kind: "ellipse", rx: 3.85, ry: 4.1 },
  stuck: { kind: "lidded", rx: 3.5, ry: 3.6, top: -1.1, topSlope: -0.3 },
});
const FULL = { alpha: 1, grey: 0 };
/** The proposal's expressions. base: which of v8's changes and entry beats it takes. acts: [[name, weight]], one every
 *  [min, max] s, the first after `first`. perk: how far what it wears on its head stands up (1) or droops (-1). */
const PROPOSED = {
  rest:      { base: "awake", label: "At rest", eye: "round", weight: 0.6, lid: 0, look: { pitch: -0.08, roll: 2.5, squint: 0.3 }, blink: [[2.8, 6.5], 0.2], tone: FULL, glint: 1.1,
               every: [3.2, 7.5], first: 1.2, acts: [["aside", 4], ["hum", 2.4], ["slowBlink", 2], ["breath", 2], ["lookUp", 1.5], ["yawn", 0.6], ["sneeze", 0.4]], perk: 0.1 },
  doze:      { base: "asleep", label: "Dozing", eye: "sleep", weight: 1.2, lid: 0, look: { pitch: 0.25, bob: 0.8, roll: 4, sy: 0.97 }, blink: null, tone: FULL, glint: 0.35, calm: true,
               every: [6, 12], first: 0.8, acts: [["sleepBreath", 5], ["deepBreath", 3], ["shift", 1.6], ["snort", 0.7]], perk: -0.8 },
  // Busy, three candidates on v8's own resting look. A: v8's life, exactly, alive on every frame.
  busyA:     { ...EXPRESSIONS.busy, base: "busy", label: "Working (A)", alive: true, perk: 0 },
  // B: the chatterbox, phrase after phrase. C: mumbles in bursts.
  busyB:     { ...EXPRESSIONS.busy, base: "busy", label: "Working (B)", every: [0.05, 0.35], first: 0, acts: [["phrase", 4], ["rush", 2.4], ["grumble", 2.2], ["list", 1.6], ["exclaim", 1.8], ["hm2", 1.7], ["nono", 1.2], ["aha", 0.8], ["sneeze", 0.35]], score: { syllables: [5, 9], open: [0.75, 1.2], nods: 0.35, breath: true }, perk: 0.1 },
  busyC:     { ...EXPRESSIONS.busy, base: "busy", label: "Working (C)", every: [1.3, 3], first: 0.1, acts: [["grumble", 4], ["phrase", 4], ["list", 1.4], ["hm2", 1.2], ["nono", 0.6], ["yawn", 0.5]], score: { syllables: [3, 6], open: [0.4, 0.75], nods: 0.2, breath: false }, perk: 0 },
  // A: v8's thinking, number for number at rest.
  waitA:     { ...EXPRESSIONS.thinking, base: "thinking", label: "Its sessions work (A)", every: [2.4, 5.2], first: 0.8, acts: [["across", 3], ["hm", 2.4], ["ponder", 2.4], ["aha", 0.5]], perk: 0.2 },
  waitB:     { base: "waiting", label: "Its sessions work (B)", eye: "ease", weight: 0.6, lid: 0, look: { yaw: -0.34, gx: -0.66, gy: 0.12, roll: -1.5 }, blink: [[2.6, 6], 0.15], tone: FULL, glint: 1,
               every: [3, 6.2], first: 0.5, acts: [["goesBy", 5], ["zips", 2], ["passesOver", 2.4], ["followsNod", 1.8], ["glanceBack", 1.8], ["yawn", 0.7]], perk: 0.1 },
  done:      { base: "done", label: "Just finished", eye: "happy", weight: 0.6, lid: 0, look: { pitch: -0.1, squint: 0.25 }, blink: null, tone: FULL, glint: 1.25,
               every: [6, 12], first: 0.42, start: "joy", acts: [["nod", 3], ["slowBlink", 2], ["hum", 2]], perk: 0.6 },
  // "I have something for you": three candidates. It lasts until its page is seen.
  newsA:     { base: "news", label: "Has a message for you (A)", eye: "keen", weight: 0.6, lid: 0, look: { sy: 1.03, gy: 0.1 }, blink: [[2.4, 5.5], 0.3], tone: FULL, glint: 1.3,
               every: [3, 6], first: 0.9, acts: [["leanIn", 4], ["slowBlink", 1.6], ["youAwayYou", 1.6], ["followsNod", 1.2], ["peek", 0.5]], perk: 0.7 },
  newsB:     { base: "news", label: "Has a message for you (B)", eye: "round", weight: 0.6, lid: 0, look: { pitch: 0.42, gy: -0.95, bob: 0.5, squint: 0.12 }, blink: [[2.4, 5.5], 0.35], tone: FULL, glint: 1.3,
               every: [3.2, 6.5], first: 0.8, acts: [["youAwayYou", 5], ["leanIn", 2], ["slowBlink", 1.6], ["peek", 0.6]], perk: 0.5 },
  newsC:     { base: "news", label: "Has a message for you (C)", eye: "keen", weight: 0.6, lid: 0, look: { roll: 8, pitch: -0.12, gy: -0.1 }, blink: [[2.4, 5.5], 0.3], tone: FULL, glint: 1.2,
               every: [2.8, 5.8], first: 0.8, acts: [["aboutTo", 4], ["slowBlink", 1.4], ["leanIn", 1.6], ["youAwayYou", 1.4], ["peek", 0.5]], perk: 0.9 },
  newsD:     { base: "news", label: "Has a message for you (D)", eye: "keen", weight: 0.6, lid: 0, look: { roll: 4, hx: 0.5, sy: 1.01 }, blink: [[1.8, 4.5], 0.35], tone: FULL, glint: 1.3,
               every: [0.5, 1.6], first: 0.7, acts: [["rock", 5], ["puffAway", 3], ["hops", 2.2], ["tapTap", 2], ["leanIn", 1.4], ["peek", 0.9]], mood: true, perk: 0.7 },
  newsD2:    { base: "news", label: "Has a message for you (D2)", eye: "keen", weight: 0.6, lid: 0, look: { roll: 1, sy: 1.01 }, blink: [[1.6, 4], 0.4], tone: FULL, glint: 1.3,
               every: [0, 0.3], first: 0.3, acts: [["swing", 1]], tires: true, perk: 0.8 },
  error:     { base: "error", label: "Something failed", eye: "sad", weight: 0.6, lid: 0, look: { pitch: 0.2, bob: 0.5, drop: 0.5 }, blink: [[3.5, 7], 0.1], tone: FULL, glint: 1,
               every: [4, 8], first: -0.25, start: "ohno", acts: [["tremble", 2], ["sigh", 3], ["lookDown", 2.4]], perk: -0.8 },
  blocked:   { base: "blocked", label: "Held", eye: "stuck", weight: 0.6, lid: 0, look: { pitch: 0.2, bob: 0.4, drop: 0.7 }, blink: [[4, 8], 0.05], tone: FULL, glint: 0.9,
               every: [4, 8], first: 2.5, acts: [["huff", 3], ["sulk", 2.4], ["sigh", 1.5], ["tapTap", 0.6]], perk: -0.4 },
  offline:   { base: "offline", label: "Offline", eye: "sleep", weight: 1.2, lid: 0, look: { pitch: 0.3, bob: 1, sy: 0.96 }, blink: null, tone: { alpha: 0.5, grey: 0.85 }, glint: 0.2, calm: true, perk: -1 },
  loading:   { base: "newLoading", label: "Getting ready", eye: "round", weight: 0.6, lid: 0, look: { eyL: 0.45, eyR: -0.75 }, blink: null, tone: FULL, glint: 1,
               every: [0.7, 1.3], first: 0.1, acts: [["wave", 3], ["waveBack", 3], ["juggle", 2], ["swap", 2.4], ["yawn", 1]], perk: 0 },
};
const PROPOSED_MOUTHS = {
  rest:      { shape: { w: 1.15, top: 0.1, bottom: 0.12, curve: -0.2 }, weight: 1.05, alpha: 1, anim: { kind: "still" } },
  doze:      { ...MOUTHS.asleep, anim: { kind: "still" } },
  busyA: MOUTHS.busy, busyB: MOUTHS.busy, busyC: MOUTHS.busy, waitA: MOUTHS.thinking,
  waitB:     { shape: { w: 1.05, top: 0.1, bottom: 0.1, curve: -0.06 }, weight: 1.1, alpha: 1, anim: { kind: "purse", follow: 0.9 } },
  newsA:     { shape: { w: 0.85, top: 0.14, bottom: 0.14 }, weight: 1.15, alpha: 1, anim: { kind: "still" } },
  newsB:     { shape: { w: 0.95, top: 0.1, bottom: 0.12, curve: -0.18 }, weight: 1.1, alpha: 1, anim: { kind: "still" } },
  newsC:     { shape: { w: 0.62, top: 0.34, bottom: 0.34 }, weight: 1.1, alpha: 1, anim: { kind: "still" } },
  newsD:     { shape: { w: 1.05, top: 0.1, bottom: 0.1, tilt: -0.16 }, weight: 1.2, alpha: 1, anim: { kind: "still" } },
  newsD2:    { shape: { w: 1.05, top: 0.1, bottom: 0.1, tilt: -0.18 }, weight: 1.2, alpha: 1, anim: { kind: "still" } },
  // Both a little stronger than v8's, to be read at 36 and 22 px; still no grin.
  done:      { ...DONE_MOUTHS.settled, shape: { w: 1.4, top: 0.12, bottom: 0.16, curve: -0.27 } },
  error:     { ...MOUTHS.error, shape: { w: 2.3, curve: 0.95, top: 0.12, bottom: 0.12, wave: 0.3, freq: 2 } }, blocked: MOUTHS.blocked, offline: MOUTHS.offline,
  loading:   { shape: { w: 0.7, top: 0.5, bottom: 0.5 }, weight: 1, alpha: 1, anim: { kind: "still" } },
};
/** The states, in the order the first that is true wins (dozing is at rest for a long time), and the reactions, which play
 *  once over a state. Asking is v8's and the product's, number for number: nothing of it changes. */
const STATES = ["offline", "loading", "asking", "error", "blocked", "busy", "news", "waiting", "rest", "doze"];
const REACTIONS = { done: 3.4, error: 3.8 };
const ALL = [...STATES, "done"];
/** Two states have candidates; the page draws the one picked. */
const picked = { busy: "B", waiting: "B", news: "D2" };
const PREFIX = { busy: "busy", waiting: "wait", news: "news" };
const stateOf = (k) => k === "asking" ? "asking" : "n." + (PREFIX[k] ? PREFIX[k] + picked[k] : k);
EXPRESSIONS.asking.perk = 1;
for (const k of Object.keys(PROPOSED)) { EXPRESSIONS["n." + k] = PROPOSED[k]; MOUTHS["n." + k] = PROPOSED_MOUTHS[k]; }
const baseOf = (k) => EXPRESSIONS[k].base || k;

// =============================================================================================
// v10. What tells one bot from another: who it is, never what it does. Numbers and closed outlines, drawn by the same smoothPath.
// =============================================================================================
/** The eyes: width, height, gap, place, how much the right one is larger, how far the upper lid hangs (share of what the
 *  expression leaves open) and its slope, how square, how almond, how glossy, lashes, a coloured iris. Kept through every expression. */
const EYE_KINDS = {
  round:  { label: "Round",       v: [1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0], small: "The eyes of today." },
  tall:   { label: "Tall",        v: [0.72, 1.2, 0.95, -0.3, 0, 0, 0, 0, 0, 0, 0, 0], small: "Upright ovals: a little surprised." },
  dots:   { label: "Small dots",  v: [0.6, 0.6, 0.98, 0.2, 0, 0, 0, 0, 0, 0, 0, 0], small: "Two beads. A discreet one." },
  glossy: { label: "Large, glossy", v: [1.09, 1.09, 1.04, 0, 0, 0, 0, 0, 0, 1, 0, 0], small: "Large, with a big light in each." },
  close:  { label: "Close together", v: [0.8, 0.98, 0.66, 0, 0, 0, 0, 0, 0, 0, 0, 0], small: "Side by side in the middle." },
  apart:  { label: "Wide apart",  v: [0.74, 0.74, 1.32, 0.9, 0, 0, 0, 0, 0, 0, 0, 0], small: "At the edges, a little low." },
  sleepy: { label: "Half-lidded", v: [1.06, 1.02, 1.02, 0.3, 0, 0.36, 0.1, 0, 0, 0, 0, 0], small: "A heavy lid in every expression. It lifts when he asks." },
  almond: { label: "Almond",      v: [1, 1, 1.02, 0, 0, 0, 0, 0, 1, 0, 0, 0], small: "Pointed, the outer corner up." },
  square: { label: "Square",      v: [0.86, 0.84, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0], small: "Two soft squares, like an old screen." },
  lashes: { label: "Lashes",      v: [0.94, 0.98, 0.97, 0.1, 0, 0, 0, 0, 0, 0, 1, 0], small: "Two lashes at the outer corner; they follow each blink." },
  iris:   { label: "Coloured iris", v: [1.06, 1.06, 1.02, 0, 0, 0, 0, 0, 0, 0, 0, 1], small: "Amber, or ice blue on a warm head." },
  odd:    { label: "A dot and a round", v: [0.86, 0.86, 1, 0, 0.33, 0, 0, 0, 0, 0, 0, 0], small: "One small, one large." },
};
/** The upper lid of a half-lidded bot lifts in the states that look at you: they must stay told. */
const LID_LIFTS = { asking: 0.3, news: 0.45, done: 0.6, error: 0.7 };

/** family: what the draw never puts twice in a row of bots (two things of a family look alike from afar). */
const TOPS = {
  none:     { label: "Nothing" },
  cat:      { label: "Cat ears", family: "pointed", small: "Pointed, dark inside." },
  bear:     { label: "Bear ears", family: "round", small: "Two round ones, at the corners." },
  rabbit:   { label: "Rabbit ears", family: "long", small: "Long; they fold when he dozes." },
  floppy:   { label: "Floppy ears", family: "floppy", small: "They hang at the sides and swing." },
  antenna:  { label: "Antenna", family: "stalk", small: "One stem, one ball. It no longer lights." },
  sprout:   { label: "Sprout", family: "plant", small: "Two green leaves." },
  leaves:   { label: "Crown of leaves", family: "plant", small: "A row of leaves around the top." },
  flower:   { label: "Flower", family: "flower", small: "One, on the side." },
  fringe:   { label: "Fringe", family: "hair", small: "Parted on one side." },
  mohawk:   { label: "Mohawk", family: "crest", small: "Three spikes in the middle." },
  bun:      { label: "Bun", family: "hair", small: "Hair pulled up in a ball." },
  cap:      { label: "Beanie", family: "hat", small: "With its bobble and its fold." },
  mushroom: { label: "Mushroom cap", family: "hat", small: "Wider than the head, with pale spots." },
  // Hats: they make one think of someone. about: what the window says; words: what a role is searched for (the start of a word is enough, accents aside).
  musician:  { hat: true, label: "Musician", family: "headphones", about: "music, sound, podcasts", words: "music piano song audio sound podcast guitar playlist radio concert musi son chanson partition" },
  builder:   { hat: true, label: "Builder", family: "hard", about: "building works, repairs, the home", words: "build site construction works repair house home renovation plumb electric chantier travaux maison batiment brico" },
  cook:      { hat: true, label: "Cook", family: "toque", about: "food, recipes, menus", words: "recipe cook food kitchen menu meal restaurant bak recette cuisine repas plat" },
  painter:   { hat: true, label: "Painter", family: "beret", about: "pictures, design, photos", words: "paint draw design art photo picture image colour color icon logo galler dessin peint illustr" },
  gardener:  { hat: true, label: "Gardener", family: "straw", about: "gardens, plants, the weather", words: "garden plant flower seed farm weather tree vegetable harvest jardin fleur potager meteo ferme" },
  scientist: { hat: true, label: "Scientist", family: "science", about: "data, research, experiments", words: "data science research lab experiment statistic analys measure model chart donnee recherche mesure" },
  student:   { hat: true, label: "Student", family: "board", about: "school, courses, exams", words: "school course lesson student exam learn teach class university quiz ecole cours eleve etudi devoir" },
  detective: { hat: true, label: "Detective", family: "stalker", about: "bugs, searches, investigations", words: "bug search find trace debug audit investigat log issue cherche enquete recherch" },
  captain:   { hat: true, label: "Captain", family: "peaked", about: "boats, servers, leading the fleet", words: "fleet server deploy boat ship sea release harbour infrastructure cluster flotte serveur bateau mer" },
  pilot:     { hat: true, label: "Pilot", family: "flying", about: "travel, trips, maps", words: "travel trip flight map journey plane itinerar holiday tour hotel voyage carte vol vacance trajet" },
  astronaut: { hat: true, label: "Astronaut", family: "helmet", about: "space, launches, big experiments", words: "space rocket launch star planet moon satellite orbit espace fusee etoile lune" },
  doctor:    { hat: true, label: "Doctor", family: "mirror", about: "health, care, medicine", words: "health medic doctor care patient hospital sleep pharma sante soin medec" },
  athlete:   { hat: true, label: "Athlete", family: "band", about: "sport, training, races", words: "sport run train fitness match team race bike football gym workout marathon jog pied courir velo entrain" },
  banker:    { hat: true, label: "Banker", family: "bowler", about: "money, budgets, invoices", words: "budget money bank invoice account tax expense price finance payment argent banque facture compta impot depense" },
  shopkeeper: { hat: true, label: "Shopkeeper", family: "paper", about: "shops, orders, stock", words: "shop store order stock cart product sell customer market delivery boutique commande vente magasin client" },
  reporter:  { hat: true, label: "Reporter", family: "fedora", about: "writing, news, blogs", words: "writ blog news article journal book text newsletter document story ecri livre redact" },
  knight:    { hat: true, label: "Knight", family: "steel", about: "security, passwords, backups", words: "secur password vault guard protect backup firewall access key secret sauvegarde protec" },
  wizard:    { hat: true, label: "Wizard", family: "pointed-hat", about: "automation, scripts, magic", words: "automat script magic tool workflow assistant bot generat macro outil magi" },
  jester:    { hat: true, label: "Jester", family: "jester", about: "games, puzzles, fun", words: "game play puzzle joke fun quiz card toy level jeu jouer blague" },
  pirate:    { hat: true, label: "Pirate", family: "tricorne", about: "adventures, treasure hunts, downloads", words: "pirate treasure adventure island download torrent tresor aventure ile" },
  royal:     { hat: true, label: "King or queen", family: "crown", about: "the one that leads the others", words: "lead manage chief coordinat orchestrat supervis boss dirige chef pilote coordonn" },
};
const MARKS = {
  none:     { label: "Nothing" },
  patch:    { label: "Eye patch of colour", family: "area", small: "Pale, around one eye." },
  mask:     { label: "Mask", family: "area", small: "A pale band from side to side, behind the eyes." },
  chin:     { label: "Light chin", family: "tone", small: "The lower half paler." },
  half:     { label: "Two halves", family: "half", small: "One side pale, the other not." },
  muzzle:   { label: "Muzzle", family: "tone", small: "A pale oval with a nose; the mouth on it." },
  glasses:  { label: "Round glasses", family: "glasses", small: "Pale wire." },
  square:   { label: "Square glasses", family: "glasses", small: "Dark and heavy, a bar from temple to temple." },
  cheeks:   { label: "Cheeks", family: "cheeks", small: "Two rose ovals." },
  freckles: { label: "Freckles", family: "cheeks", small: "Two large ones on each side." },
  paint:    { label: "Dab of paint", family: "paint", small: "One, on a cheek." },
  stripes:  { label: "Stripes", family: "stripes", small: "Three on the forehead, one on each cheek." },
  spot:     { label: "Spot", family: "spot", small: "A large dark one, off the corner." },
  brows:    { label: "Brows", family: "brows", small: "They follow the lids: they never contradict a face." },
  moustache: { label: "Moustache", family: "moustache", small: "Two small lobes over the mouth." },
  whiskers: { label: "Whiskers", family: "whiskers", small: "Two on each cheek." },
};
// =============================================================================================
// v13. THE SAILOR. Pieces of the families that exist (three hats, five marks, one pair of eyes), then three whole looks.
// =============================================================================================
const NAVY = [36, 52, 104], CLOTH = [246, 248, 252], FOLD = [168, 180, 208], RED = [230, 56, 62], OIL = [255, 200, 40];
/** A mascot's three heads and tones are its own: nobody else is offered them. */
Object.assign(TOPS, {
  bachi:    { hat: true, label: "Sailor’s cap (bachi)", family: "pompom", about: "boats, the sea, the coast", words: "sailor navy sail coast sea marin bachi voile mer" },
  whitecap: { hat: true, label: "White cap", family: "rolled", about: "crews, harbours, regattas", words: "crew deck harbour regatta equipage port" },
  oilskin:  { hat: true, label: "Oilskin hat", family: "oilskin", about: "fishing, tides, rain", words: "fish tide rain storm peche maree pluie" },
  deckhand: { hat: true, own: true, label: "Deckhand’s bachi" }, seadog: { hat: true, own: true, label: "Sea dog’s oilskin" }, dandy: { hat: true, own: true, label: "Elegant one’s cap" },
});
Object.assign(MARKS, {
  beard:   { label: "Sea dog’s beard", family: "beard", small: "Round the jaw, the mouth left free." },
  stubble: { label: "Stubble", family: "beard", small: "A day at sea: the jaw a shade darker." },
  sunburn: { label: "Sunburn", family: "cheeks", small: "Cheeks and nose in one stroke." },
  jersey:  { label: "Striped jersey", family: "cloth", small: "Pulled up to the chin." },
  kerchief: { label: "Neckerchief", family: "cloth", small: "Knotted on the side." },
  seabeard: { own: true, label: "Sea dog’s own beard" }, silk: { own: true, label: "Elegant one’s moustache and silk" },
});
EYE_KINDS.horizon = { label: "Far-sighted", v: [1.08, 0.94, 1.04, 0, 0, 0.27, 0.13, 0, 0.5, 0, 0, 0], lifts: { asking: 0.1, news: 0.35, done: 0.4, error: 0.2, blocked: 0.08 }, small: "Narrowed, as one who looks at the horizon." };

const TOP_ORDER = Object.keys(TOPS).filter((k) => !TOPS[k].own), OWN_ORDER = TOP_ORDER.filter((k) => k !== "none" && !TOPS[k].hat), HAT_ORDER = TOP_ORDER.filter((k) => TOPS[k].hat), MARK_ORDER = Object.keys(MARKS), EYE_ORDER = Object.keys(EYE_KINDS);
/** Two things at once: only these go together. The head's one is seen first, the mark stays small beside it. */
const PAIRS = [["cat", "whiskers"], ["cat", "stripes"], ["bear", "muzzle"], ["bear", "glasses"], ["rabbit", "cheeks"], ["rabbit", "spot"], ["floppy", "patch"], ["floppy", "muzzle"], ["antenna", "square"], ["antenna", "half"], ["sprout", "freckles"], ["leaves", "freckles"], ["flower", "freckles"], ["flower", "cheeks"], ["fringe", "cheeks"], ["fringe", "square"], ["mohawk", "brows"], ["mohawk", "square"], ["bun", "glasses"], ["cap", "freckles"], ["mushroom", "cheeks"]];

const mixRgb = (a, b, k) => a.map((v, i) => lerp(v, b[i], k));
const INK = [17, 19, 24], WHITE = [255, 255, 255];
/** The second tones, all from the bot's one colour. */
const lightOf = (c) => mixRgb(c, WHITE, 0.55), darkOf = (c) => mixRgb(c, INK, 0.42), hairOf = (c) => mixRgb(c, INK, 0.55);
/** Two wide apart hues only: green for what grows (paler on a green head), rose for the cheeks (paler on a red one). */
const leafOf = (c) => c[1] > c[0] && c[1] > c[2] ? [150, 212, 84] : [104, 200, 96];
const blushOf = (c) => c[0] > 190 && c[1] < 120 ? lightOf(c) : mixRgb(c, [255, 70, 110], 0.55);
const warm = (c) => c[0] > 180 && c[0] > c[2] + 40;
const irisOf = (c) => warm(c) ? [150, 222, 255] : [255, 200, 84];
const petalOf = (c) => c[0] > 150 && c[1] < 170 ? [255, 236, 190] : [255, 150, 186];
const LIT = [255, 226, 122];

/** The y of an outline's upper edge at x, and its half width at y. */
function topAt(pts, x) {
  let y = Infinity;
  for (let i = 0; i < pts.length; i++) { const a = pts[i], b = pts[(i + 1) % pts.length]; if ((a[0] - x) * (b[0] - x) <= 0 && a[0] !== b[0]) y = Math.min(y, lerp(a[1], b[1], (x - a[0]) / (b[0] - a[0]))); }
  return y;
}
function halfAt(pts, y) {
  let w = 0;
  for (let i = 0; i < pts.length; i++) { const a = pts[i], b = pts[(i + 1) % pts.length]; if ((a[1] - y) * (b[1] - y) <= 0 && a[1] !== b[1]) w = Math.max(w, Math.abs(lerp(a[0], b[0], (y - a[1]) / (b[1] - a[1])) - 16)); }
  return w;
}
/** Points relative to (0, 0), scaled, turned by deg, put at (x, y). */
function place(pts, x, y, deg, kx = 1, ky = kx) { const a = deg * Math.PI / 180, c = Math.cos(a), s = Math.sin(a); return pts.map(([u, v]) => { const p = u * kx, q = v * ky; return [x + p * c - q * s, y + p * s + q * c]; }); }
const flip = (pts, s) => s > 0 ? pts : pts.map(([x, y]) => [-x, y]);
/** Bring every point of a mark inside the head, towards the mark's centre. */
function inside(pts, cx, cy, head) {
  return pts.map((p) => { for (let k = 1; k > 0.3; k -= 0.06) { const q = [lerp(cx, p[0], k), lerp(cy, p[1], k)]; if (edgeDistance(head, q).d > 0.5) return q; } return [lerp(cx, p[0], 0.3), lerp(cy, p[1], 0.3)]; });
}
/** Hair and hats: the head's own upper outline, a little larger, closed by an edge of our own. edge(u), u from -1 to 1, is a y. */
function crown(H, half, edge, k, grow = 0.9) {
  const N = 14, up = [], low = [];
  for (let i = 0; i <= N; i++) {
    const u = Math.sin(Math.PI * (i / N - 0.5)), x = 16 + u * half, y = topAt(H.pts, x), e = Math.max(edge(u), y + 0.3);
    up.push([16 + u * (half + 0.5), y - grow * k]); low.push([16 + u * (half + 0.5), lerp(y, e, Math.min(1, k))]);
  }
  return [...up, ...low.reverse()];
}

// Outlines of what is worn. A point said twice is a sharp one.
const CAT = [[-4.4, 3.6], [-4.3, 0], [-2.6, -4.6], [-1.5, -6.9], [-1.5, -6.9], [0.6, -5.2], [3.6, -1.4], [4.6, 3.6]];
const CAT_IN = [[-2.4, 2.4], [-2.4, -0.4], [-1.4, -4.2], [-1.4, -4.2], [0.6, -2.4], [2.3, 0.4], [2.4, 2.4]];
const RABBIT = [[-2.1, 2.6], [-2.6, -1.6], [-2.7, -5.4], [-1.3, -8.1], [1.3, -8.1], [2.7, -5.4], [2.6, -1.6], [2.1, 2.6]];
const RABBIT_IN = [[-0.9, 0.6], [-1.2, -2], [-1.2, -5], [-0.5, -6.6], [0.5, -6.6], [1.2, -5], [1.2, -2], [0.9, 0.6]];
const FLOPPY = [[-1.6, -1.6], [1.6, -2.4], [4.6, -0.4], [6, 4], [5.9, 8.6], [4, 10.8], [2, 9.8], [1.2, 6], [0.2, 2.2], [-1.6, 0.6]];
const STEM = [[-0.62, 2], [-0.62, -1], [-0.55, -4.4], [0.55, -4.4], [0.62, -1], [0.62, 2]];
const LEAF = [[0, 0], [1.2, -2.6], [4.6, -3.6], [7.4, -2.4], [6.0, 0.3], [2.6, 1.0]];
const LEAFLET = [[0, 1.6], [-1.9, -0.4], [-1.6, -2.8], [0, -5], [0, -5], [1.6, -2.8], [1.9, -0.4]];
const MOHAWK = [[-6.6, 2.6], [-7, -2.6], [-7, -2.6], [-3.6, -2.2], [-2.2, -6.8], [-2.2, -6.8], [1.2, -3], [4.6, -6.2], [4.6, -6.2], [5, -1.4], [6, 2.6]];
const LOBE = [[0, -0.7], [1.7, -1.35], [3.7, -0.7], [5.4, -0.9], [5.4, -0.9], [4.4, 1], [2.2, 1.35], [0, 0.55]];

/** What is on the head: shapes behind it (back) and over it (front), all under the eyes. lean: degrees it trails by; lift: how far
 *  it is thrown up; perk: -1 … 1; k: 0 → 1 as it grows in; lit: only for page 1's story, as it was validated. */
function topShapes(kind, H, c, eyes, how) {
  if (TOPS[kind].hat) return hatShapes(kind, H, c, eyes, how);
  const { lean, lift, perk, k, lit } = how;
  const back = [], front = [], light = lightOf(c), dark = darkOf(c), hair = hairOf(c), pts = H.pts, y0 = topAt(pts, 16), room = eyes - y0, stretch = k * (1 + 0.1 * perk + lift * 0.1);
  const disc = (list, x, y, r, fill, op) => list.push({ pts: place(ellipse(r, r), x, y, 0, k), fill, op });
  if (kind === "cat") for (const s of [-1, 1]) {
    const x = 16 + s * 7.8, y = topAt(pts, x) + 0.8, deg = s * (9 - 12 * perk) + lean * 0.7;
    back.push({ pts: place(flip(CAT, -s), x, y, deg, k, stretch), fill: c }, { pts: place(flip(CAT_IN, -s), x, y, deg, k, stretch), fill: dark });
  }
  if (kind === "bear") for (const s of [-1, 1]) {
    const x = 16 + s * 9.2, y = topAt(pts, 16 + s * 8.6) - 0.6 - 0.7 * perk - lift * 0.5, dx = lean * 0.05;
    disc(back, x + dx, y, 4.3, c); disc(back, x + dx, y + 0.3, 2.3, dark);
  }
  if (kind === "rabbit") for (const s of [-1, 1]) {
    // Down, they fold outwards, one more than the other.
    const x = 16 + s * 4.8, y = topAt(pts, x) + 0.6, deg = s * (7 - 3 * perk + Math.max(0, -perk) * (s > 0 ? 46 : 26)) + lean * 1.1;
    back.push({ pts: place(RABBIT, x, y, deg, k, stretch), fill: c }, { pts: place(RABBIT_IN, x, y, deg, k, stretch), fill: dark });
  }
  if (kind === "floppy") for (const s of [-1, 1]) {
    const x = 16 + s * 10, y = topAt(pts, 16 + s * 9.4) + 0.8, deg = -s * (4 + 9 * perk + lift * 12) + lean * 1.2;
    front.push({ pts: place(flip(FLOPPY, s), x, y, deg, k), fill: dark });
  }
  if (kind === "antenna") {
    const deg = lean + (perk < 0 ? -perk * 26 : 0), h = k * (1 + 0.08 * perk + lift * 0.12), [ball] = place([[0, -5.1]], 16, y0 + 0.4, deg, 1, h);
    if (lit > 0.01) back.push({ pts: place(ellipse(3.9, 3.9), ball[0], ball[1], 0, k), fill: LIT, op: 0.32 * lit });
    back.push({ pts: place(STEM, 16, y0 + 0.4, deg, k, h), fill: c });
    back.push({ pts: place(ellipse(lit === null ? 2.5 : 2.15, lit === null ? 2.5 : 2.15), ball[0], ball[1], 0, k), fill: lit === null ? mixRgb(c, WHITE, 0.28) : mixRgb(light, LIT, lit) });
  }
  if (kind === "sprout") {
    const deg = lean, h = k * (1 + lift * 0.12), g = leafOf(c), [tip] = place([[0, -2.6]], 16, y0 + 0.4, deg, 1, h);
    back.push({ pts: place(STEM, 16, y0 + 0.4, deg, k, h * 0.7), fill: g });
    back.push({ pts: place(LEAF, tip[0], tip[1], deg - 12 * perk + lean * 0.5, k), fill: g });
    back.push({ pts: place(LEAF.map(([u, v]) => [-u * 0.72, v * 0.8]), tip[0], tip[1], deg + 12 * perk + lean * 0.5, k), fill: mixRgb(g, [17, 60, 24], 0.22) });
  }
  if (kind === "leaves") {
    // Two rows of leaves, each row one outline: seven leaves would be seven.
    const g = leafOf(c), half = halfAt(pts, y0 + room * 0.34) - 0.6, row = (n, off, h, fill) => {
      const tips = [], low = []; for (let i = 0; i < n; i++) { const u = off + (i - (n - 1) / 2) * 2 / 3.1, a = u * 0.85 + (lean * 0.8 + 6 * perk * Math.sign(u)) * Math.PI / 180, x = 16 + u * half, y = topAt(pts, x) + 1.2, c1 = Math.cos(a), s1 = Math.sin(a), q = (p, v) => [x + (p * c1 - v * s1) * k, y + (p * s1 + v * c1) * k]; tips.push(q(-2.1, -0.6), q(-1.5, -2.8), q(0, -h * stretch), q(0, -h * stretch), q(1.5, -2.8), q(2.1, -0.6)); low.push(q(0, 0.9)); }
      front.push({ pts: [...tips, ...low.reverse()], fill }); };
    row(4, 0, 5.4, mixRgb(g, [17, 60, 24], 0.3)); row(3, 0, 5.2, g);
  }
  if (kind === "flower") {
    const x = 16 + 7.4, y = topAt(pts, x) + 0.6 - lift * 0.4, p = petalOf(c);
    front.push({ pts: Array.from({ length: 40 }, (_, i) => { const a = (i / 40) * 2 * Math.PI + (lean * 2.5 - 90) * Math.PI / 180, r = (2.5 + 2.6 * Math.abs(Math.cos(Math.PI * i / 8)) ** 0.45) * k; return [x + r * Math.cos(a), y + r * Math.sin(a)]; }), fill: p });
    disc(front, x, y, 1.7, mixRgb(p, [214, 120, 20], 0.75));
  }
  if (kind === "fringe") {
    const half = halfAt(pts, y0 + room * 0.42) - 0.3; back.push({ pts: place([[-2, 2], [-1.4, -1.6], [1.6, -3], [1.6, -3], [1.6, 2]], 13, y0 + 0.2, lean, k), fill: hair });
    front.push({ pts: crown(H, half, (u) => y0 + room * (0.1 + 0.42 * Math.abs(u + 0.42) ** 0.75) + lean * 0.05 * u, k), fill: hair, op: clamp(k * 2) });
  }
  if (kind === "mohawk") back.push({ pts: place(MOHAWK, 16, Math.min(y0, topAt(pts, 11)) + 0.9, lean * 0.8, k * 1.1, stretch * 1.2), fill: hair });
  if (kind === "bun") {
    disc(back, 16 + lean * 0.12, y0 - 2.7 - lift * 0.6, 3.9, hair);
    front.push({ pts: crown(H, halfAt(pts, y0 + room * 0.45) - 0.3, (u) => y0 + room * (0.13 + 0.34 * Math.abs(u) ** 1.2), k), fill: hair, op: clamp(k * 2) });
    front.push({ pts: place([[-2.6, 0.7], [-2.4, -0.7], [2.4, -0.7], [2.6, 0.7]], 16 + lean * 0.05, y0 - 0.2, lean * 0.3, k), fill: light });
  }
  if (kind === "cap") {
    const brim = y0 + 0.27 * room - lift * 0.4, w = halfAt(pts, brim), [bx, by] = place([[0, -1.2]], 16, y0 - 2.8, lean)[0];
    back.push({ pts: place(ellipse(2.3, 2.2), bx + lean * 0.08, by - lift * 0.5, 0, k), fill: light });
    // The crown is the head's own outline, a little larger, everything under the brim brought up to it: as a lid cuts an eye.
    front.push({ pts: pts.map(([x, y]) => { const X = 16 + (x - 16) * 1.05, Y = y0 + (y - y0) * 1.02 - k * (0.8 + 2.4 * Math.max(0, 1 - ((x - 16) / w) ** 2)); return Y > brim ? [clamp(X, 16 - w, 16 + w), brim] : [X, Y]; }), fill: dark, op: clamp(k * 2) });
    front.push({ pts: place([[-w - 0.9, 0], [-w - 0.3, -1.4], [-w * 0.5, -1.5], [w * 0.5, -1.5], [w + 0.3, -1.4], [w + 0.9, 0], [w + 0.3, 1.4], [w * 0.5, 1.5], [-w * 0.5, 1.5], [-w - 0.3, 1.4]], 16, brim, 0, k, k), fill: light });
  }
  if (kind === "mushroom") {
    const brim = y0 + 0.36 * room - lift * 0.5, w = halfAt(pts, brim) + 2.4, tall = brim - y0 + 3.4, at = (p) => place(p, 16, brim, lean * 0.3, k);
    front.push({ pts: at([[-w, 0.2], [-w * 0.97, -tall * 0.42], [-w * 0.66, -tall * 0.92], [0, -tall * 1.16], [w * 0.66, -tall * 0.92], [w * 0.97, -tall * 0.42], [w, 0.2], [w * 0.8, 1.4], [0, 0.7], [-w * 0.8, 1.4]]), fill: dark });
    for (const [u, v, r] of [[-0.55, 0.42, 1.75], [0.06, 0.66, 2.1], [0.62, 0.36, 1.45]]) front.push({ pts: at(place(ellipse(r, r * 0.9), u * w, -v * tall, 0)), fill: light });
  }
  return { back, front };
}
/** What is worn or marked, over the head and under the eyes. at(side): an eye's place when it looks straight. */
function markShapes(kind, H, c, { at, eyeR, mouthY, k, px, turn, M }) {
  const out = [], light = lightOf(c), dark = darkOf(c), ink = mixRgb(c, INK, 0.72), pane = mixRgb(c, WHITE, 0.5), little = px <= 22, L = at(-1), R = at(1), mid = (L.x + R.x) / 2, half = (R.x - L.x) / 2;
  const add = (pts, fill, op) => out.push({ pts, fill, op });
  if (CLOTH_MARKS[kind]) CLOTH_MARKS[kind](H, c, { at, mouthY, k, px, add, turn, M });
  if (kind === "patch") { const r = Math.min(5.5, eyeR + 1.7); add(inside(place(ellipse(r, r * 1.12), R.x + 0.2, R.y, 12, k * R.q, k), R.x, R.y, H.pts), light); }
  if (kind === "mask") add(H.pts.map(([x, y]) => { const u = Math.min(1, Math.abs(x - 16) / 13), Y = clamp(y, L.y - (eyeR + 1) * k * (1 - 0.14 * u * u), L.y + (eyeR + 0.9) * k * (1 - (y > L.y ? 0.45 * (1 - Math.min(1, u * 2.2)) : 0))), w = halfAt(H.pts, Y) - 0.1; return [16 + clamp(x - 16, -w, w), Y]; }), light);
  if (kind === "chin") { const cut = R.y + (mouthY - R.y) * 0.5 + (1 - k) * 8; add(H.pts.map(([x, y]) => [x, Math.max(y, cut + 2.6 * ((x - 16) / 13) ** 2)]), light); }
  if (kind === "half") { const cut = mid + (1 - k) * 14; add(H.pts.map(([x, y]) => [Math.max(x, cut + 0.9 * Math.sin((y - H.eyesY) / 4)), y]).map(([x, y]) => [Math.min(x, 16 + halfAt(H.pts, y)), y]), light); }
  if (kind === "muzzle") { const y = mouthY - 0.4, n = place([[-1.9, -0.9], [0, -1.25], [1.9, -0.9], [1.2, 0.5], [0, 1.2], [-1.2, 0.5]], mid, mouthY - 3, 0, k * (little ? 1.2 : 1)); add(inside(place(ellipse(6, 3.7), mid, y, 0, k), mid, y - 1, H.pts), light); add(n, ink); }
  if (kind === "cheeks") for (const s of [-1, 1]) { const e = at(s), x = e.x + s * 1.9, y = lerp(e.y, mouthY, 0.84); add(inside(place(ellipse(2.7, 1.7), x, y, 0, k), x - s * 1.5, y, H.pts), blushOf(c), 0.95); }
  if (kind === "paint") { const e = at(-1), x = e.x - 1.4, y = lerp(e.y, mouthY, 0.86); add(inside(place([[-2.3, 0.2], [-0.8, -1.4], [1.6, -1], [2.4, 0.6], [0.4, 1.3], [-1.4, 1.5]], x, y, -14, k), x + 1, y, H.pts), unlike(c, [255, 214, 74], [90, 200, 250])); }
  if (kind === "freckles") for (const s of [-1, 1]) { const e = at(s), x = e.x + s * 1.3, y = lerp(e.y, mouthY, 0.88), r = little ? 1.3 : 1.05; for (const [u, v] of [[-1.7, 0.5], [1.6, -0.5]]) add(place(ellipse(r, r), x + u, y + v, 0, k), ink); }
  if (kind === "stripes") {
    const y = topAt(H.pts, mid), w = little ? 2 : 1.75, ink2 = mixRgb(c, INK, 0.6), one = (x, y, l, deg) => add(place([[-w, -0.2], [w, -0.2], [w * 0.75, l * 0.55], [0, l], [0, l], [-w * 0.75, l * 0.55]], x, y, deg, k), ink2), long = (L.y - y) * 0.46;
    one(mid, y + 0.2, long, 0); for (const s of [-1, 1]) { const x = mid + s * 5.2, Y = lerp(R.y, mouthY, 0.7); one(x, topAt(H.pts, x) + 0.2, long * 0.8, s * 8); one(16 + s * (halfAt(H.pts, Y) - 0.1), Y, 4.4, s * 90); }
  }
  if (kind === "spot") { const x = 16 - 7.2, y = topAt(H.pts, x) + 3.2; add(inside(place([[-5, -3.6], [1, -5], [5.4, -3], [5.6, 1.6], [1.6, 4.4], [-3.4, 4.6], [-6, 1]], x, y, 0, k), x, y + 0.5, H.pts), dark); }
  if (kind === "moustache") for (const s of [-1, 1]) add(moustache(flip(LOBE, s), -1.9, M, turn, k, k * (little ? 1.25 : 1.1)), mixRgb(c, INK, 0.62));
  if (kind === "whiskers") for (const s of [-1, 1]) for (const [v, d] of [[0, 8], [2.7, -8]]) { const y = mouthY - 1.9 + v, w = little ? 0.75 : 0.55; add(place([[0, -w], [6.4, -w * 0.6], [6.4, w * 0.6], [0, w]].map(([x, y]) => [x * s, y]), 16 + s * (halfAt(H.pts, y) - 4.1), y, -d * s, k), ink); }
  /** A rim is a dark disc with a paler one on it: two filled outlines, no stroke. */
  const rim = (e, o, w, dark = ink, glass = pane) => { add(o, dark); const xs = o.map((p) => p[0]), ys = o.map((p) => p[1]), cx = (Math.min(...xs) + Math.max(...xs)) / 2, cy = (Math.min(...ys) + Math.max(...ys)) / 2, zx = 1 - 2 * w / Math.max(0.1, Math.max(...xs) - Math.min(...xs)), zy = 1 - 2 * w / Math.max(0.1, Math.max(...ys) - Math.min(...ys)); add(o.map(([x, y]) => [lerp(cx, x, Math.max(0, zx)), lerp(cy, y, Math.max(0, zy))]), glass); };
  const bridge = (y, g, fill = ink) => add(place([[-g, -0.5], [0, -0.9], [g, -0.5], [g, 0.5], [0, 0.1], [-g, 0.5]], mid, y, 0, k), fill);
  const wire = mixRgb(c, WHITE, 0.8);
  if (kind === "glasses") { const r = Math.min(5.9, eyeR + 1.9, half - 0.1), t = little ? 1.35 : 1.05; bridge(L.y - 0.6, Math.max(0.6, half - r + t), wire); for (const e of [L, R]) rim(e, inside(place(ellipse(r, r), e.x, e.y, 0, k * e.q, k), e.x, e.y, H.pts), t, wire, mixRgb(c, WHITE, 0.18)); }
  if (kind === "square") {
    // Heavy: one dark bar from temple to temple, two dark frames under it.
    const r = Math.min(5.7, eyeR + 1.4, half - 0.1), t = little ? 1.25 : 1.1, frame = [[-r, -r * 0.9], [-r, -r * 0.9], [r, -r * 0.9], [r, -r * 0.9], [r * 0.9, r * 0.84], [r * 0.9, r * 0.84], [-r * 0.9, r * 0.84], [-r * 0.9, r * 0.84]], y = L.y - r * 0.9, b = 16 + halfAt(H.pts, y + 0.8) - 0.6, a = 32 - b;
    for (const e of [L, R]) rim(e, inside(place(frame, e.x, e.y, 0, k * e.q, k), e.x, e.y, H.pts), t); add([[a, y - 0.3], [a, y - 0.3], [mid, y - 0.9], [b, y - 0.3], [b, y - 0.3], [b, y + 2], [b, y + 2], [mid, y + 1.7], [a, y + 2], [a, y + 2]].map(([p, q]) => [lerp(mid, p, k), q]), ink);
  }
  return out;
}

// ---------------------------------------------------------------------------------------------
// HATS. A hat makes one think of someone, to match what the bot's project is about: one thing on the head like ears or a sprout, in the
// same family. A hat puts nothing on the face: that is a mark's. A hat never has the head's colour: it takes its second one.
// ---------------------------------------------------------------------------------------------
const plainWords = (s) => s.toLowerCase().normalize("NFD").replace(/[̀-ͯ]/g, "").split(/[^a-z0-9]+/).filter(Boolean);
/** The hat a role suggests: the one with the most words found in it, the longest match first; none if nothing is found. */
function suggestHat(role) {
  let best = null, top = 0; const said = plainWords(role);
  for (const [k, o] of Object.entries(TOPS)) {
    if (!o.words) continue; let score = 0;
    for (const w of said) { const hit = o.words.split(" ").filter((s) => s.length < 4 ? w === s || w === s + "s" : w.startsWith(s)).sort((a, b) => b.length - a.length)[0]; if (hit) score += 1 + hit.length / 20; }
    if (score > top) { top = score; best = k; }
  }
  return best;
}
/** The first of its colours that is not nearly the head's; the farthest from it if all are. */
const unlike = (c, ...own) => { const far = (a) => Math.hypot(...a.map((v, i) => v - c[i])); return own.find((a) => far(a) >= 100) || own.sort((a, b) => far(b) - far(a))[0]; };
const RIM = [128, 138, 164], NIGHT = [34, 37, 48], STRAW = [238, 203, 118], GOLD = [255, 203, 66], STEEL = [172, 182, 200], PALE = [226, 230, 239];
const shade = (c, k) => mixRgb(c, INK, k), tint = (c, k) => mixRgb(c, WHITE, k);
const STAR = Array.from({ length: 10 }, (_, i) => { const a = Math.PI * i / 5 - Math.PI / 2, r = i % 2 ? 0.45 : 1; return [r * Math.cos(a), r * Math.sin(a)]; }).flatMap((p) => [p, p]);
const box = (x0, y0, x1, y1) => [[x0, y0], [x0, y0], [x1, y0], [x1, y0], [x1, y1], [x1, y1], [x0, y1], [x0, y1]];
/** A lobed outline: n bumps along a half circle, closed flat. */
const puffs = (rx, ry, n, deep) => { const p = []; for (let i = 0; i <= n * 4; i++) { const a = Math.PI * (1 + i / (n * 4)), r = 1 - deep * Math.abs(Math.cos(Math.PI * i / 4)) ** 3; p.push([rx * r * Math.cos(a), ry * r * Math.sin(a)]); } return [...p, [rx * 0.8, ry * 0.14], [-rx * 0.8, ry * 0.14]]; };
function hatShapes(kind, H, c, eyes, how) {
  if (["bachi", "whitecap", "oilskin", "deckhand", "seadog", "dandy"].includes(kind)) return sailorHat(kind, H, c, eyes, how);
  const { lean, lift, perk, k, at, mouthY } = how;
  const back = [], front = [], pts = H.pts, y0 = topAt(pts, 16), room = eyes - y0;
  const Y = (f) => y0 + f * room - lift * 0.4, W = (f) => halfAt(pts, y0 + f * room), sway = lean * 0.3;
  // A hat sits on a line f of the way from the top of the head to the eyes; its points are given from there.
  const hat = (list, f, p, fill, op) => list.push({ pts: place(p, 16, Y(f), sway, k), fill, op });
  const hug = (list, f, edge, fill, grow = 0.9) => list.push({ pts: crown(H, W(f) - 0.2, edge, k, grow), fill, op: clamp(k * 2) });
  const dome = (w, h, flat = 0.62) => [[-w, 0.2], [-w * 0.98, -h * 0.5], [-w * flat, -h * 0.96], [0, -h * 1.1], [w * flat, -h * 0.96], [w * 0.98, -h * 0.5], [w, 0.2]];
  const brim = (w, up, down) => [[-w, 0], [-w * 0.8, -up], [0, -up * 1.1], [w * 0.8, -up], [w, 0], [w * 0.8, down], [0, down * 1.1], [-w * 0.8, down]];
  const loose = (p, x, y, deg, fill, list = back) => list.push({ pts: place(p, x, y, deg, k), fill });
  switch (kind) {
    case "musician": {
      const a = unlike(c, [255, 104, 92], [84, 214, 200]), y = eyes + 0.6;
      hug(back, 0.75, () => y0 + room * 0.8, unlike(c, [140, 147, 164], [78, 86, 110]), 2.9);
      for (const s of [-1, 1]) { const x = 16 + s * (halfAt(pts, y) + 0.6); loose(ellipse(3.1, 5.4), x, y, 0, a, front); }
      break;
    }
    case "builder": {
      const a = unlike(c, [255, 201, 48], [66, 122, 232], [255, 128, 48]), w = W(0.3) + 0.4, h = room * 0.3 + 3.2;
      hat(front, 0.3, dome(w, h, 0.68), a); hat(front, 0.3, [[-2.1, 0], [-1.9, -h * 1.08], [0, -h * 1.3], [1.9, -h * 1.08], [2.1, 0]], tint(a, 0.45)); hat(front, 0.3, brim(w + 1.9, 1.1, 1.3), shade(a, 0.2));
      break;
    }
    case "cook": {
      // Pale on a light ground: a thin darker rim, the same outline a little larger behind it.
      const w = Math.min(10.5, W(0.16) + 0.6), top = (g) => place(puffs(w + 1.4 + g, 9.4 + g, 4, 0.2), 0, -1.6, 0), band = [[-w, 0.6], [-w, 0.6], [-w * 0.96, -4], [-w * 0.96, -4], [w * 0.96, -4], [w * 0.96, -4], [w, 0.6], [w, 0.6], [0, 1.2]];
      hat(back, 0.1, top(0.75), RIM); hat(back, 0.1, top(-0.15), PALE); hat(front, 0.22, band, [172, 181, 202]);
      break;
    }
    case "painter": {
      const a = unlike(c, [206, 58, 72], [58, 84, 168]), w = W(0.22);
      loose([[-0.7, 1], [-0.5, -1.8], [0.9, -2], [0.8, 1]], 14, y0 - 3.2, sway - 12, shade(a, 0.3)); front.push({ pts: place([[-w - 2.6, 0.4], [-w - 1.6, -3.6], [-w * 0.4, -6.2], [w * 0.5, -5.2], [w + 0.4, -1.6], [w + 0.2, 1], [0, 1.4], [-w * 0.8, 2]], 16, Y(0.18), sway - 5, k), fill: a });
      break;
    }
    case "gardener": {
      const a = unlike(c, STRAW, [250, 236, 190], [168, 122, 70]), w = W(0.24); hat(front, 0.24, dome(w * 0.8, room * 0.24 + 4.2, 0.74), a); hat(front, 0.24, [[-w * 0.82, 0], [-w * 0.8, -2.4], [0, -2.7], [w * 0.8, -2.4], [w * 0.82, 0]], [88, 156, 84]); hat(front, 0.26, brim(w + 4.4, 1.3, 1.5), shade(a, 0.14));
      break;
    }
    case "scientist": {
      const y = Y(0.42), x = W(0.42); for (const s of [-1, 1]) loose(flip([[-1.6, 4], [1.6, 4.6], [2.4, 2.4], [5, 2.2], [3.9, -0.2], [6, -2.2], [3.2, -3], [3.8, -6], [0.6, -4.8], [-2, -5.6]], s), 16 + s * x, y, lean * 0.8, [196, 203, 220]);
      hug(front, 0.36, (u) => y0 + room * 0.34, NIGHT, -room * 0.1);
      const g = [[-6.4, 0], [-5.6, -2.6], [-3.2, -3.4], [-0.8, -2.4], [0, -1.6], [0.8, -2.4], [3.2, -3.4], [5.6, -2.6], [6.4, 0], [5.4, 2.5], [3.2, 3.1], [1, 2.2], [0, 1], [-1, 2.2], [-3.2, 3.1], [-5.4, 2.5]];
      hat(front, 0.14, g, [96, 104, 124]); for (const s of [-1, 1]) hat(front, 0.14, place(ellipse(2, 2), s * 3.2, -0.1, 0), [136, 226, 250]);
      break;
    }
    case "student": {
      const a = unlike(c, [62, 76, 140], [44, 48, 62]); hug(front, 0.34, (u) => y0 + room * (0.16 + 0.12 * u * u), shade(a, 0.3));
      const bx = 16 + sway * 0.2, by = y0 - 1.5 - lift * 0.4; front.push({ pts: place([[-13.4, 0], [-13.4, 0], [0, -4.2], [0, -4.2], [13.4, 0], [13.4, 0], [0, 4], [0, 4]], bx, by, sway, k), fill: a });
      front.push({ pts: place([[0, -0.6], [0, -0.6], [9.6, 1.5], [10, 2], [10.9 + lean * 0.05, 6], [11.6 + lean * 0.08, 8.8], [9 + lean * 0.08, 8.8], [9.2 + lean * 0.05, 5.6], [8.8, 2.5], [0, 0.5]], bx, by, sway, k), fill: GOLD });
      break;
    }
    case "detective": {
      const a = unlike(c, [196, 156, 108], [120, 100, 84]), w = W(0.28) + 0.3, h = room * 0.28 + 3.6; hat(front, 0.28, dome(w, h, 0.62), a);
      // Seen a little from the side: a peak before and one behind, the flaps tied up in a bow. That is what one knows it by.
      hat(front, 0.28, [[-w * 0.97, -h * 0.36], [0, -h * 0.5], [w * 0.97, -h * 0.36], [w * 0.95, -h * 0.56], [0, -h * 0.7], [-w * 0.95, -h * 0.56]], tint(a, 0.4));
      hat(front, 0.28, [[-w * 0.6, 0], [-w * 0.52, -h * 0.6], [-w * 0.2, -h * 1.06], [w * 0.2, -h * 1.06], [w * 0.52, -h * 0.6], [w * 0.6, 0]], shade(a, 0.3));
      hat(front, 0.28, [[-4.4, -h - 3], [-1, -h - 1.2], [1, -h - 1.2], [4.4, -h - 3], [4.4, -h - 3], [4, -h + 1.2], [1, -h], [-1, -h], [-4, -h + 1.2], [-4.4, -h - 3]], shade(a, 0.55));
      hat(front, 0.28, [[-w - 5, 1.9], [-w - 5, 1.9], [-w - 1.4, -1.6], [0, -2.6], [w + 1.4, -1.6], [w + 5, 1.9], [w + 5, 1.9], [w * 0.75, 1.1], [0, 0.5], [-w * 0.75, 1.1]], shade(a, 0.5));
      break;
    }
    case "captain": {
      const w = W(0.22) + 0.2, h = room * 0.22 + 4; hat(front, 0.2, [[-w, 0], [-w - 2.4, -h * 0.55], [-w * 0.8, -h * 0.98], [0, -h * 1.22], [w * 0.8, -h * 0.98], [w + 2.4, -h * 0.55], [w, 0]], [214, 220, 234]);
      hat(front, 0.2, [[-w, 0.9], [-w - 0.7, -2.7], [0, -3.2], [w + 0.7, -2.7], [w, 0.9]], [48, 66, 120]); hat(front, 0.2, [[-w * 0.86, 0.2], [0, -0.5], [w * 0.86, 0.2], [w * 0.7, 1.7], [0, 2.5], [-w * 0.7, 1.7]], NIGHT); hat(front, 0.2, place(ellipse(1.9, 1.9), 0, -2.6, 0), GOLD);
      break;
    }
    case "pilot": {
      const a = unlike(c, [150, 98, 62], [92, 66, 56]); hug(front, 1.25, (u) => y0 + room * (0.2 + 1.12 * Math.abs(u) ** 5), a, 1.1);
      const g = [[-7.4, 0], [-6.4, -2.8], [-3.6, -3.7], [-0.9, -2.6], [0, -1.7], [0.9, -2.6], [3.6, -3.7], [6.4, -2.8], [7.4, 0], [6.2, 2.7], [3.6, 3.4], [1.1, 2.4], [0, 1.1], [-1.1, 2.4], [-3.6, 3.4], [-6.2, 2.7]];
      hat(front, 0.08, g, [240, 210, 150]); for (const s of [-1, 1]) hat(front, 0.08, place(ellipse(2.4, 2.1), s * 3.6, -0.1, 0), [70, 84, 110]);
      break;
    }
    case "astronaut": {
      const cy = (y0 + H.base) / 2, big = (z) => pts.map(([x, y]) => [16 + (x - 16) * lerp(1, z, k), cy + (y - cy) * lerp(1, z + 0.02, k)]); back.push({ pts: big(1.2), fill: PALE });
      for (const s of [-1, 1]) loose(box(-1.6, -3.6, 1.6, 3.6), 16 + s * (halfAt(pts, eyes) * 1.2 + 0.4), eyes, 0, unlike(c, [255, 122, 66], [80, 150, 250])); back.push({ pts: big(1.08), fill: [88, 98, 122] });
      break;
    }
    case "doctor": {
      hug(front, 0.36, () => y0 + room * 0.33, [92, 104, 132], -room * 0.12);
      hat(front, 0.13, place(ellipse(4.3, 4.3), 0, 0, 0), [150, 162, 186]); hat(front, 0.13, place(ellipse(3.4, 3.4), 0, 0, 0), [240, 244, 250]); hat(front, 0.13, place(ellipse(1.15, 1.15), 0, 0, 0), [70, 80, 104]);
      break;
    }
    case "athlete": {
      const a = unlike(c, [232, 66, 72], [58, 110, 236]); for (const [u, v, d] of [[0.4, 0, 14], [0, 0, 44]]) loose([[-0.4, -1.3], [4.4, -1.8], [5.6, 0.9], [5.6, 0.9], [-0.4, 1.3]], 16 + W(0.3) - 0.6 + u, Y(0.28) + v, d + lean * 1.1, shade(a, 0.22));
      hug(front, 0.44, () => y0 + room * 0.43, a, -room * 0.12); hug(front, 0.36, () => y0 + room * 0.32, [246, 247, 250], -room * 0.215);
      break;
    }
    case "banker": {
      const a = unlike(c, [78, 84, 108], [48, 52, 66]), w = W(0.24); hat(front, 0.24, dome(w * 0.86, room * 0.24 + 4.8, 0.78), a); hat(front, 0.24, [[-w * 0.87, 0], [-w * 0.87, -2.9], [0, -3.3], [w * 0.87, -2.9], [w * 0.87, 0]], unlike(c, [214, 74, 84], GOLD, PALE));
      hat(front, 0.24, [[-w - 2.4, -1.6], [-w - 1.6, -2.4], [-w * 0.7, -0.9], [0, -0.7], [w * 0.7, -0.9], [w + 1.6, -2.4], [w + 2.4, -1.6], [w * 0.8, 1.2], [0, 1.6], [-w * 0.8, 1.2]], shade(a, 0.3));
      break;
    }
    case "shopkeeper": {
      const w = W(0.12) * 0.92, paper = (g) => [[-w - g, 1.4 + g], [-w - g, 1.4 + g], [-w * 0.72 - g, -5.8 - g], [-w * 0.72 - g, -5.8 - g], [0, -7 - g], [w * 0.72 + g, -5.8 - g], [w * 0.72 + g, -5.8 - g], [w + g, 1.4 + g], [w + g, 1.4 + g], [0, 2 + g]], put = (p, fill) => front.push({ pts: place(p, 16, Y(0.1), sway - 7, k), fill });
      put(paper(0.7), RIM); put(paper(-0.1), [238, 240, 246]); put([[-w, 1.4], [-w, 1.4], [-w * 0.86, -2.1], [-w * 0.86, -2.1], [0, -2.7], [w * 0.86, -2.1], [w * 0.86, -2.1], [w, 1.4], [w, 1.4], [0, 2]], unlike(c, [226, 68, 72], [48, 120, 220]));
      break;
    }
    case "reporter": {
      const a = unlike(c, [104, 122, 158], [146, 130, 112]), w = W(0.24), h = room * 0.24 + 4.8; hat(front, 0.24, [[-w * 0.86, 0], [-w * 0.8, -h * 0.7], [-w * 0.5, -h * 1.12], [0, -h * 0.86], [w * 0.5, -h * 1.12], [w * 0.8, -h * 0.7], [w * 0.86, 0]], a);
      hat(front, 0.24, [[-w * 0.87, 0], [-w * 0.85, -2.7], [0, -3], [w * 0.85, -2.7], [w * 0.87, 0]], shade(a, 0.62)); hat(front, 0.24, place(box(-2, -2.7, 2, 2.7), w * 0.5, -3.6, 14), [250, 250, 252]); hat(front, 0.26, brim(w + 3.4, 1.1, 1.4), shade(a, 0.22));
      break;
    }
    case "knight": {
      const f = 0.32; loose([[-1.4, 1.6], [-2.4, -3.4], [0.6, -7.2], [6.4, -7.8], [11.6, -5], [14, 1.2], [14, 1.2], [10.4, -1.2], [6.4, -2.8], [3.2, -1.8], [1.6, 1.6]], 16, y0 - 0.6, lean * 0.9, unlike(c, [226, 62, 70], [70, 130, 240]));
      const a = unlike(c, STEEL, [222, 176, 88]); hug(front, 0.5, (u) => y0 + room * (f + 0.12 * Math.abs(u) ** 2), a, 1.5); hug(front, 0.5, (u) => y0 + room * (f + 0.12 * Math.abs(u) ** 2), shade(a, 0.42), -room * 0.2); hat(front, f, [[-1.2, 0.6], [-1.2, -room * f - 1.6], [1.2, -room * f - 1.6], [1.2, 0.6]], tint(a, 0.55));
      break;
    }
    case "wizard": {
      const a = unlike(c, [98, 82, 206], [44, 132, 150]), w = W(0.2); hat(front, 0.2, [[-w * 0.84, 0.3], [-w * 0.5, -5], [-1.6, -10.6], [3.6 + lean * 0.05, -12.4 - perk * 0.6], [5.8 + lean * 0.08, -10.4 - perk], [2.8, -9], [w * 0.52, -4.6], [w * 0.84, 0.3]], a);
      hat(front, 0.2, place(STAR.map(([x, y]) => [x * 2.6, y * 2.6]), -0.6, -4.7, -8), GOLD); hat(front, 0.22, brim(w + 3.2, 1.2, 1.5), shade(a, 0.32));
      break;
    }
    case "jester": {
      const a = unlike(c, [226, 70, 92], [88, 76, 190]), b = unlike(c, [255, 202, 62], [84, 206, 190]), w = W(0.26);
      for (const [s, f] of [[-1, a], [1, b]]) { hat(front, 0.26, flip([[0, 0.6], [-0.2, -5.4], [3.4, -8.8], [9, -9.2], [13.4 + s * lean * 0.05, -5.6], [14.2 + s * lean * 0.08, -2.4], [11.6, -4.2], [w * 0.82, -3.6], [w, 0.6]], s), f); hat(front, 0.26, place(ellipse(1.7, 1.7), s * (14 + s * lean * 0.08), -1.7, 0), tint(GOLD, 0.35)); }
      hat(front, 0.26, [[-w, 0.8], [-w, -1.3], [0, -1.9], [w, -1.3], [w, 0.8], [0, 1.3]], [246, 246, 250]);
      break;
    }
    case "pirate": {
      const a = [64, 68, 88], w = W(0.22), hatPts = [[-w - 4.4, -4.4], [-w - 3.4, -5.4], [-w * 0.6, -4], [-w * 0.34, -7.8], [0, -9.4], [w * 0.34, -7.8], [w * 0.6, -4], [w + 3.4, -5.4], [w + 4.4, -4.4], [w * 0.9, 0.6], [0, 1.6], [-w * 0.9, 0.6]];
      hat(front, 0.22, hatPts.map(([x, y]) => [x * 1.05, y * 1.09 + 0.3]), unlike(c, [246, 214, 130], [250, 244, 226])); hat(front, 0.22, hatPts.map(([x, y]) => [x * 0.98, y * 0.94 - 0.5]), a);
      hat(front, 0.22, [[-2.6, -3.6], [-2.2, -6], [0, -7], [2.2, -6], [2.6, -3.6], [1.3, -2.7], [1.2, -1.2], [-1.2, -1.2], [-1.3, -2.7]], [246, 246, 250]);
      break;
    }
    case "royal": {
      const a = unlike(c, GOLD, [150, 162, 190], [255, 240, 176]), w = W(0.16) * 0.86, t = (u, v) => [[u * w, v], [u * w, v]]; hat(front, 0.16, [...t(-1, 0.8), ...t(-1.12, -6.6), [-0.62 * w, -3.2], ...t(-0.46, -8), [-0.22 * w, -3.6], ...t(0, -9), [0.22 * w, -3.6], ...t(0.46, -8), [0.62 * w, -3.2], ...t(1.12, -6.6), ...t(1, 0.8), [0, 1.6]], a);
      hat(front, 0.16, [[-w, 0.8], [-w * 1.03, -1.6], [0, -1], [w * 1.03, -1.6], [w, 0.8], [0, 1.7]], shade(a, 0.28)); for (const [u, g] of [[-0.56, [226, 62, 84]], [0, [70, 130, 240]], [0.56, [226, 62, 84]]]) hat(front, 0.16, place(ellipse(1.15, 1.15), u * w, -2.4 + 0.3 * (1 - Math.abs(u)), 0), g);
      break;
    }
  }
  return { back, front };
}
Object.assign(HEAD_DEFS, {
  hand: { own: true, label: "Deckhand", kind: "egg", a: 12.9, b: 12.2, n: 3, taper: -0.06, cx: 16, cy: 16.5, eyesY: 15.9, spread: 6, mouthY: 21.7, base: 28.7 },
  dog:  { own: true, label: "Sea dog", kind: "egg", a: 13.6, b: 11.7, n: 3.2, taper: 0.05, cx: 16, cy: 17, eyesY: 16, spread: 6.1, mouthY: 22, base: 28.7 },
  fine: { own: true, label: "Elegant", kind: "egg", a: 11.8, b: 13.1, n: 2.7, taper: -0.09, cx: 16, cy: 16.6, eyesY: 15.7, spread: 5.5, mouthY: 21.9, base: 29.7 },
});
for (const k of ["hand", "dog", "fine"]) { const d = HEAD_DEFS[k]; HEADS[k] = { pts: HEAD_KINDS[d.kind](d), eyesY: d.eyesY, spread: d.spread, mouthY: d.mouthY, base: d.base, cy: d.cy }; }
/** The jaw: the head's own lower outline from y0 round to y0, grown by g(u, a), closed by an inner edge. u: -1 … 1 from side to side; g's v: 0 at y0, 1 at the bottom. */
function jaw(H, y0, g, inner, n = 2) {
  const low = H.pts.filter((p) => p[1] > y0).filter((_, i) => i % n === 0), my = H.eyesY, out = low.map(([x, y]) => { const a = Math.atan2(y - my, x - 16), r = g((x - 16) / 13, clamp((y - y0) / (H.base - y0))); return [x + Math.cos(a) * r, y + Math.sin(a) * r]; });
  const w = halfAt(H.pts, y0) + 0.1, edge = []; for (let i = 0; i <= 14; i++) { const u = -1 + i / 7; edge.push([16 + u * w, inner(u)]); }
  return [...out, ...edge];
}
/** The y of the head's lower edge at x; no edge there holds nothing. */
function chinAt(pts, x) {
  let y = -Infinity;
  for (let i = 0; i < pts.length; i++) { const a = pts[i], b = pts[(i + 1) % pts.length]; if ((a[0] - x) * (b[0] - x) <= 0 && a[0] !== b[0]) y = Math.max(y, lerp(a[1], b[1], (x - a[0]) / (b[0] - a[0]))); }
  return y === -Infinity ? Infinity : y;
}
/** Not the page's: a cloth is cut at the head's outline. On a low head the page lets it pass under the chin. */
const cutAt = (H, p) => [p[0], Math.min(p[1], chinAt(H.pts, p[0]))];
/** The bottom of the head as cloth: all that is under a curve. And a stripe of it, held by the outline. f(u): a y, u from -1 to 1. */
const cloth = (H, f) => H.pts.map(([x, y]) => { const Y = f((x - 16) / 13); if (y >= Y) return [x, y]; const w = halfAt(H.pts, Math.min(Y, H.base - 0.1)); return cutAt(H, [16 + clamp(x - 16, -w, w), Y]); });
function stripe(H, f, th) {
  const wide = (o) => { let x = 13; for (let i = 0; i < 24 && (f(x / 13) + o > H.base - 0.05 || halfAt(H.pts, f(x / 13) + o) < x); i++) x -= 0.55; return x; };
  // Under the chin at every width: as wide as the row over it, and cut.
  const w = wide(0), low = wide(th), row = (o, x) => Array.from({ length: 11 }, (_, i) => { const u = -1 + i / 5; return cutAt(H, [16 + u * x, f(u * x / 13) + o]); });
  const a = row(0, w), b = row(th, low > 0 ? low : w).reverse(); return [a[0], ...a, a[10], b[0], ...b, b[10]];
}
/** The mouth's outline (24 points: 13 of the top edge from left to right, 11 of the bottom back) said in five numbers. */
const mouthBox = (p, ink) => { const [a, b, up, lo] = [p[0], p[12], p[6], p[18]], x = (a[0] + b[0]) / 2, y = (up[1] + lo[1]) / 2; return { x, y, top: up[1] - ink, bottom: lo[1] + ink, tilt: Math.atan2(b[1] - a[1], Math.max(1.6, b[0] - a[0])) * 180 / Math.PI, drop: (a[1] + b[1]) / 2 - y }; };
/** WHAT IS ON THE FACE TURNS WITH IT. turn: the head's angle in radians (half its yaw); M: the mouth as it is drawn at this
 *  instant { x, y: its middle; top, bottom: its ink; tilt: degrees; drop: how far its corners hang under its middle }. */
const FACE = { lead: 2.6, side: 0.4, near: 1.08, far: 0.45, restTop: 0.78, arch: 2.9, lift: 0.3, tilt: 0.8, droop: 0.45 };
/** u from -1 to 1 with its middle moved to c; the two ends stay where they are. */
const about = (u, c) => u < c ? (u - c) / (1 + c) : (u - c) / (1 - c);
/** Points drawn on the front of the head, from its axis: they go round it, and stop at the edge. */
const turned = (pts, R, turn) => pts.map(([x, y]) => [Math.abs(x) >= R ? x : R * Math.sin(clamp(Math.asin(x / R) + turn, -1.5, 1.5)), y]);
/** Any moustache. It hangs from the mouth, not from the head: over its middle, a little ahead in a turn, the far side shorter;
 *  it leans as the mouth leans, arches over an open one, and its tips follow the corners. dy: its height over the mouth at rest. */
function moustache(pts, dy, M, turn, k, ky = k) {
  const lead = FACE.lead * Math.sin(turn), rise = Math.max(0, M.y - M.top - FACE.restTop), droop = clamp(M.drop * FACE.droop, -0.5, 0.9);
  const q = (x) => clamp(Math.cos(Math.sign(x) * FACE.side + turn) / Math.cos(FACE.side), FACE.far, FACE.near);
  const bent = pts.map(([x, y]) => [x * q(x) * k, (y + droop * Math.min(1, Math.abs(x) / 6) ** 2) * ky - rise * lerp(FACE.lift, 1, Math.exp(-((x / FACE.arch) ** 2)))]);
  return place(bent, M.x + lead, M.y + dy, M.tilt * FACE.tilt);
}
/** The neck of a cloth: its lowest point under the mouth's side of the head; an open mouth or a low chin pushes it down. */
const collar = (H, mouthY, k, turn, M) => { const c = 0.5 * Math.sin(turn), y = Math.min(mouthY, H.mouthY + 0.9) + 2.75, give = clamp(M.bottom + 0.45 - y, 0, 1.5); return (u) => y + give - 2.2 * about(clamp(u, -1, 1), c) ** 2 + (1 - k) * 6; };
/** Where the middle of a beard is, as a share of the half width at y: under the moustache. */
const midOf = (H, y, M, turn) => clamp((M.x + FACE.lead * Math.sin(turn) - 16) / halfAt(H.pts, y), -0.6, 0.6);
const CLOTH_MARKS = {
  beard(H, c, { mouthY, k, add, turn, M }) {
    const y0 = H.eyesY + 1.2, mid = midOf(H, y0, M, turn), white = unlike(c, [236, 239, 246], [92, 98, 116]);
    add(jaw(H, y0, (u, v) => k * smooth(v * 2.2) * (1 + 1.5 * (1 - Math.min(1, about(clamp(u, -1, 1), mid * 0.5) ** 2 * 1.6)) + 0.4 * Math.cos(about(clamp(u, -1, 1), mid * 0.5) * 15)), (u) => lerp(Math.max(mouthY + 2.1, M.bottom + 0.5), y0, Math.abs(about(u, mid)) ** 2.2), 1), white, clamp(k * 1.6));
  },
  stubble(H, c, { mouthY, k, add, turn, M }) { const y0 = H.eyesY + 2.6, mid = midOf(H, y0, M, turn); add(jaw(H, y0, () => 0.08, (u) => lerp(mouthY - 2.1 + 0.7 * Math.exp(-((about(u, mid) * 6) ** 2)), y0, Math.abs(about(u, mid)) ** 2.4)), mixRgb(c, INK, 0.24), clamp(k)); },
  sunburn(H, c, { at, mouthY, k, add, turn, M }) {
    const hot = c[0] > 190 && c[1] < 120 ? lightOf(c) : mixRgb(c, [255, 74, 84], 0.72), m = (at(-1).x + at(1).x) / 2, e = at(1).y;
    for (const s of [-1, 1]) { const p = at(s), x = p.x + s * 2.1, y = lerp(p.y, mouthY, 0.86); add(inside(place([[-3.2, 0.4], [-2, -1.3], [1, -1.7], [3.2, -0.9], [3, 1], [0.6, 1.6], [-2, 1.5]].map(([a, b]) => [a * s, b]), x, y, 0, k), x - s * 1.5, y, H.pts), hot, 0.95); }
    add(place(ellipse(1.7, 1.25), m, lerp(e, mouthY, 0.5), 0, k), hot, 0.95);
  },
  jersey(H, c, { mouthY, k, px, add, turn, M }) {
    const top = collar(H, mouthY, k, turn, M), room = H.base - H.mouthY - 2.75, n = px <= 22 ? 1 : 2, st = unlike(c, NAVY, [206, 52, 62]), gap = room / (n + 0.4), th = n === 1 ? 1.6 : Math.max(0.95, gap * 0.46);
    add(cloth(H, top), CLOTH);
    for (let i = 0; i < n; i++) { const o = n === 1 ? room * 0.36 : 0.95 + i * gap; add(stripe(H, (u) => top(u) + o, th), st); }
  },
  kerchief(H, c, { mouthY, k, px, add, turn, M }) {
    const a = unlike(c, RED, NAVY, CLOTH), top = collar(H, mouthY, k, turn, M), R = halfAt(H.pts, H.mouthY + 3.4), x = 16 + R * Math.sin(clamp(0.42 + turn, -1.1, 0.95)), y = top((x - 16) / 13) + 1.9;
    add(cloth(H, top), a);
    add(place([[-0.6, 0], [-0.2, 2.8], [-2.6, 5.6], [-2.6, 5.6], [0.6, 5.2], [1.4, 3.4], [3.6, 5.4], [3.6, 5.4], [4.4, 2.6], [1.4, -0.2]], x, y, 0, k), shade(a, 0.34));
    add(place([[-1.8, -1.6], [1.6, -1.9], [2.2, 0.6], [1, 1.9], [-1.4, 1.6], [-2.2, 0]], x, y, 0, k), tint(a, 0.2));
  },
  // The mascots' own: one mark each, drawn whole.
  seabeard(H, c, { mouthY, k, add, turn, M }) {
    const y0 = H.eyesY + 0.9, mid = midOf(H, y0, M, turn), tone = [230, 235, 245];
    add(jaw(H, y0, (u, v) => k * smooth(v * 2) * (1.1 + 2.3 * (1 - Math.min(1, about(clamp(u, -1, 1), mid * 0.5) ** 2 * 1.8)) + 0.45 * Math.cos(about(clamp(u, -1, 1), mid * 0.5) * 16)), (u) => lerp(Math.min(mouthY - 1.7, M.top - 0.95), y0, Math.abs(about(u, mid)) ** 2.6), 1), tone, clamp(k * 1.6));
    add(moustache([[0, -0.9], [1.9, -1.9], [4.4, -1.3], [7.2, 0.6], [7.2, 0.6], [4.6, 1.5], [2.2, 1.1], [0, 0.3], [-2.2, 1.1], [-4.6, 1.5], [-7.2, 0.6], [-7.2, 0.6], [-4.4, -1.3], [-1.9, -1.9]], -1.9, M, turn, k), [196, 205, 224]);
  },
  silk(H, c, { mouthY, k, px, add, turn, M }) {
    CLOTH_MARKS.kerchief(H, c, { mouthY, k, px, add, turn, M });
    const t = px <= 22 ? 1.35 : 1;
    add(moustache([[0, -0.35], [1.5, -1], [3.4, -0.5], [5.6, -1.9], [5.6, -1.9], [4.7, 0.5], [2.6, 0.75], [0, 0.35], [-2.6, 0.75], [-4.7, 0.5], [-5.6, -1.9], [-5.6, -1.9], [-3.4, -0.5], [-1.5, -1]], -2.3, M, turn, k, k * t), mixRgb(c, INK, 0.72));
  },
};
/** The three hats for all, and the mascots' own. cap: how far it is pushed back (1) or slides down (-1). */
function sailorHat(kind, H, c, eyes, { lean, lift, perk, k, cap = 0, turn = 0, pitch = 0 }) {
  const back = [], front = [], pts = H.pts, y0 = topAt(pts, 16), room = eyes - y0, W = (f) => halfAt(pts, y0 + f * room), sway = lean * 0.3;
  const put = (list, f, p, deg, fill, dx = 0, op) => list.push({ pts: place(p, 16 + dx + cap * 0.5, y0 + f * room - lift * 0.4 - cap * 2, deg + sway - cap * 9, k), fill, op });
  const crownOf = (w, h, o) => [[-w + 0.4, -1.9], [-w - o, -h * 0.56], [-w - o * 0.45, -h * 0.86], [-w * 0.5, -h * 1.03], [0, -h * 1.07], [w * 0.5, -h * 1.03], [w + o * 0.45, -h * 0.86], [w + o, -h * 0.56], [w - 0.4, -1.9], [0, -1.5]];
  /** The back of an oilskin, long, to keep the rain off the neck: it falls behind the head and turns out at the end. */
  const flaps = (w, low, room, o) => { const side = [[w * 0.8, -3], [w + 1.7, -0.4], [low + o * 0.62, room * 0.36], [low + o, room * 0.72], [low + o + 0.5, room * 0.9], [low + o - 1.6, room * 1.02], [low - 2, room * 0.92]]; return [...side, ...flip(side, -1).reverse()]; };
  if (kind === "bachi") {
    const w = W(0.2) - 0.1, h = 7.2, f = 0.2, d = -4, C = crownOf(w, h, 2.7);
    put(front, f, C, d, FOLD); put(front, f, C.map(([x, y]) => [x * 0.95 - 0.1, (y + h * 0.62) * 0.84 - h * 0.62 - 0.15]), d, CLOTH);
    put(front, f, [[-w, 0.9], [-w, 0.9], [-w - 0.1, -2.5], [-w * 0.5, -3.1], [0, -3.3], [w * 0.5, -3.1], [w + 0.1, -2.5], [w, 0.9], [w, 0.9], [w * 0.5, 0.2], [0, 0], [-w * 0.5, 0.2]], d, unlike(c, NAVY, [24, 28, 42]));
    put(front, f, place(ellipse(2.9, 2.5), 0, -h - 0.9, 0), d + lean * 0.1, RED);
  }
  if (kind === "whitecap") {
    const w = W(0.2), f = 0.2, d = 9, cup = (g) => [[-w * 0.93 - g, 0.8 + g], [-w - 1.5 - g, -4.4], [-w - 1.2 - g, -5.6 - g], [0, -6.2 - g], [w + 1.2 + g, -5.6 - g], [w + 1.5 + g, -4.4], [w * 0.93 + g, 0.8 + g], [0, 1.7 + g]];
    put(front, f, [[-w * 0.86, -4], [-w * 0.82, -7.4], [-w * 0.42, -9.3], [0, -9.7], [w * 0.42, -9.3], [w * 0.82, -7.4], [w * 0.86, -4]], d, FOLD);
    put(front, f, cup(0.35), d, shade(FOLD, 0.12)); put(front, f, cup(-0.2).map(([x, y]) => [x, y - 0.25]), d, CLOTH);
  }
  if (kind === "oilskin") {
    const a = unlike(c, OIL, [52, 104, 176]), w = W(0.26), f = 0.26, h = room * 0.26 + 4.6, low = halfAt(pts, eyes);
    put(back, f, flaps(w, low, room, 3.4), 0, mixRgb(a, a === OIL ? [176, 92, 8] : INK, 0.5));
    put(front, f, [[-w, 0.2], [-w * 0.96, -h * 0.5], [-w * 0.62, -h * 0.95], [0, -h * 1.14], [w * 0.62, -h * 0.95], [w * 0.96, -h * 0.5], [w, 0.2]], 0, a);
    put(front, f, [[-1, 0], [-0.8, -h * 1.02], [0, -h * 1.16], [0.8, -h * 1.02], [1, 0]], 0, shade(a, 0.17));
    put(front, f, [[-w - 2.6, 1.9], [-w - 2.2, 0.2], [-w * 0.6, -2.5], [0, -3.1], [w * 0.6, -2.5], [w + 2.2, 0.2], [w + 2.6, 1.9], [w * 0.7, 0.9], [0, 0.6], [-w * 0.7, 0.9]], 0, tint(a, 0.28));
  }
  if (kind === "deckhand") {
    const w = W(0.17) - 0.3, h = 7, f = 0.17, d = -9, C = crownOf(w, h, 2.9), tone = hairOf(c);
    // The lock: one stroke out from under the band on the high side, it falls and curls to a point.
    put(front, 0.2, turned([[6.4, -2.6], [6, 0.2], [3.7, 2.6], [1, 4.2], [-0.5, 6.2], [-2.3, 5.8], [-2.3, 5.8], [-1.5, 4.6], [-1.5, 2.9], [-1, 0.4], [0.6, -2.6]], 11, turn).map(([x, y]) => [x, y > 0 ? y + 1.4 * pitch * clamp(y / 6) : y * (1 + 1.3 * Math.max(0, cap))]), lean * 0.35, tone, 0, clamp(k * 2));
    put(front, f, C, d, FOLD, -0.5); put(front, f, C.map(([x, y]) => [x * 0.955 - 0.15, (y + h * 0.62) * 0.83 - h * 0.62 - 0.2]), d, CLOTH, -0.5);
    put(front, f, [[-w + 0.3, 1.5], [-w - 0.5, 0.5], [-w - 0.2, -2.5], [-w * 0.5, -3.2], [0, -3.4], [w * 0.5, -3.2], [w + 0.2, -2.5], [w + 0.5, 0.5], [w - 0.3, 1.5], [w * 0.5, 0.2], [0, -0.2], [-w * 0.5, 0.2]], d, NAVY, -0.5);
    put(front, f, place(ellipse(3, 2.6), 0.4, -h - 1.1, 0), d + lean * 0.1, RED, -0.5);
  }
  if (kind === "seadog") {
    const a = OIL, w = W(0.24), f = 0.24, h = room * 0.24 + 5, low = halfAt(pts, eyes);
    put(back, f, flaps(w, low, room, 4), 0, mixRgb(a, [176, 92, 8], 0.5));
    put(front, f, [[-w, 0.2], [-w * 0.98, -h * 0.5], [-w * 0.64, -h * 0.97], [0, -h * 1.15], [w * 0.64, -h * 0.97], [w * 0.98, -h * 0.5], [w, 0.2]], 0, a);
    put(front, f, [[-w - 3.2, 2.1], [-w - 2.8, 0.2], [-w * 0.6, -3], [0, -3.8], [w * 0.6, -3], [w + 2.8, 0.2], [w + 3.2, 2.1], [w * 0.7, 0.9], [0, 0.5], [-w * 0.7, 0.9]], 0, tint(a, 0.34));
  }
  if (kind === "dandy") {
    const w = W(0.16) - 0.4, f = 0.16, d = 13, hair = mixRgb(c, INK, 0.66), cup = (g) => [[-w * 0.9 - g, 0.7 + g], [-w - 1.5 - g, -4], [-w - 1.1 - g, -5.2 - g], [0, -6 - g], [w + 1.1 + g, -5.2 - g], [w + 1.5 + g, -4], [w * 0.9 + g, 0.7 + g], [0, 1.6 + g]];
    // The hair: a wave from the high side across the forehead, its end turned up.
    put(front, 0.2, [...turned([[5, -2.6], [3.4, 0.4], [-1, 2.6], [-6, 2.9], [-9.2, 4], [-10.4, 8.6]], 12.4, turn), [-11.3, 9.4], [-12, 8.4], [-12.6, 3.6], [-11.8, -0.6], [-8.4, -3.9], [-2.6, -5]], lean * 0.2, hair, 0, clamp(k * 2));
    put(front, f, [[-w * 0.84, -3.6], [-w * 0.8, -7], [-w * 0.4, -8.9], [0, -9.3], [w * 0.4, -8.9], [w * 0.8, -7], [w * 0.84, -3.6]], d, FOLD, 1.3);
    put(front, f, cup(0.35), d, shade(FOLD, 0.12), 1.3); put(front, f, cup(-0.2).map(([x, y]) => [x, y - 0.25]), d, CLOTH, 1.3);
  }
  return { back, front };
}
// ---------------------------------------------------------------------------------------------
// THE TEMPER: its own habits. At rest and at work each has its own acts, its own posture, and its own way to begin a move and
// to end it. In the states that speak to you (asking, a message, something broke, held) it changes nothing: the state is read first.
// ---------------------------------------------------------------------------------------------
const EVEN = { every: 1, speed: 1, size: 1, aside: [0.5, 0], blink: 1, into: smooth, out: smooth };
/** The nod of one who hears a message is the same for all. */
const NOD = { ...EVEN, size: 1.15 };
const POSE_KEYS = ["yaw", "pitch", "roll", "gx", "gy", "bob", "sx", "sy", "grow", "squint", "cutL", "cutR"], POSE_MOUTH = ["mWide", "mCurve", "mTilt", "mDx", "mOpen", "mRound"];
const either = (r) => r() < 0.5 ? -1 : 1;
Object.assign(WAYS, {
  // calm
  longBlink: [{ env: [["lid", 0, 0.7, 0.9, 0.9, 1], ["pitch", 0.1, 0.8, 0.7, 0.9, 0.3], ["mCurve", 0.2, 0.6, 0.9, 0.8, -0.12]] }, { env: [["lid", 0, 0.6, 1.4, 1, 1], ["sy", 0.3, 0.8, 0.4, 1, 0.05], ["mCurve", 0.2, 0.6, 1.2, 0.8, -0.12]] }],
  deepIn: [{ env: [["sy", 0, 1.2, 0.3, 1.5, 0.1], ["sx", 0, 1.2, 0.3, 1.5, -0.03], ["bob", 0, 1.2, 0.3, 1.5, -0.5], ["lid", 0.9, 0.5, 0.7, 0.9, 0.95], ["mRound", 1.6, 0.3, 0.5, 0.6, 0.8]] }],
  slowTurn: [(r) => { const s = either(r); return { env: [["yaw", 0, 1.1, 0.7, 1.2, 0.5 * s], ["gx", 0, 1, 0.8, 1.2, 0.45 * s]] }; }],
  slowNod: [{ env: [["pitch", 0, 0.5, 0.15, 0.7, 0.6], ["bob", 0, 0.5, 0.15, 0.7, 1.1], ["lid", 0.1, 0.4, 0.2, 0.6, 0.7]] }],
  // lively
  bounce: [(r) => { const s = either(r); return { env: [...hopEnv(0, 1.9), ...hopEnv(0.42, 1.5), ["roll", 0.05, 0.16, 0.08, 0.16, 9 * s], ["roll", 0.47, 0.16, 0.08, 0.2, -9 * s], ["mOpen", 0.05, 0.1, 0.5, 0.2, 0.5], ["mCurve", 0, 0.1, 0.7, 0.2, -0.1]] }; }],
  beat: [(r) => { const n = count(r, 4, 6), b = 0.24, s = either(r); return { env: times(n, (i) => [["roll", i * b, b * 0.8, 0, b * 0.8, 9 * s * (i % 2 ? -1 : 1)], ["hx", i * b, b * 0.8, 0, b * 0.8, 1.1 * s * (i % 2 ? -1 : 1)], ["bob", i * b + b * 0.4, b * 0.4, 0, b * 0.4, 0.8]]) }; }],
  lookAll: [(r) => { const s = either(r); return { gaze: [[0, 0.95 * s, -0.2], [0.32, -0.95 * s, -0.2], [0.66, 0.2 * s, -0.9], [0.95, 0, 0]], env: [["grow", 0, 0.1, 0.8, 0.2, 0.08]] }; }],
  sing: [(r, s) => { const n = count(r, 5, 8), b = 0.22, k = either(r); return { gaze: times(n, (i) => [[i * b, -0.6 + 1.2 * i / (n - 1), -0.05]]).concat([[n * b, 0, 0]]), env: times(n, (i) => [["roll", i * b, b * 0.8, 0, b * 0.9, 8 * k * (i % 2 ? -1 : 1)], ["mOpen", i * b, 0.06, 0.03, 0.09, within(r(), [0.7, 1.2])], ["mWide", i * b, 0.06, 0.03, 0.09, i % 2 ? -0.5 : -0.2], ["bob", i * b + b * 0.4, b * 0.35, 0, b * 0.4, -0.9]]) }; }],
  // dreamy
  follows: [{ mirror: true, env: [["gx", 0, 1.5, 0.3, 1.5, -0.95], ["gy", 0.5, 0.8, 0, 1, -0.15], ["yaw", 0.2, 1.5, 0.3, 1.5, -0.45], ["roll", 0, 1.6, 0.3, 1.6, -13], ["mRound", 0.8, 0.5, 0.8, 0.6, 0.6]] }],
  floats: [{ env: [["bob", 0, 1.3, 0.3, 1.6, -1.9], ["sy", 0, 1.3, 0.3, 1.6, 0.04], ["roll", 0.2, 1.2, 0.4, 1.4, 4], ["lid", 0.6, 0.8, 0.8, 0.9, 0.55]] }],
  comesBack: [{ env: [["gx", 0, 0.1, 1.1, 1.2, -0.4], ["gy", 0, 0.1, 1.1, 1.2, 0.95], ["roll", 0, 0.16, 1, 1.3, -8], ["pitch", 0, 0.16, 1, 1.3, 0.35], ["lid", 0.12, 0.07, 0.02, 0.14, 1], ["lid", 0.42, 0.07, 0.02, 0.14, 1], ["grow", 0, 0.1, 0.8, 0.8, 0.08], ["mRound", 0, 0.12, 0.6, 0.5, 0.7]] }],
  lost: [(r) => ({ env: [["gy", 0, 0.7, within(r(), [1, 2]), 0.12, -1.5], ["gx", 0, 0.8, 1.2, 0.12, 0.6], ["pitch", 0, 0.8, 1.2, 0.2, -0.75], ["roll", 0, 0.9, 1.1, 0.2, 9], ["opL", 0.1, 0.6, 1.2, 0.15, 0.7], ["opR", 0.1, 0.6, 1.2, 0.15, 0.7], ["mRound", 0.3, 0.5, 1, 0.15, 0.8]] })],
  // shy
  peekUp: [{ env: [["gy", 0, 0.12, 0.75, 0.1, -1.05], ["gx", 0, 0.12, 0.75, 0.1, 0.5], ["pitch", 0.1, 0.25, 0.45, 0.14, -0.3], ["opL", 0, 0.1, 0.75, 0.1, 1], ["opR", 0, 0.1, 0.75, 0.1, 1], ["bob", 0.98, 0.12, 0.5, 0.5, 1.5], ["sy", 0.98, 0.12, 0.5, 0.5, -0.08], ["lid", 0.98, 0.1, 0.35, 0.3, 0.95]] }, { env: [["gy", 0, 0.12, 0.28, 0.1, -1.05], ["gx", 0, 0.12, 0.28, 0.1, 0.5], ["gy", 0.75, 0.12, 0.6, 0.1, -1.05], ["gx", 0.75, 0.12, 0.6, 0.1, 0.5], ["opL", 0, 0.1, 0.3, 0.1, 1], ["opR", 0, 0.1, 0.3, 0.1, 1], ["opL", 0.75, 0.1, 0.6, 0.1, 1], ["opR", 0.75, 0.1, 0.6, 0.1, 1], ["bob", 1.5, 0.12, 0.4, 0.5, 1.4], ["sy", 1.5, 0.12, 0.4, 0.5, -0.07]] }],
  shrink: [{ env: [["sy", 0, 0.25, 1, 0.8, -0.12], ["sx", 0, 0.25, 1, 0.8, -0.05], ["bob", 0, 0.25, 1, 0.8, 1.1], ["lid", 0, 0.2, 0.7, 0.5, 0.75], ["mWide", 0, 0.2, 1, 0.5, -0.4]] }],
  fidget: [{ env: [["gx", 0, 0.09, 0.4, 0.09, 1], ["gx", 0.7, 0.09, 0.3, 0.09, 1], ["mDx", 0, 0.15, 0.9, 0.3, 0.8]], osc: [["hx", 0.1, 0.8, 4, 0.8]] }],
  // proud
  chinUp: [{ env: [["pitch", 0, 0.45, 1, 0.6, -0.55], ["bob", 0, 0.45, 1, 0.6, -1.5], ["sy", 0, 0.45, 1, 0.6, 0.05], ["lid", 0.2, 0.35, 0.8, 0.5, 1], ["mCurve", 0.2, 0.3, 0.8, 0.5, -0.2], ["mWide", 0.2, 0.3, 0.8, 0.5, 0.25]] }],
  profile: [(r) => { const s = either(r); return { env: [["yaw", 0, 0.6, 1.1, 0.7, 0.95 * s], ["gx", 0.9, 0.12, 0.6, 0.14, -1.1 * s], [s > 0 ? "opL" : "opR", 0.9, 0.14, 0.6, 0.3, 0.9], ["bob", 0, 0.6, 1.1, 0.7, -0.6]] }; }],
  swell: [{ env: [["sx", 0, 0.5, 0.6, 0.18, 0.09], ["sy", 0, 0.5, 0.6, 0.18, 0.08], ["bob", 0, 0.5, 0.6, 0.18, -0.6], ["mWide", 0.1, 0.4, 0.6, 0.2, -0.35]] }],
  approves: [{ env: [["bob", 0, 0.2, 0.05, 0.35, 1.5], ["pitch", 0, 0.2, 0.05, 0.35, 0.55], ["lid", 0, 0.2, 0.3, 0.4, 0.9], ["mCurve", 0, 0.2, 0.8, 0.4, -0.25], ["bob", 0.7, 0.2, 0.05, 0.4, 1], ["pitch", 0.7, 0.2, 0.05, 0.4, 0.4]] }],
  // grumpy
  puffs: [{ env: [["sx", 0, 0.35, 0.45, 0.1, 0.11], ["sy", 0, 0.35, 0.45, 0.1, 0.03], ["mWide", 0, 0.3, 0.5, 0.08, -0.5], ["mOpen", 0.84, 0.06, 0.16, 0.25, 0.6], ["sy", 0.84, 0.1, 0.3, 0.6, -0.08], ["bob", 0.84, 0.1, 0.3, 0.6, 1.2]] }],
  sideEye: [(r) => { const s = either(r); return { env: [["yaw", 0, 0.35, 1.7, 0.6, 0.85 * s], ["gx", 0, 0.12, 0.6, 0.1, 0.5 * s], ["gx", 0.85, 0.12, 0.8, 0.3, -1.05 * s], ["roll", 0, 0.35, 1.7, 0.6, 5 * s], ["mDx", 0.85, 0.15, 0.8, 0.3, -0.8 * s]] }; }],
  saysNo: [(r) => { const b = 0.2; return { env: [...times(count(r, 3, 4), (i) => [["yaw", i * b, b * 0.7, 0, b * 0.8, i % 2 ? 0.5 : -0.5]]), ["mOpen", 0.05, 0.07, 0.05, 0.1, 0.45], ["mOpen", 0.38, 0.07, 0.05, 0.1, 0.55], ["bob", 0.1, 0.2, 0.5, 0.4, 0.8]] }; }],
});
for (const [k, s] of Object.entries({
  readSlow: { syllables: [3, 5], open: [0.5, 0.8], nods: 0, breath: true, pace: 1.75 },
  hurried: { syllables: [7, 12], open: [0.7, 1.1], nods: 0.2, breath: false, pace: 0.75 },
  murmur: { syllables: [3, 6], open: [0.45, 0.8], nods: 0, breath: false, pace: 1.35 },
  whisper: { syllables: [3, 6], open: [0.22, 0.42], nods: 0, breath: false, pace: 0.95, low: true },
  dictate: { syllables: [3, 4], open: [0.95, 1.3], nods: 1, breath: false, pace: 1.7 },
  mumble: { syllables: [3, 6], open: [0.5, 0.8], nods: 0.05, breath: false, pace: 1, low: true },
})) WRITTEN[k] = (r) => WRITTEN.phrase(r, s);
const TEMPERS = {
  calm: { label: "Calm", every: 1.45, workEvery: 4, speed: 0.95, blink: 1.6, into: (k) => smooth(smooth(k)), out: (k) => smooth(smooth(k)),
    pose: { squint: 0.3, mWide: 0.22, mCurve: -0.12 }, workPose: { squint: 0.2 },
    rest: [["longBlink", 4], ["deepIn", 3], ["slowTurn", 2]], work: [["readSlow", 5], ["longBlink", 2], ["slowNod", 1.6]],
    text: "Closes his eyes for a whole breath, swells, opens them again. No start, no end.", look: "the eyes that stay shut a long time.", atWork: "one slow phrase, then a silence with the eyes shut." },
  lively: { label: "Lively", every: 1.25, workEvery: 2.4, speed: 1.1, blink: 1, into: (k) => outBack(k, 2), out: (k) => outBack(k, 1.6),
    pose: { grow: 0.07, bob: -0.5, sy: 0.025, mWide: 0.15, mCurve: -0.16, mOpen: 0.1 }, workPose: { grow: 0.05, bob: -0.3 },
    rest: [["beat", 4], ["bounce", 3], ["lookAll", 3]], work: [["sing", 4], ["hurried", 3], ["exclaim", 1.6], ["bounce", 1.2]],
    text: "Beats time with his head, hops twice, looks everywhere. Each move goes too far and comes back.", look: "the head that beats time.", atWork: "he sings what he reads, a head swing on each syllable." },
  dreamy: { label: "Dreamy", every: 1.6, workEvery: 1.5, speed: 1, blink: 1.6, into: (k) => smooth(k) ** 1.5, out: (k) => smooth(clamp(k) ** 1.3),
    pose: { gx: 0.4, gy: -0.95, pitch: -0.35, roll: 7, yaw: 0.12, mWide: -0.3, mOpen: 0.12 }, workPose: { roll: 5, gx: 0.1 },
    rest: [["follows", 4], ["floats", 2.4], ["comesBack", 2.4]], work: [["murmur", 4], ["lost", 3.4]],
    text: "Head to one side, eyes on the ceiling. Follows something slowly, then comes back to you with a start, and leaves again.", look: "the eyes up there, and the start when he comes back.", atWork: "he reads a little, his eyes go up, then he drops back to his line." },
  shy: { label: "Shy", every: 1.4, workEvery: 5, speed: 1, blink: 1.1, into: outCubic, out: (k) => k < 0.5 ? 0.55 * smooth(2 * k) : 0.55 + 0.45 * smooth(2 * k - 1),
    pose: { gx: -0.5, gy: 0.95, pitch: 0.7, bob: 1.1, roll: -5, sy: -0.035, sx: -0.02, cutL: 0.36, cutR: 0.36, mWide: -0.38 }, workPose: { pitch: 0.35, bob: 0.8, roll: -4, sx: -0.02, sy: -0.03, mWide: -0.4 },
    rest: [["peekUp", 5], ["shrink", 2], ["fidget", 2]], work: [["whisper", 5], ["peekUp", 2.4], ["shrink", 1]],
    text: "Head low, eyes down and aside. A quick look at you, and he makes himself small. Comes back in two times.", look: "the quick look up, then down.", atWork: "lips that hardly move, then a check that nobody heard." },
  proud: { label: "Proud", every: 1.15, workEvery: 3, speed: 1, blink: 1.5, into: (k) => inOutBack(k, 1.3), out: smooth,
    pose: { pitch: -0.95, bob: -0.9, sy: 0.05, gy: 0.75, cutL: 0.3, cutR: 0.3, mTilt: -0.28, mWide: 0.15, mCurve: -0.08 }, workPose: { pitch: -0.75, bob: -0.7, sy: 0.04, mTilt: -0.26 },
    rest: [["chinUp", 3], ["profile", 3.4], ["swell", 2]], work: [["dictate", 5], ["approves", 3], ["swell", 0.8]],
    text: "Chin up, looks down on you from under his lids. Turns to show his profile, an eye on you. Draws back before each move.", look: "the chin up and the half smile.", atWork: "dictates, a nod on each word, then approves himself." },
  grumpy: { label: "Grumpy", every: 1.15, workEvery: 3.4, speed: 1, blink: 1.4, into: (k) => outCubic(k), out: (k) => clamp(k) ** 2,
    pose: { cutL: 0.46, cutR: 0.34, squint: -0.3, pitch: 0.25, bob: 0.5, gx: 0.35, roll: -2.5, mCurve: 0.42, mWide: 0.2, mDx: 0.3 }, workPose: { cutL: 0.2, cutR: 0.08, mCurve: 0.3, mWide: -0.1 },
    rest: [["sideEye", 4], ["puffs", 3], ["saysNo", 1.6]], work: [["mumble", 5], ["saysNo", 2], ["puffs", 1.6]],
    text: "One lid lower than the other, the mouth down. Turns away and watches you from the corner of his eye, puffs. Drops at once, drags back.", look: "the uneven lids and the mouth down.", atWork: "mumbles low, says no to what he reads, puffs." },
};
/** What a temper gives in each state: at rest and at work all of it; while he watches his sessions a little of its pace; elsewhere nothing. */
const CLASS_OF = { "n.rest": 0, "n.busyA": 1, "n.busyB": 1, "n.busyC": 1 };
for (const T of Object.values(TEMPERS)) {
  const all = (P) => [...POSE_KEYS, ...POSE_MOUTH].map((k) => P[k] || 0), base = { ...EVEN, into: T.into, out: T.out, blink: T.blink, speed: T.speed };
  T.poses = [all(T.pose), all(T.workPose), all({})]; T.by = [{ ...base, every: T.every, acts: T.rest }, { ...base, every: T.workEvery, acts: T.work }];
}
// The mascots' own habits, at rest and at work only: every other state is everybody's, number for number.
Object.assign(WAYS, {
  // The deck: the whole head goes from side to side, slowly, and the eyes stay on the horizon.
  onDeck: [(r) => { const n = count(r, 2, 4), b = within(r(), [0.95, 1.2]), s = either(r); return { env: times(n, (i) => { const d = s * (i % 2 ? -1 : 1); return [["roll", i * b, b * 0.9, 0.04, b, 8 * d], ["hx", i * b, b * 0.9, 0.04, b, 1.1 * d], ["gx", i * b, b * 0.9, 0.04, b, -0.3 * d], ["bob", i * b + b * 0.5, b * 0.45, 0, b * 0.5, 0.7]]; }) }; }],
  // The horizon: far to one side, the eyes narrow, and he stays there.
  horizon: [(r) => { const s = either(r), h = within(r(), [1.6, 2.6]); return { env: [["gx", 0, 0.12, h, 0.12, 0.95 * s], ["gy", 0, 0.12, h, 0.12, -0.2], ["yaw", 0.1, 0.6, h - 0.5, 0.7, 0.55 * s], ["pitch", 0.1, 0.6, h - 0.5, 0.7, -0.3], ["cutL", 0.35, 0.4, h - 0.7, 0.25, 0.1], ["cutR", 0.35, 0.4, h - 0.7, 0.25, 0.1], ["squint", 0.35, 0.4, h - 0.7, 0.25, 0.3], ["mWide", 0.3, 0.4, h - 0.6, 0.4, 0.18]] }; }],
  // The cap slides down, a toss of the head, and it sits further back than before. It takes its time to come down again.
  pushCap: [{ env: [["cap", 0, 0.9, 0.15, 0.1, -0.75], ["gy", 0.45, 0.12, 0.55, 0.1, -0.9], ["pitch", 0.85, 0.16, 0, 0.12, 0.45], ["bob", 0.85, 0.16, 0, 0.12, 0.9], ["pitch", 1.1, 0.12, 0.1, 0.4, -0.6], ["bob", 1.1, 0.12, 0.06, 0.3, -1.6], ["cap", 1.12, 0.14, 1.2, 1.5, 1], ["mCurve", 1.3, 0.2, 0.7, 0.5, -0.16], ["mWide", 1.3, 0.2, 0.7, 0.5, 0.2]] }],
  // The old one chews on nothing, grumbles in his beard.
  chews: [(r) => { const n = count(r, 4, 7), b = 0.3; return { env: times(n, (i) => [["mDx", i * b, b * 0.45, 0, b * 0.5, i % 2 ? 0.7 : -0.7], ["mOpen", i * b, b * 0.4, 0, b * 0.45, 0.16], ["bob", i * b, b * 0.4, 0, b * 0.45, 0.25]]).concat([["mWide", 0, 0.2, n * b - 0.3, 0.3, -0.25]]) }; }],
  // The elegant one: one lid, a corner of the mouth. Over in half a second.
  winks: [{ env: [["wink", 0.12, 0.08, 0.16, 0.16, 1], ["roll", 0, 0.22, 0.5, 0.5, 6], ["mCurve", 0.05, 0.2, 0.6, 0.4, -0.2], ["mWide", 0.05, 0.2, 0.6, 0.4, 0.3], ["pitch", 0, 0.22, 0.4, 0.5, -0.2]] }],
});
TEMPERS.deckhand = { own: true, label: "Deckhand", every: 1.05, workEvery: 2.4, speed: 1, blink: 1.2, into: smooth, out: (k) => outBack(k, 1.2),
  pose: { roll: -1.5, pitch: -0.25, mTilt: -0.26, mWide: 0.7, mCurve: -0.2, mDx: 0.25, bob: -0.2 }, workPose: { mTilt: -0.14, bob: -0.2 },
  rest: [["onDeck", 5], ["horizon", 3], ["pushCap", 3]], work: [["hurried", 3], ["dictate", 2], ["pushCap", 1.4]] };
TEMPERS.seadog = { own: true, label: "Sea dog", every: 1.3, workEvery: 3.4, speed: 0.9, blink: 1.6, into: smooth, out: smooth,
  pose: { pitch: -0.1, roll: -2, squint: 0.35, mWide: 0.25, mCurve: -0.05, mTilt: 0.1 }, workPose: { squint: 0.1 },
  rest: [["horizon", 5], ["chews", 3], ["onDeck", 3]], work: [["mumble", 5], ["chews", 2], ["slowNod", 1.6]] };
TEMPERS.dandy = { own: true, label: "Elegant", every: 1.15, workEvery: 3, speed: 1, blink: 1.4, into: (k) => inOutBack(k, 1), out: smooth,
  pose: { pitch: -0.45, bob: -0.4, roll: -3, gx: 0.12, mTilt: -0.3, mWide: 0.5, mCurve: -0.12, mDx: 0.35 }, workPose: { pitch: -0.4, mTilt: -0.2 },
  rest: [["winks", 3], ["profile", 3], ["onDeck", 2.4], ["horizon", 2]], work: [["dictate", 5], ["approves", 3]] };
for (const T of [TEMPERS.deckhand, TEMPERS.seadog, TEMPERS.dandy]) {
  const all = (P) => [...POSE_KEYS, ...POSE_MOUTH].map((k) => P[k] || 0), base = { ...EVEN, into: T.into, out: T.out, blink: T.blink, speed: T.speed };
  T.poses = [all(T.pose), all(T.workPose), all({})]; T.by = [{ ...base, every: T.every, acts: T.rest }, { ...base, every: T.workEvery, acts: T.work }];
}
const NO_POSES = [0, 1, 2].map(() => [...POSE_KEYS, ...POSE_MOUTH].map(() => 0));

DETAIL[36] = { key: 36, eye: 1.083, spread: 1.009, weight: 1.133, gain: 1.058, lid: 0.928, glint: 1.067, glint2: false, mouth: 1.311, mouthWave: 0.956 };
const tuningFor = (px) => DETAIL[px <= 16 ? 16 : px <= 22 ? 22 : px <= 36 ? 36 : px <= 40 ? 40 : 128];
/** The window's own square: room above the head for the hop, and here for what the head wears. */
const VIEW = [-2.85, -4.5, 37.7];

const BACK_KEYS = ["yaw", "pitch", "roll", "gx", "gy", "bob", "hx", "sx", "sy", "drop"];
const SMOOTH_KEYS = ["lid", "alpha", "grey", "weight", "glint", "load", "squint", "eyL", "eyR", "opL", "opR", "grow", "lagL", "lagR", "cutL", "cutR", "cap", "wink"];
const MOUTH_KEYS = ["mOpen", "mWide", "mCurve", "mRound", "mDx", "mDy", "mPhase"];
const GLANCE = TIMING.headFollow.delay + TIMING.headFollow.duration;
const faces = [];
const mixAny = (a, b, k) => typeof a === "number" ? lerp(a, b, k) : a.map((v, i) => mixAny(v, b[i], k));
function restingMouth(name, det) {
  const M = MOUTHS[name], m = { ...MOUTH_BASE, ...M.shape }; m.wave *= det.mouthWave;
  return { pts: mouthOutline(m).map(([x, y]) => [x * det.mouth, y * det.mouth]), alpha: M.alpha, weight: M.weight };
}
function targetOf(name, det) {
  const e = EXPRESSIONS[name];
  const p = { yaw: 0, pitch: 0, roll: 0, gx: 0, gy: 0, bob: 0, hx: 0, sx: 1, sy: 1, drop: 0, load: 0, squint: 0, eyL: 0, eyR: 0, opL: 0, opR: 0, grow: 0, lagL: 0, lagR: 0, cutL: 0, cutR: 0, cap: 0, wink: 0, ...e.look, lid: e.lid, alpha: e.tone.alpha, grey: e.tone.grey, weight: e.weight, glint: e.glint };
  return { p, eye: eyesFor(det)[e.eye], square: formsFor(det, "square")[e.eye], almond: formsFor(det, "almond")[e.eye], mouth: restingMouth(name, det) };
}

/** One face. bot(): { head, colour, eyes, top, mark, mouth, temper }, read at each frame drawn. */
class Face {
  constructor({ px, seed, state, bot }) {
    Object.assign(this, { px, seed, state, prev: state, bot, detail: tuningFor(px), rand: rng(seed) });
    this.to = this.from = targetOf(state, this.detail);
    this.t0 = this.doneT0 = -100; this.len = 0.001; this.tweens = {}; this.busyTill = 0; this.drawn = 0;
    this.blink = { next: EXPRESSIONS[state].blink ? within(this.rand(), [0.4, 3]) : Infinity, start: -10, double: false };
    // What it wears is a little stiffer or looser from one bot to the next; lastWay: how each act was played last.
    this.lastWay = {}; this.loose = within(rng(seed ^ 0x6c6f6f73)(), [0.8, 1.25]); this.blinkLag = 0; this.blinkSide = 1;
    this.spring = null; this.fresh(0, true);
    faces.push(this);
  }
  temper() { const T = TEMPERS[this.bot().temper], c = CLASS_OF[this.state]; return T && c !== undefined ? T.by[c] : EVEN; }
  /** The temper's own posture in this state: numbers added to the look and to the mouth. It slides when the temper changes. */
  posture(t, still) { const id = this.bot().temper, P = this.tween("temper", id, (TEMPERS[id] || {}).poses || NO_POSES, t, still, 0.6); return P[CLASS_OF[this.state] ?? 2]; }
  fresh(t, first) {
    const e = EXPRESSIONS[this.state];
    this.gaze = { from: [0, 0], to: [0, 0], hfrom: [0, 0], t0: t - 10 };
    this.glanceAt = t + within(this.rand(), [3, 8]);
    this.act = null; this.since = t; this.round = null; this.past = []; this.entry = baseOf(this.state) === "asking" ? null : { size: within(this.rand(), [0.75, 1.2]), side: this.rand() < 0.5 ? -1 : 1 }; this.opening = first ? null : e.start;
    this.scan = { stop: 0, stops: 4, line: 0, at: t + 0.4 };
    this.actAt = e.acts ? t + (first ? within(this.rand(), [0.3, e.every[1]]) : this.len + e.first + (e.start ? within(this.rand(), [0, 0.1]) : within(this.rand(), [0, Math.min(1.6, e.every[1] * 0.6)]))) : Infinity;
  }
  tween(key, id, value, t, still, len = TIMING.variant) {
    let s = this.tweens[key];
    if (!s || still) s = this.tweens[key] = { id, from: value, to: value, t0: -100 };
    if (s.id !== id) { s.from = mixAny(s.from, s.to, smooth((t - s.t0) / len)); s.to = value; s.id = id; s.t0 = t; this.busyTill = Math.max(this.busyTill, t + len + 0.05); }
    return mixAny(s.from, s.to, smooth((t - s.t0) / len));
  }
  /** A thing that is put on or taken off: the old one shrinks away, then the new one grows. */
  worn(key, kind, t, still) {
    let s = this[key];
    if (!s || still) s = this[key] = { kind, was: kind, t0: -100 };
    if (s.kind !== kind) { Object.assign(s, { was: s.kind, kind, t0: t }); this.busyTill = Math.max(this.busyTill, t + 0.6); }
    const d = t - s.t0;
    return d < 0.14 ? { kind: s.was, k: 1 - smooth(d / 0.14) } : { kind: s.kind, k: outBack((d - 0.14) / 0.36, 1.6) };
  }
  set(state, t, reduced) {
    if (state === this.state) return;
    if (!reduced) {
      const now = this.pose(t), p = {};
      for (const k of [...BACK_KEYS, ...SMOOTH_KEYS]) p[k] = now[k];
      this.from = { p, eye: now.eye, square: now.square, almond: now.almond, mouth: this.mouthNow || this.from.mouth };
    }
    this.prev = this.state; this.state = state; this.to = targetOf(state, this.detail);
    this.t0 = t; this.len = changeLength(baseOf(this.prev), baseOf(state));
    if (baseOf(state) === "done") this.doneT0 = t;
    this.fresh(t);
    const b = EXPRESSIONS[state].blink;
    this.blink.next = b ? t + within(this.rand(), [0.5, 1.8]) : Infinity;
    this.busyTill = Math.max(this.busyTill, t + Math.max(this.len, 1.75) + 0.05);
  }
  /** Go to a state; a reaction that plays holds it back, except asking and what stops the bot. */
  show(state, t, reduced) {
    this.want = state;
    if (this.reactTill && t < this.reactTill && !["asking", "n.offline", "n.loading"].includes(state)) return;
    this.reactTill = 0; this.set(state, t, reduced);
  }
  /** Something of its went well or wrong: a few seconds of done or error over its state, never over asking. */
  react(kind, t, reduced) {
    if ((this.want || this.state) === "asking" || this.state === "n.offline") return false;
    this.want = this.want || this.state; this.set("n." + kind, t, reduced); this.reactTill = t + REACTIONS[kind]; return true;
  }
  /** The reaction is over: back to what the bot is in. */
  settle(t, reduced) { if (this.reactTill && t >= this.reactTill) { this.reactTill = 0; this.set(this.want, t, reduced); return true; } return false; }
  /** The same state from its start again. */
  again(t) { const s = this.state; this.state = s === "n.rest" ? "n.doze" : "n.rest"; const p = this.to; this.set(s, t, true); this.from = p; this.prev = s; }
  /** It heard you: a small nod over whatever face it has. */
  hear(t) { this.heard = t; this.busyTill = Math.max(this.busyTill, t + ACTS.mmhm.len + 0.5); }
  /** Whether a frame is due at t. Nothing is drawn otherwise: this is what the window pays. */
  due(t) {
    const e = EXPRESSIONS[this.state], d = this.act ? (t - this.act.t0) * this.act.speed : 0;
    if (e.alive || t < this.busyTill || t >= this.blink.next || t - this.blink.start < 0.62 || this.load) return true;
    if (e.acts) return t >= this.actAt || (this.act && this.act.def.moves.some(([a, b]) => d >= a && d <= b + 0.12)) || !!(this.spring && this.spring.on);
    return this.glances() ? t >= this.glanceAt || t - this.gaze.t0 < GLANCE + 0.05 : false;
  }
  glances() { return ["awake", "thinking", "busy", "asking"].includes(this.state); }
  /** Back on the screen after a while off it: its events start again from now, not all at once. */
  wake(t) {
    const e = EXPRESSIONS[this.state];
    if (e.acts && t > this.actAt) this.actAt = t + within(this.rand(), [0.2, e.every[1]]);
    if (e.blink && t > this.blink.next) this.blink.next = t + within(this.rand(), [0.3, 3]);
    if (t > this.glanceAt) this.glanceAt = t + within(this.rand(), [0.5, 6]);
    this.busyTill = Math.max(this.busyTill, t + 0.05);
  }
  /** What moves over the resting look at t: today's glance, or the proposal's act. */
  idle(t) {
    const out = {}, e = EXPRESSIONS[this.state], r = this.rand; this.mouthAct = {};
    const add = (k, v) => { out[k] = (out[k] || 0) + v; };
    const play = (D, d, S, T, how) => {
      if (D.gaze && D.gaze.length) {
        const look = (d) => {
          let g = [0, 0], h = [0, 0];
          for (const [at, x, y] of D.gaze) if (d >= at) {
            const to = D.aside ? [x * T.aside[0] * S, y * T.aside[1] + (x ? D.jy || 0 : 0)] : [x * S * lerp(1, T.size, 0.5), y];
            const k = outBack((d - at) / TIMING.saccade.duration, TIMING.saccade.s), q = T.into((d - at - how.follow) / FOLLOW_ACT);
            g = [lerp(g[0], to[0], k), lerp(g[1], to[1], k)]; h = [lerp(h[0], to[0], q), lerp(h[1], to[1], q)];
          }
          return [g, h];
        };
        const [g, h] = look(d), [slow] = how.lag ? look(d - how.lag) : [g];
        add("gx", g[0]); add("gy", g[1]); add(how.late < 0 ? "lagL" : "lagR", (slow[0] - g[0]) * 1.6); add("yaw", h[0] * 0.45); add("pitch", h[1] * 0.25); add("roll", h[0] * (D.aside ? 6 : 2));
      }
      const put = (key, v) => { if (MOUTH_KEYS.includes(key)) this.mouthAct[key] = (this.mouthAct[key] || 0) + v; else add(key, v * (key === "roll" ? S * T.size : key === "bob" || key === "pitch" || key === "hx" ? T.size : 1)); };
      for (const [key, at, rise, hold, fall, v] of D.env || []) {
        const u = d - at; if (u <= 0 || u >= rise + hold + fall) continue;
        put(key, v * (u < rise ? T.into(u / rise) : u < rise + hold ? 1 : 1 - T.out((u - rise - hold) / fall)));
      }
      for (const [key, at, len, hz, v] of D.osc || []) { const u = d - at; if (u > 0 && u < len) put(key, v * Math.sin(2 * Math.PI * hz * u) * (1 - u / len) ** 2 * smooth(u / 0.08)); }
    };
    if (e.alive) {
      // v8's "scan", number for number: the eyes stop along a line, four lines, over a small drift.
      const G = this.gaze, L = this.scan, S = this.seed;
      out.roll = 0.8 * fbm(t * 0.35, S + 1); out.gx = 0.05 * fbm(t * 0.5, S + 2); out.gy = 0.04 * fbm(t * 0.5, S + 3);
      const eyes = () => { const k = outBack((t - G.t0) / TIMING.saccade.duration, TIMING.saccade.s); return [0, 1].map((i) => lerp(G.from[i], G.to[i], k)); };
      const head = () => { const k = smooth((t - G.t0 - TIMING.headFollow.delay) / TIMING.headFollow.duration); return [0, 1].map((i) => lerp(G.hfrom[i], G.to[i], k)); };
      if (t >= L.at) {
        L.stop++; if (L.stop > L.stops) { L.stop = 0; L.line = (L.line + 1) % 4; L.stops = 3 + Math.floor(r() * 3); }
        L.at = t + (L.stop === 0 ? 0.36 : within(r(), [0.22, 0.45]));
        const hf = head(), g = eyes(); Object.assign(G, { hfrom: hf, from: g, to: [-0.6 + 1.2 * (L.stop / L.stops), -0.15 + 0.12 * L.line], t0: t });
      }
      const [x, y] = eyes(), [hx] = head(); add("gx", x); add("gy", y); out.yaw = hx * 0.2;
      const A = MOUTHS.busy.anim, k = bump((t - G.t0) / A.tick); this.mouthAct = { mOpen: A.open * k, mWide: -A.narrow * k };
    } else if (e.acts) {
      let T = this.temper();
      if (e.mood) { const m = restless(MINUTES(t - this.since)); T = { ...T, every: T.every * m.every, size: T.size * m.size }; }
      if (t >= this.actAt) {
        let name = e.tires ? impatient(this, t) : drawAct(this, T.acts || e.acts);
        if (this.opening) { name = this.opening; this.opening = null; }
        const def = playAct(this, name, e.score || {}), speed = T.speed * within(r(), [0.82, 1.22]);
        // The eyes, one a hair before the other, then the head, each time with other delays.
        this.act = { def, t0: t, speed, sign: def.mirror && r() < 0.5 ? -1 : 1, follow: within(r(), [0.04, 0.16]), lag: within(r(), [0.012, 0.05]), late: r() < 0.5 ? -1 : 1 };
        this.actAt = t + def.len / speed + (e.tires && isTired(t - this.since) ? within(r(), [8, 18]) : pause(r, e.every) * T.every);
      }

      const A = this.act;
      if (A && (t - A.t0) * A.speed < A.def.len) play(A.def, (t - A.t0) * A.speed, A.sign, T, A);
    } else if (this.glances()) {
      const G = this.gaze, eyes = () => { const k = outBack((t - G.t0) / TIMING.saccade.duration, TIMING.saccade.s); return [0, 1].map((i) => lerp(G.from[i], G.to[i], k)); };
      const head = () => { const k = smooth((t - G.t0 - TIMING.headFollow.delay) / TIMING.headFollow.duration); return [0, 1].map((i) => lerp(G.hfrom[i], G.to[i], k)); };
      if (t >= this.glanceAt) { const h = head(), g = eyes(); Object.assign(G, { hfrom: h, from: g, to: [within(r(), [-0.45, 0.45]), within(r(), [-0.3, 0.25])], t0: t }); this.glanceAt = t + within(r(), [3, 8]); }
      const [x, y] = eyes(), [hx, hy] = head();
      add("gx", x); add("gy", y); add("yaw", hx * 0.45); add("pitch", hy * 0.25); add("roll", hx * 5);
    }
    if (t - this.heard < ACTS.mmhm.len) play(ACTS.mmhm, t - this.heard, 1, NOD, { follow: 0.08, lag: 0 });
    return out;
  }
  pose(t, still) {
    const P = this.posture(t, still); this.mouthPose = P.slice(POSE_KEYS.length);
    if (still) { this.mouthAct = {}; const q = { ...this.to.p, eye: this.to.eye, square: this.to.square, almond: this.to.almond, kO: 1, kS: 1 }; POSE_KEYS.forEach((k, i) => { q[k] += P[i]; }); return q; }
    const e = EXPRESSIONS[this.state], x = (t - this.t0) / this.len, kS = smooth(x);
    const kB = e.calm ? kS : inOutBack(x, TIMING.ease.pose.c), kO = e.calm ? kS : outBack(x, TIMING.ease.shape.s);
    const life = this.idle(t), entry = entryBeat(baseOf(this.prev), baseOf(this.state), t - this.t0), q = { kO, kS }, N = this.entry;
    // The hop of done and the shake of error are never quite the same either. Asking's start is v8's.
    if (N) for (const k of ["bob", "hx", "roll"]) if (entry[k]) entry[k] *= N.size * (k === "bob" ? 1 : N.side);
    for (const k of BACK_KEYS) q[k] = lerp(this.from.p[k], this.to.p[k], kB) + (life[k] || 0) * kS + (entry[k] || 0);
    for (const k of SMOOTH_KEYS) q[k] = lerp(this.from.p[k], this.to.p[k], kS) + (life[k] || 0) * kS;
    POSE_KEYS.forEach((k, i) => { if (P[i]) q[k] += P[i] * (BACK_KEYS.includes(k) ? kB : kS); });
    for (const k of ["eye", "square", "almond"]) q[k] = mixShape(this.from[k], this.to[k], kO);
    return q;
  }
  blinkAt(t) {
    const B = this.blink, T = TIMING.blink, e = EXPRESSIONS[this.state];
    if (e.blink && t >= B.next) { B.start = t; this.blinkLag = e.acts ? within(this.rand(), [0, 0.035]) : 0; this.blinkSide = this.rand() < 0.5 ? -1 : 1; B.double = this.rand() < e.blink[1]; B.next = t + lerp(e.blink[0][0], e.blink[0][1], this.rand() ** T.intervalBias) * (e.acts ? this.temper().blink : 1) * (e.tires && isTired(t - this.since) ? 3 : 1); }
    const one = (d) => d < 0 ? 0 : d < T.close ? inCubic(d / T.close) : d < T.close + T.hold ? 1 : d < T.close + T.hold + T.open ? 1 - outCubic((d - T.close - T.hold) / T.open) : 0;
    const at = (d) => Math.max(one(d), B.double ? one(d - (T.close + T.hold + T.open + T.doubleGap)) : 0), d = t - B.start;
    return [at(d), at(d - this.blinkLag)];
  }
  /** The expression's mouth at t: v8's, its entry, and the act's changes. No motion of its own between events. */
  mouthAt(t, still, gx, blink, load) {
    const M = MOUTHS[this.state], A = M.anim, det = this.detail, d = still ? 100 : t - this.t0, [pw, pc, pt, px, po, pr] = this.mouthPose, A0 = this.mouthAct;
    const C = { ...A0, mWide: (A0.mWide || 0) + pw, mCurve: (A0.mCurve || 0) + pc, mDx: (A0.mDx || 0) + px, mOpen: (A0.mOpen || 0) + po, mRound: (A0.mRound || 0) + pr };
    const m = baseOf(this.state) === "done" ? settleMouth(M, still ? -1 : d, t, false, 0) : { ...MOUTH_BASE, ...M.shape };
    let dx = 0, dy = 0, sc = 1;
    if (A.kind === "purse" || A.kind === "mutter") dx = A.follow * gx;
    if (A.kind === "pop") sc = lerp(A.from, 1, outBack(d / A.duration, A.s));
    if (A.kind === "wobble" && d < TIMING.shake.duration) { m.wave += A.shake * (1 - d / TIMING.shake.duration) ** 2 * smooth(d / TIMING.shake.easeIn); m.phase = 2 * Math.PI * d / TIMING.shake.duration; }
    if (A.kind === "clench") { const F = TIMING.fume, o = smooth((d - F.trembleFrom) / F.trembleIn) * (1 - smooth((d - F.trembleTo + F.trembleOut) / F.trembleOut)); m.wave += A.jitter * o; m.phase = o > 0 ? 2 * Math.PI * A.jitterHz * (d - F.trembleFrom) * o : 0; }
    if (A.kind === "ride" && load) { const w = TIMING.loading.wave, ph = 2 * Math.PI * (t / w.period - A.lag); dy = load * A.bob * w.amplitude * Math.sin(ph); m.top *= 1 - load * A.open * Math.sin(ph); m.bottom = m.top; }
    const round = clamp(C.mRound || 0);
    m.w = lerp(m.w * (1 + (C.mWide || 0)), 0.6, round); m.top = lerp(m.top, 0.5, round) + (C.mOpen || 0); m.bottom = lerp(m.bottom, 0.5, round) + (C.mOpen || 0);
    m.tilt = (m.tilt + pt) * (1 - round); m.curve = (m.curve + (C.mCurve || 0)) * (1 - round); m.phase += C.mPhase || 0; m.wave *= det.mouthWave;
    dx += C.mDx || 0; dy += (C.mDy || 0) + TIMING.mouth.blinkNudge * blink;
    const z = det.mouth;
    return { pts: mouthOutline(m).map(([x, y]) => [(x * sc + dx) * z, (y * sc * (1 - TIMING.mouth.blinkSquash * blink) + dy) * z]), alpha: M.alpha, weight: M.weight * Math.min(1, sc) };
  }
  /** What the head wears trails its moves: a spring behind the head's tilt and hop. It is on only until it settles. */
  trail(t, u, v, still) {
    let s = this.spring;
    if (!s || still || t - s.t > 0.25) s = this.spring = { t, a: u, va: 0, b: v, vb: 0, on: false };
    const n = Math.min(30, Math.round((t - s.t) * 120)), h = 1 / 120;
    if (n) { for (let i = 0; i < n; i++) { s.va += (230 * this.loose * (u - s.a) - 12 * s.va) * h; s.a += s.va * h; s.vb += (300 * (v - s.b) - 13 * s.vb) * h; s.b += s.vb * h; } s.t = t; }
    s.on = Math.abs(u - s.a) + Math.abs(s.va) * 0.05 > 0.12 || Math.abs(v - s.b) + Math.abs(s.vb) * 0.05 > 0.02;
    return s.on ? [clamp(s.a - u, -20, 20), clamp(v - s.b, -1.2, 1.6)] : [0, 0];
  }

  /** The face at t as a list of shapes, back to front: { slot, pts, fill, stroke, sw, op } or a glint { slot, c, r, op }. */
  build(t, still = false) {
    const b = this.bot(), q = this.pose(t, still), d = this.detail, name = b.head, h = HEADS[name];
    const hd = this.tween("head", name, [h.pts, h.eyesY, h.spread, h.mouthY, h.base], t, still);
    const H = { pts: hd[0], eyesY: hd[1], spread: hd[2], mouthY: hd[3], base: hd[4] };
    const rgb = this.tween("colour", b.colour, hex(b.colour), t, still), on = this.tween("mouth", b.mouth, b.mouth ? 1 : 0, t, still);
    const [ew, eh, gap, ey, odd, cut, cutSlope, square, almond, gloss, lash, iris] = this.tween("eyes", b.eyes, EYE_KINDS[b.eyes].v, t, still);
    const E = EXPRESSIONS[this.state], perk = this.tween("perk", this.state, E.perk || 0, t, still, 0.5), lit = this.tween("lit", this.state === "asking" && b.lights ? 1 : 0, this.state === "asking" && b.lights ? 1 : 0, t, still, 0.3), hang = cut ? cut * this.tween("hang", baseOf(this.state), (EYE_KINDS[b.eyes].lifts || LID_LIFTS)[baseOf(this.state)] ?? (this.state.startsWith("n.news") ? LID_LIFTS.news : 1), t, still, 0.4) : 0;
    const top = this.worn("topWorn", b.top, t, still), mark = this.worn("markWorn", b.mark, t, still);
    // Square or almond: the same expression over another outline.
    const formed = (round, sq, al) => square > 0.001 || almond > 0.001 ? round.map(([x, y], i) => [x + square * (sq[i][0] - x) + almond * (al[i][0] - x), y + square * (sq[i][1] - y) + almond * (al[i][1] - y)]) : round;
    q.eye = formed(q.eye, q.square, q.almond);
    // Tired: the whole face sinks and stays down, the lids half closed.
    const tired = !still && !!E.tires && isTired(t - this.since), low = this.tween("tired", tired, tired ? 1 : 0, t, still, 1.4);
    if (low > 1e-4) { q.bob += 1.3 * low; q.sy -= 0.06 * low; q.sx += 0.02 * low; q.roll += 3 * low; q.pitch += 0.3 * low; q.lid += 0.38 * low; }
    const dk = this.tween("doneFace", this.state, baseOf(this.state) === "done" ? 1 : 0, t, still);
    let sq = q.squint;
    if (dk > 1e-4) { const f = doneFace(DONE_MOUTHS.settled, t - this.doneT0, still); q.pitch += dk * f.pitch; q.bob += dk * f.bob; q.sy += dk * f.sy; sq += dk * f.squint; }
    if (sq > 1e-4) { const S = DONE_SQUINT; q.eye = q.eye.map(([x, y]) => [x, y - Math.min(1, sq) * Math.max(0, y - (S.y + S.curve * x * x))]); }
    const [blink, late] = still ? [0, 0] : this.blinkAt(t), lidOf = (side) => clamp(q.lid + (side === this.blinkSide ? late : blink) + (side > 0 ? q.wink : 0)), load = clamp(q.load); this.load = !still && load > 0.001;
    const yaw = clamp(q.yaw * d.gain, -1, 1), pitch = clamp(q.pitch * d.gain, -1, 1), roll = q.roll * d.gain, gx = clamp(q.gx, -1, 1), gy = clamp(q.gy, -1, 1);
    const yawR = yaw * 0.5, A = 0.55, spread = H.spread * gap * d.spread, reach = spread / Math.sin(A), eyesY = H.eyesY - TIMING.mouth.eyesUp * on + ey;
    const grey = clamp(q.grey), tone = (c) => `rgb(${mixRgb(c, NEUTRAL, grey).map(Math.round).join(",")})`;
    const list = [], meta = {};

    // Where an eye sits when it looks straight: what is worn is put there, and does not follow the gaze.
    const at = (side) => ({ x: 16 + Math.sin(side * A + yawR) * reach, y: eyesY + pitch * 1.6, q: Math.max(0.3, Math.cos(side * A + yawR) / Math.cos(A)) });
    const goal = this.mouthAt(t, still, gx, blink, load), from = this.from.mouth;
    const mo = still ? goal : { pts: mixShape(from.pts, goal.pts, q.kO), alpha: lerp(from.alpha, goal.alpha, q.kS), weight: lerp(from.weight, goal.weight, q.kS) };
    this.mouthNow = mo;
    const grow = lerp(TIMING.mouth.growFrom, 1, on), mx = 16 + Math.sin(yawR) * H.spread * 1.15 + gx * 0.6, my = H.mouthY + pitch * 2.2;
    // The mouth is known before what sits round it: a moustache, a beard, a collar follow it as it is drawn, not where it would rest.
    const mpts = mo.pts.map(([x, y]) => [mx + x * grow * Math.max(0.6, Math.cos(yawR)), my + y * grow]), M = mouthBox(mpts, Math.max(0.1, mo.weight * grow) * d.weight / 2);
    const [lean, lift] = top.kind === "none" ? [0, 0] : this.trail(t, roll + yaw * 16 + q.hx * 5, q.bob - (q.sy - 1) * 12, still);
    const T = topShapes(top.kind, H, rgb, eyesY, { lean, lift, perk, k: top.k, lit: b.lights ? lit : null, cap: q.cap, turn: yawR, pitch, at, mouthY: H.mouthY + pitch * 2.2 });
    T.back.forEach((s, i) => list.push({ slot: "back" + i, ...s, fill: tone(s.fill) }));
    list.push({ slot: "head", pts: H.pts, fill: tone(rgb) });
    markShapes(mark.kind, H, rgb, { at, eyeR: 3.5 * d.eye * Math.max(ew, eh * 0.95), mouthY: H.mouthY + pitch * 2.2, k: mark.k, px: this.px, turn: yawR, M })
      .forEach((s, i) => list.push({ slot: "mark" + i, ...s, fill: tone(s.fill), stroke: s.stroke && tone(s.stroke) }));
    T.front.forEach((s, i) => list.push({ slot: "front" + i, ...s, fill: tone(s.fill) }));

    const wave = TIMING.loading.wave, eyeW = lerp(q.weight, 1.7, Math.max(lidOf(-1), lidOf(1))) * d.weight, eyes = {};
    for (const side of [-1, 1]) {
      const lid = lidOf(side), p = at(side), size = (1 + odd * side) * (1 + q.grow), bobbing = load ? load * wave.amplitude * Math.sin(2 * Math.PI * (t / wave.period - (side > 0 ? wave.rightLag : 0))) : 0;
      const cx = p.x + gx * 1.6 + (side < 0 ? q.lagL : q.lagR), cy = p.y + gy * 1.3 + q.drop + bobbing + (side < 0 ? q.eyL : q.eyR);
      // A lid that lifts: this eye goes towards the open one.
      const up = clamp(side < 0 ? q.opL : q.opR), hung = Math.min(0.62, hang + (side < 0 ? q.cutL : q.cutR)) * (1 - 0.8 * up);
      let shape = up > 0.001 ? mixShape(q.eye, formed(eyesFor(d).round, formsFor(d, "square").round, formsFor(d, "almond").round), up) : q.eye;
      // A lid that hangs takes its share of what the expression leaves open: at work he is still at work.
      if (hung > 0.001) { const y = shape.map((v) => v[1]), a = Math.min(...y), line = a + hung * (Math.max(...y) - a); shape = shape.map(([x, y]) => [x, Math.max(y, line + cutSlope * (EYE_KINDS[b.eyes].lifts ? Math.min(1, hung / 0.25) : 1) * x)]); }
      let s = shape.map(([x, y]) => [x * side * ew * size * d.eye, y * eh * size * d.eye]);
      const ys = s.map((v) => v[1]), lo = Math.min(...ys), hi = Math.max(...ys), mid = lo + 0.62 * (hi - lo);
      s = s.map(([x, y]) => [cx + x * p.q, cy + mid + (y - mid) * (1 - lid)]);
      const xs = q.eye.map((v) => v[0]), rx = 0.5 * (Math.max(...xs) - Math.min(...xs)) * ew * size * d.eye;
      // Nor over the top of a low head, when an eye hops.
      const sink = Math.max(0, topAt(H.pts, clamp(cx, 8, 24)) + 0.5 + eyeW / 2 - Math.min(...s.map((v) => v[1])));
      if (sink) s = s.map(([x, y]) => [x, y + sink]);
      if (mark.kind === "brows" || this.markWorn.was === "brows") eyes["brow" + side] = { pts: shape, cx, cy: cy + sink, q: p.q, k: size * d.eye, lid };
      eyes[side] = s; meta[side] = { cx, cy: cy + sink + mid * lid, rx: rx * p.q, ry: rx * 1.03 * eh / ew * (1 - lid) };
    }
    // Whatever the head, the eyes and the gaze, the eyes stay inside the outline: both slide back by what would leave it.
    let over = 0;
    for (const side of [-1, 1]) for (const [x, y] of eyes[side]) { const o = Math.abs(x - 16) - (halfAt(H.pts, y) - eyeW / 2 - 0.3); if (o > Math.abs(over)) over = Math.sign(x - 16) * o; }
    for (const side of [-1, 1]) {
      eyes[side] = eyes[side].map(([x, y]) => [x - over, y]); meta[side].cx -= over;
      const E1 = eyes[side], small = this.px <= 22;
      if (mark.kind === "brows") {
        // A band over the upper lid, whatever the lid does: it slopes with it, and sinks a little in a blink.
        const w = eyes["brow" + side], line = [2, 4, 6, 8, 10].map((i) => { const [x, y] = w.pts[i], X = w.cx + x * side * ew * w.k * w.q * 1.12 - over; return [X, Math.max(topAt(H.pts, X) + 1.6, w.cy + y * eh * w.k * 0.92 - 2 + 1.1 * w.lid)]; }), th = (small ? 0.95 : 0.8) * mark.k;
        list.push({ slot: "brow" + side, pts: [...line.map(([x, y], i) => [x, y - th * (i % 4 ? 1 : 0.6)]), ...line.map(([x, y], i) => [x, y + th * (i % 4 ? 1 : 0.6)]).reverse()], fill: tone(mixRgb(rgb, INK, 0.72)) });
      }
      if (lash > 0.01) for (const [i, u, v] of [[9, 0.5, -0.87], [11, 0.88, -0.48]]) {
        const [x, y] = E1[i], L = lash * (small ? 3.5 : 3.1), w = small ? 1 : 0.8, dx = u * side;
        list.push({ slot: `lash${side}${i}`, pts: [[x - dx * 0.8 + v * w, y - v * 0.8 - dx * w], [x + dx * L, y + v * L], [x + dx * L, y + v * L], [x - dx * 0.8 - v * w, y - v * 0.8 + dx * w]], fill: EYE_INK });
      }
      list.push({ slot: "eye" + side, pts: E1, fill: EYE_INK, stroke: EYE_INK, sw: Math.max(0.1, lerp(q.weight, 1.7, lidOf(side)) * d.weight) });
      if (iris > 0.01) {
        // The eye's own outline again, smaller: the lids cut the iris as they cut the eye.
        const xs = E1.map((p) => p[0]), ys = E1.map((p) => p[1]), X = (Math.min(...xs) + Math.max(...xs)) / 2 + gx * 0.35, Y = (Math.min(...ys) + Math.max(...ys)) / 2 + gy * 0.3, at = (k) => E1.map(([x, y]) => [X + (x - X) * k, Y + (y - Y) * k]);
        list.push({ slot: "iris" + side, pts: at(0.84 * iris), fill: tone(irisOf(rgb)) }, { slot: "pupil" + side, pts: at(0.5 * iris), fill: EYE_INK });
      }
    }
    if (on * mo.alpha > 0.001) list.push({ slot: "mouth", pts: mpts, fill: EYE_INK, stroke: EYE_INK, sw: Math.max(0.1, mo.weight * grow) * d.weight, op: clamp(on * mo.alpha) });
    if (d.glint) for (const side of [-1, 1]) {
      const e = meta[side], G = GLINT, amount = clamp(q.glint), size = lerp(G.dimSize, 1, amount) * Math.max(1, q.glint) * d.glint, open = (1 - lidOf(side)) ** G.lidPower;
      const show = G.opacity * amount * clamp(open * 3), r = Math.max(0, e.rx * G.radius * size * open * (1 + 0.38 * gloss)), poly = curveOf(eyes[side]);
      for (const [i, pt, k, o] of [[1, G.at, 1, 1], [2, G.second.at, G.second.radius, d.glint2 ? G.second.opacity : 0.85 * gloss]]) {
        if (!o) continue;
        const g = fitGlint(poly, [e.cx + e.rx * (pt[0] - gx * G.follow), e.cy + e.ry * (pt[1] - gy * G.follow)], r * k, e.rx);
        list.push({ slot: `glint${side}${i}`, c: g.c, r: g.r, op: show * o * g.fade });
      }
    }
    return { x: q.hx + yaw * 0.9, y: q.bob + pitch * 0.6, roll, base: H.base, sx: q.sx, sy: q.sy, alpha: clamp(q.alpha), list };
  }
}

// The three whole looks. A bot is offered none of them, nor what they alone wear (`own`).
const MASCOTS = {
  deckhand: { bot: { head: "hand", colour: "#f0883e", eyes: "round", top: "deckhand", mark: "jersey", temper: "deckhand", mouth: true } },
  seadog: { bot: { head: "dog", colour: "#e5534b", eyes: "horizon", top: "seadog", mark: "seabeard", temper: "seadog", mouth: true } },
  dandy: { bot: { head: "fine", colour: "#39c5bb", eyes: "horizon", top: "dandy", mark: "silk", temper: "dandy", mouth: true } },
};
