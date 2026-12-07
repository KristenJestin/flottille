import { describe, expect, it } from 'vitest';
import { CLICK, overflow, strike, VOICES } from './sound-sprite';

describe('strike', () => {
  it('plays a click, and nothing for a key or any sound it lacks', () => {
    expect(strike({ t: 0, id: 'click' })).not.toBeNull();
    expect(strike({ t: 0, id: 'key' })).toBeNull();
    expect(strike({ t: 0, id: 'backspace' })).toBeNull();
    expect(strike({ t: 0, id: 'enter' })).toBeNull();
    expect(strike({ t: 0, id: 'request' })).toBeNull();
  });

  it('varies the same way for the same instant', () => {
    expect(strike({ t: 3, id: 'click' })).toEqual(strike({ t: 3, id: 'click' }));
  });

  it('releases a click as its recording does, inside its file', () => {
    for (let t = 0; t < 200; t += 7) {
      const hit = strike({ t, id: 'click' })!;
      expect(hit.release).toBeGreaterThanOrEqual(0.07);
      expect(hit.release).toBeLessThan(0.091);
    }
    // click.ogg lasts 220 ms.
    expect(CLICK.up[0] + CLICK.up[1]).toBeLessThanOrEqual(220);
    expect(CLICK.down[0] + CLICK.down[1]).toBeLessThanOrEqual(CLICK.up[0]);
  });

  it('varies a little, never much', () => {
    for (let t = 0; t < 200; t += 7) {
      const hit = strike({ t, id: 'click' })!;
      expect(hit.gain).toBeGreaterThan(0.3 * 0.9);
      expect(hit.gain).toBeLessThan(0.3 * 1.1);
      expect(Math.abs(hit.rate - 1)).toBeLessThan(0.02);
      expect(hit.delay).toBeLessThan(0.013);
    }
  });
});

describe('overflow', () => {
  it('cuts the oldest so that one more fits', () => {
    expect(overflow([1, 2, 3], 4)).toEqual([]);
    expect(overflow([1, 2, 3, 4], 4)).toEqual([1]);
    expect(overflow([1, 2, 3, 4, 5, 6], 4)).toEqual([1, 2, 3]);
    expect(overflow(Array.from({ length: VOICES - 1 }, (_, i) => i))).toEqual([]);
  });
});
