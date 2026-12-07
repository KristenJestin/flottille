/** Every `[data-theme-toggle]` button flips the theme and remembers the choice. */
import { themeKey } from './theme';

const root = document.documentElement;
for (const button of document.querySelectorAll<HTMLButtonElement>('[data-theme-toggle]')) {
  button.addEventListener('click', () => {
    const dark = root.classList.toggle('dark');
    try {
      localStorage.setItem(themeKey, dark ? 'dark' : 'light');
    } catch {
      // Storage refused (private mode, blocked site data): the choice lasts for this page.
    }
  });
}
