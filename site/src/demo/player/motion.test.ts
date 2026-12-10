import { describe, expect, it } from 'vitest';
import { director } from './director';
import {
  cameraTransform,
  contain,
  framingAt,
  pointerAt,
  RIPPLE_MS,
  travelTime,
  type Box,
  type Locate,
} from './motion';

const size = { width: 1440, height: 900 };
const boxes: Record<string, Box> = {
  left: { x: 100, y: 100, width: 100, height: 40 },
  right: { x: 1200, y: 700, width: 120, height: 40 },
  corner: { x: 1300, y: 820, width: 140, height: 80 },
};
const locate: Locate = (name) => boxes[name];
const rest = { x: 700, y: 450 };

function film() {
  const d = director({}, { seed: 5 });
  d.wait(100)
    .cursor('left', { click: true })
    .cursor('right', { click: true, duration: 1200 })
    .wait(200);
  d.camera('corner', { duration: 800 }).wait(1500).camera(null, { duration: 800 }).wait(1000);
  return d.compile();
}

describe('pointer', () => {
  const timeline = film();
  const [first, second] = timeline.cursor.moves;

  it('waits where it rests, then lands inside its target', () => {
    expect(pointerAt(timeline.cursor, 50, locate, rest).point).toEqual(rest);
    const landed = pointerAt(timeline.cursor, first!.end, locate, rest).point;
    const box = boxes.left!;
    expect(landed.x).toBeGreaterThan(box.x);
    expect(landed.x).toBeLessThan(box.x + box.width);
    expect(landed.y).toBeGreaterThan(box.y);
    expect(landed.y).toBeLessThan(box.y + box.height);
  });

  it('depends on the instant alone, and never jumps', () => {
    let previous = pointerAt(timeline.cursor, 0, locate, rest).point;
    for (let t = 0; t <= timeline.duration; t += 4) {
      const at = pointerAt(timeline.cursor, t, locate, rest);
      expect(pointerAt(timeline.cursor, t, locate, rest)).toEqual(at);
      expect(Math.hypot(at.point.x - previous.x, at.point.y - previous.y)).toBeLessThan(40);
      previous = at.point;
    }
  });

  it('bends its way rather than going straight', () => {
    const move = second!;
    const from = pointerAt(timeline.cursor, move.start, locate, rest).point;
    const to = pointerAt(timeline.cursor, move.end, locate, rest).point;
    const middle = pointerAt(
      timeline.cursor,
      move.start + travelTime(Math.hypot(to.x - from.x, to.y - from.y), move.end - move.start) / 2,
      locate,
      rest,
    ).point;
    const cross = (to.x - from.x) * (middle.y - from.y) - (to.y - from.y) * (middle.x - from.x);
    const off = Math.abs(cross) / Math.hypot(to.x - from.x, to.y - from.y);
    expect(off).toBeGreaterThan(10);
  });

  it('takes longer for a longer way, but settles before its slot ends', () => {
    expect(travelTime(1000, 900)).toBeGreaterThan(travelTime(100, 900));
    expect(travelTime(5000, 900)).toBeLessThanOrEqual(760);
  });

  it('shows the click pressed, then its ring spreading', () => {
    const click = timeline.cursor.clicks[0]!;
    expect(pointerAt(timeline.cursor, click - 1, locate, rest).pressed).toBe(false);
    expect(pointerAt(timeline.cursor, click + 10, locate, rest)).toMatchObject({ pressed: true });
    expect(pointerAt(timeline.cursor, click + RIPPLE_MS / 2, locate, rest).ripple).toBeCloseTo(0.5);
    expect(pointerAt(timeline.cursor, click + RIPPLE_MS + 1, locate, rest).ripple).toBeNull();
  });

  it('holds still when its target is not on screen', () => {
    const at = pointerAt(timeline.cursor, first!.end, () => undefined, rest);
    expect(at.point).toEqual(rest);
  });
});

describe('camera', () => {
  const timeline = film();
  const [push, back] = timeline.camera;

  it('frames the whole scene before and after', () => {
    expect(framingAt(timeline.camera, 0, locate, size)).toEqual({ x: 720, y: 450, zoom: 1 });
    expect(cameraTransform(framingAt(timeline.camera, timeline.duration, locate, size), size)).toBe(
      'none',
    );
  });

  it('pushes in, but never past the scene’s edge', () => {
    for (let t = push!.t; t < back!.t + back!.duration; t += 16) {
      const framing = framingAt(timeline.camera, t, locate, size);
      expect(framing.zoom).toBeGreaterThanOrEqual(1);
      const half = {
        width: size.width / (2 * framing.zoom),
        height: size.height / (2 * framing.zoom),
      };
      expect(framing.x - half.width).toBeGreaterThanOrEqual(-1e-6);
      expect(framing.x + half.width).toBeLessThanOrEqual(size.width + 1e-6);
      expect(framing.y - half.height).toBeGreaterThanOrEqual(-1e-6);
      expect(framing.y + half.height).toBeLessThanOrEqual(size.height + 1e-6);
    }
    const held = framingAt(timeline.camera, push!.t + push!.duration + 10, locate, size);
    expect(held.zoom).toBeGreaterThan(2);
  });

  it('moves without a jump, and the same at the same instant', () => {
    let previous = framingAt(timeline.camera, 0, locate, size);
    for (let t = 0; t <= timeline.duration; t += 8) {
      const framing = framingAt(timeline.camera, t, locate, size);
      expect(framingAt(timeline.camera, t, locate, size)).toEqual(framing);
      expect(Math.abs(framing.zoom - previous.zoom)).toBeLessThan(0.1);
      expect(Math.hypot(framing.x - previous.x, framing.y - previous.y)).toBeLessThan(40);
      previous = framing;
    }
  });

  it('keeps a framing inside the scene', () => {
    expect(contain({ x: 0, y: 0, zoom: 2 }, size)).toEqual({ x: 360, y: 225, zoom: 2 });
    expect(contain({ x: 2000, y: 2000, zoom: 0.5 }, size)).toEqual({ x: 720, y: 450, zoom: 1 });
  });
});
