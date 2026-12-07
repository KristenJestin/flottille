/** The page's languages: English at the root, French under `/fr/`. */

export const locales = ['en', 'fr'] as const;
export type Locale = (typeof locales)[number];

export const defaultLocale: Locale = 'en';

/** The home page of a locale. */
export const homePath = (locale: Locale) => (locale === defaultLocale ? '/' : `/${locale}/`);

/**
 * A link of the bar or the footer, from any page: a section of the home page (`#install`) is
 * reached from its home (`/#install`, `/fr/#install`), so that it works on the 404 page too.
 */
export const homeLink = (locale: Locale, href: string) =>
  href.startsWith('#') ? `${homePath(locale)}${href}` : href;

/** The page's other language (there are two). */
export const otherLocale = (locale: Locale): Locale => (locale === 'en' ? 'fr' : 'en');

/** The `og:locale` form of a locale. */
export const ogLocale: Record<Locale, string> = { en: 'en_US', fr: 'fr_FR' };
