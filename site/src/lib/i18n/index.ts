import { site } from '../config.ts';
import { de } from './de/index.ts';
import { en } from './en/index.ts';
import { es } from './es/index.ts';
import { fr } from './fr/index.ts';
import { hi } from './hi/index.ts';
import { id } from './id/index.ts';
import { ja } from './ja/index.ts';
import { ko } from './ko/index.ts';
import { ptBr } from './pt-br/index.ts';
import { ru } from './ru/index.ts';
import { zhCn } from './zh-cn/index.ts';
import type { Dictionary } from './types.ts';

/** URL segment of each language; English lives at the root. */
export const locales = [
	'en',
	'pt-br',
	'es',
	'zh-cn',
	'hi',
	'fr',
	'de',
	'ja',
	'ru',
	'id',
	'ko'
] as const;
export type Locale = (typeof locales)[number];
export const defaultLocale: Locale = 'en';

const dictionaries: Record<Locale, Dictionary> = {
	en: en,
	'pt-br': ptBr,
	es: es,
	'zh-cn': zhCn,
	hi: hi,
	fr: fr,
	de: de,
	ja: ja,
	ru: ru,
	id: id,
	ko: ko
};

export function isLocale(value: string | undefined): value is Locale {
	return locales.some((locale) => locale === value);
}

/** The route parameter is absent for English and the language code otherwise. */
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

/** Path of the page as Markdown, for agents. */
export function markdownPath(locale: Locale): string {
	return locale === defaultLocale ? '/index.md' : `/${locale}/index.md`;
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
