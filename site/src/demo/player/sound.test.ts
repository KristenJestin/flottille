import { describe, expect, it } from 'vitest';
import { director } from './director';
import { CLICK, codeFor, KEYS, overflow, sliceOf, strike, typedKeys, VOICES } from './sound-sprite';
import { field } from './types';

describe('codeFor', () => {
  it('finds a character its key, an accent its letter', () => {
    expect(codeFor('a')).toBe('KeyA');
    expect(codeFor('Q')).toBe('KeyQ');
    expect(codeFor('é')).toBe('KeyE');
    expect(codeFor('7')).toBe('Digit7');
    expect(codeFor(' ')).toBe('Space');
    expect(codeFor('\n')).toBe('Enter');
    expect(codeFor('.')).toBe('Period');
    expect(codeFor('@')).toBeUndefined();
  });

  it('only names keys the sprite holds', () => {
    for (const char of "abcdefghijklmnopqrstuvwxyz0123456789 \n/.,-';") {
      expect(KEYS[codeFor(char)!]).toBeDefined();
    }
  });
});

describe('strike', () => {
  it('plays a key its own switch, a space and a backspace theirs', () => {
    expect(strike({ t: 10, id: 'key' }, 'g')?.code).toBe('KeyG');
    expect(strike({ t: 10, id: 'key' }, ' ')?.code).toBe('Space');
    expect(strike({ t: 10, id: 'backspace' })?.code).toBe('Backspace');
    expect(strike({ t: 10, id: 'enter' })?.code).toBe('Enter');
  });

  it('plays an unknown character on a letter drawn from the instant', () => {
    const codes = new Set([0, 1, 2, 3, 4, 5, 6, 7].map((t) => strike({ t, id: 'key' }, '@')?.code));
    expect(codes.size).toBeGreaterThan(1);
    for (const code of codes) expect(code).toMatch(/^Key[A-Z]$/);
    expect(strike({ t: 3, id: 'key' })).toEqual(strike({ t: 3, id: 'key' }));
  });

  it('plays a click on its own file, and nothing for a sound it lacks', () => {
    const click = strike({ t: 0, id: 'click' });
    expect(click?.code).toBe('Click');
    expect(sliceOf('Click')).toEqual({ bank: 'click', key: CLICK });
    expect(sliceOf('KeyA')).toEqual({ bank: 'keys', key: KEYS.KeyA });
    expect(strike({ t: 0, id: 'request' })).toBeNull();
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
      const hit = strike({ t, id: 'key' }, 'a')!;
      expect(hit.gain).toBeGreaterThan(0.45 * 0.9);
      expect(hit.gain).toBeLessThan(0.45 * 1.1);
      expect(Math.abs(hit.rate - 1)).toBeLessThan(0.02);
      expect(hit.delay).toBeLessThan(0.013);
      expect(hit.release).toBeGreaterThanOrEqual(0.04);
      expect(hit.release).toBeLessThan(0.071);
    }
  });
});

describe('typedKeys', () => {
  interface State {
    readonly text: string;
  }
  const text = field<State>(
    'text',
    (s) => s.text,
    (s, value) => ({ ...s, text: value }),
  );

  it('gives each key sound of a typing run the character it types', () => {
    const d = director<State>({ text: 'x' });
    d.type(text, 'ab c', { typos: false }).wait(10);
    const timeline = d.compile();
    const keys = typedKeys(timeline);
    const typed = timeline.sounds
      .filter((each) => each.id === 'key')
      .map((each) => keys.get(each.t));
    expect(typed).toEqual(['a', 'b', ' ', 'c']);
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
