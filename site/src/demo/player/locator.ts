/**
 * Measures the boxes the script names, `data-cursor-target` and
 * `data-camera-region`, in the scene's own coordinates: its design size,
 * before the stage's scale and the camera's zoom.
 *
 * Offsets rather than client rects: they ignore every transform on the way, so
 * the stage's scale, the camera and an entrance still running (an item rising
 * 6 px) leave the measure alone. The scene's root must be positioned, so it
 * ends the `offsetParent` chain.
 *
 * Measures are kept until the state changes (`sync`), so a frame measures at
 * most once per name, and only after a change. A name no longer drawn keeps its
 * last box, so the pointer leaves from where it was.
 */
import type { Box, Locate } from './motion';

export class Locator {
  #root: HTMLElement | undefined;
  #boxes = new Map<string, Box>();
  #fresh = new Set<string>();
  #for: unknown = undefined;
  #warned = new Set<string>();

  /** The scene's root, as an attachment: `{@attach locator.attach}`. */
  attach = (root: HTMLElement): (() => void) => {
    this.#root = root;
    const fonts = document.fonts;
    const forget = () => this.#fresh.clear();
    fonts?.addEventListener('loadingdone', forget);
    return () => {
      fonts?.removeEventListener('loadingdone', forget);
      this.#root = undefined;
    };
  };

  /** Measures again once `key` (the state on screen) has changed. */
  sync(key: unknown): void {
    if (key === this.#for) return;
    this.#for = key;
    this.#fresh.clear();
  }

  locate: Locate = (name) => {
    if (this.#fresh.has(name)) return this.#boxes.get(name);
    const root = this.#root;
    if (!root) return this.#boxes.get(name);
    const escaped = CSS.escape(name);
    const element = root.querySelector<HTMLElement>(
      `[data-cursor-target="${escaped}"], [data-camera-region="${escaped}"]`,
    );
    const box = element ? measure(root, element) : undefined;
    this.#fresh.add(name);
    if (box) this.#boxes.set(name, box);
    else if (import.meta.env.DEV && !this.#warned.has(name) && !this.#boxes.has(name)) {
      this.#warned.add(name);
      console.warn(`demo: nothing named ${name} on screen`);
    }
    return this.#boxes.get(name);
  };
}

/** The box of `element` inside `root`, through the `offsetParent` chain, or `undefined` outside it. */
export function measure(root: HTMLElement, element: HTMLElement): Box | undefined {
  let x = 0;
  let y = 0;
  let node: HTMLElement | null = element;
  while (node && node !== root) {
    x += node.offsetLeft;
    y += node.offsetTop;
    const parent = node.offsetParent as HTMLElement | null;
    // What a scrolled container moved out of the way.
    for (
      let up: HTMLElement | null = node.parentElement;
      up && up !== root;
      up = up.parentElement
    ) {
      x -= up.scrollLeft;
      y -= up.scrollTop;
      if (up === parent) break;
    }
    node = parent;
  }
  if (node !== root) return undefined;
  return { x, y, width: element.offsetWidth, height: element.offsetHeight };
}
