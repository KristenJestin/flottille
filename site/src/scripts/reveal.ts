/**
 * Reveal on scroll: each `[data-reveal]` starts hidden (see `global.css`) and flips to
 * `in` the first time it enters the view. Under reduced motion everything shows at once.
 */
const targets = document.querySelectorAll<HTMLElement>('[data-reveal]');
const show = (element: HTMLElement) => {
  element.dataset.reveal = 'in';
};

if (matchMedia('(prefers-reduced-motion: reduce)').matches) {
  for (const target of targets) show(target);
} else {
  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        show(entry.target as HTMLElement);
        observer.unobserve(entry.target);
      }
    },
    { rootMargin: '0px 0px -10% 0px' },
  );
  for (const target of targets) observer.observe(target);
}
