/**
 * Where the pointer is and where the camera looks, at an instant.
 *
 * The script only names targets and regions; their boxes are measured in the
 * rendered window, in the scene's own coordinates (its design size, before any
 * scaling), and handed in as `locate`. Given the same layout, the result
 * depends on `t` alone: a seek lands exactly where playing would have.
 */
import { lastIndex } from './timeline';
import type { CursorMove, CursorTrack, Shot } from './types';

export interface Point {
  x: number;
  y: number;
}

export interface Box extends Point {
  width: number;
  height: number;
}

export interface Size {
  width: number;
  height: number;
}

/** A name's box in scene coordinates, or `undefined` when it is not on screen. */
export type Locate = (name: string) => Box | undefined;

export const clamp01 = (value: number): number => Math.min(1, Math.max(0, value));

export const easeOutCubic = (p: number): number => 1 - (1 - p) ** 3;

export const easeInOutCubic = (p: number): number =>
  p < 0.5 ? 4 * p ** 3 : 1 - (-2 * p + 2) ** 3 / 2;

/* ------------------------------------------------------------------ pointer */

/** How long a click looks pressed, and how long its ring spreads. */
export const PRESS_MS = 140;
export const RIPPLE_MS = 480;

/**
 * The time a hand takes to cross `distance` px, after Fitts: longer for a
 * longer way, but less than in proportion. It never takes the whole slot, so
 * the pointer settles before it clicks.
 */
export function travelTime(distance: number, slot: number): number {
  const fitts = 230 + 120 * Math.log2(1 + distance / 40);
  const room = Math.max(slot * 0.6, slot - 140);
  return Math.min(room, fitts);
}

function aimAt(move: CursorMove, locate: Locate): Point | undefined {
  const box = locate(move.target);
  if (!box) return undefined;
  return { x: box.x + box.width * move.aim.x, y: box.y + box.height * move.aim.y };
}

/** A point of the quadratic curve from `from` to `to`, bent sideways by `bend`. */
function along(from: Point, to: Point, bend: number, p: number): Point {
  const dx = to.x - from.x;
  const dy = to.y - from.y;
  const control = { x: (from.x + to.x) / 2 - dy * bend, y: (from.y + to.y) / 2 + dx * bend };
  const q = 1 - p;
  return {
    x: q * q * from.x + 2 * q * p * control.x + p * p * to.x,
    y: q * q * from.y + 2 * q * p * control.y + p * p * to.y,
  };
}

/** Where the moves up to `last` put the pointer at `t`: each leaves from where the one before was. */
function pointWith(
  moves: readonly CursorMove[],
  last: number,
  t: number,
  locate: Locate,
  rest: Point,
): Point {
  if (last < 0) return rest;
  const move = moves[last]!;
  const from = pointWith(moves, last - 1, move.start, locate, rest);
  const to = aimAt(move, locate);
  // A target that is not there holds the pointer still; the continuity check flags it.
  if (!to) return from;
  const distance = Math.hypot(to.x - from.x, to.y - from.y);
  const p = clamp01((t - move.start) / travelTime(distance, move.end - move.start));
  return along(from, to, move.bend, easeInOutCubic(p));
}

export interface PointerAt {
  point: Point;
  /** The button is down. */
  pressed: boolean;
  /** How far the last click's ring has spread, 0 to 1, or `null` once it is gone. */
  ripple: number | null;
}

/** The pointer at `t`; `rest` is where it waits before its first move. */
export function pointerAt(track: CursorTrack, t: number, locate: Locate, rest: Point): PointerAt {
  const { moves, clicks } = track;
  const last = lastIndex(moves.length, (index) => moves[index]!.start, t);
  const point = pointWith(moves, last, t, locate, rest);
  const click = clicks[lastIndex(clicks.length, (index) => clicks[index]!, t)];
  const age = click === undefined ? Infinity : t - click;
  return {
    point,
    pressed: age < PRESS_MS,
    ripple: age < RIPPLE_MS ? age / RIPPLE_MS : null,
  };
}

/* ------------------------------------------------------------------- camera */

/** Where the camera looks: the centre of the frame, in scene coordinates, and its zoom. */
export interface Framing {
  x: number;
  y: number;
  zoom: number;
}

export interface CameraLimits {
  /** The most a `fit` pushes in. */
  maxZoom: number;
  /** The room left around a fitted region, a share of the frame. */
  padding: number;
}

export const CAMERA_LIMITS: CameraLimits = { maxZoom: 2.4, padding: 0.08 };

const wide = (size: Size): Framing => ({ x: size.width / 2, y: size.height / 2, zoom: 1 });

/** Keeps the frame inside the scene: never an empty edge. */
export function contain(framing: Framing, size: Size): Framing {
  const zoom = Math.max(1, framing.zoom);
  const halfWidth = size.width / (2 * zoom);
  const halfHeight = size.height / (2 * zoom);
  return {
    x: Math.min(size.width - halfWidth, Math.max(halfWidth, framing.x)),
    y: Math.min(size.height - halfHeight, Math.max(halfHeight, framing.y)),
    zoom,
  };
}

function framingOf(shot: Shot, locate: Locate, size: Size, limits: CameraLimits): Framing {
  if (!shot.region) return wide(size);
  const box = locate(shot.region);
  if (!box) return wide(size);
  const room = 1 - 2 * limits.padding;
  const zoom =
    shot.zoom === 'fit'
      ? Math.min(
          limits.maxZoom,
          (size.width * room) / Math.max(1, box.width),
          (size.height * room) / Math.max(1, box.height),
        )
      : shot.zoom;
  return contain({ x: box.x + box.width / 2, y: box.y + box.height / 2, zoom }, size);
}

function framingWith(
  shots: readonly Shot[],
  last: number,
  t: number,
  locate: Locate,
  size: Size,
  limits: CameraLimits,
): Framing {
  if (last < 0) return wide(size);
  const shot = shots[last]!;
  const from = framingWith(shots, last - 1, shot.t, locate, size, limits);
  const to = framingOf(shot, locate, size, limits);
  const p = easeInOutCubic(clamp01(shot.duration > 0 ? (t - shot.t) / shot.duration : 1));
  // The zoom moves on a log scale, so pushing in and pulling out feel alike.
  return contain(
    {
      x: from.x + (to.x - from.x) * p,
      y: from.y + (to.y - from.y) * p,
      zoom: Math.exp(Math.log(from.zoom) + (Math.log(to.zoom) - Math.log(from.zoom)) * p),
    },
    size,
  );
}

export function framingAt(
  shots: readonly Shot[],
  t: number,
  locate: Locate,
  size: Size,
  limits: CameraLimits = CAMERA_LIMITS,
): Framing {
  const last = lastIndex(shots.length, (index) => shots[index]!.t, t);
  return framingWith(shots, last, t, locate, size, limits);
}

/** The CSS transform of a framing, applied with `transform-origin: 0 0`. */
export function cameraTransform(framing: Framing, size: Size): string {
  const { x, y, zoom } = framing;
  if (zoom === 1 && x === size.width / 2 && y === size.height / 2) return 'none';
  const tx = size.width / 2 - x * zoom;
  const ty = size.height / 2 - y * zoom;
  return `translate(${tx.toFixed(2)}px, ${ty.toFixed(2)}px) scale(${zoom.toFixed(4)})`;
}
