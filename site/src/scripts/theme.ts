/**
 * Light or dark: the `dark` class on the root, remembered in local storage under
 * `themeKey`. The first choice is applied before paint by the inline script of
 * `Base.astro`, which reads the same key; `theme-toggle.ts` wires the buttons.
 */
export const themeKey = 'flottille-theme';
