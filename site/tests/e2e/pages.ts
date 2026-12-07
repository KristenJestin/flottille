/* The pages the screenshots and the accessibility checks look at: the home
   page in each language, and the 404 page in each (axe only: it says little
   that a capture would watch). */
export const pages = [
  { name: 'home-en', path: '/', screenshot: true },
  { name: 'home-fr', path: '/fr/', screenshot: true },
  { name: '404-en', path: '/404.html', screenshot: false },
  { name: '404-fr', path: '/fr/404.html', screenshot: false },
];

/* The site follows the system's theme until the reader picks one: each check
   runs under both. */
export const colorSchemes = ['light', 'dark'] as const;
