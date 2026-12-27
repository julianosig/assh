import { site } from '../config.ts';
import { en } from './en/index.ts';
import { ptBr } from './pt-br/index.ts';
import type { Dictionary } from './types.ts';

/** URL segment of each language; English lives at the root. */
export const locales = ['en', 'pt-br'] as const;
export type Locale = (typeof locales)[number];
export const defaultLocale: Locale = 'en';

const dictionaries: Record<Locale, Dictionary> = { en, 'pt-br': ptBr };

export function isLocale(value: string | undefined): value is Locale {
	return locales.some((locale) => locale === value);
}

/** The route parameter is absent for English and `pt-br` otherwise. */
export function localeFrom(param: string | undefined): Locale {
	return isLocale(param) ? param : defaultLocale;
}

export function dictionary(locale: Locale): Dictionary {
	return dictionaries[locale];
}

/** Path of the home page in a language, without a trailing slash. */
export function homePath(locale: Locale): string {
	return locale === defaultLocale ? '/' : `/${locale}`;
}

/** The language a request path belongs to, for `<html lang>`. */
export function localeOfPath(pathname: string): Locale {
	const first = pathname.split('/')[1];
	return isLocale(first) ? first : defaultLocale;
}

/** Absolute address of the home page in a language, for canonical links. */
export function pageUrl(locale: Locale): string {
	return `${site.url}${homePath(locale)}`;
}
