import { describe, expect, it } from 'vitest';
import { dictionary, homePath, localeFrom, localeOfPath, locales, pageUrl } from './index.ts';
import { motifs } from './motifs.ts';

/** Every key path and array length, so languages cannot drift apart. */
function shape(value: unknown, path = ''): string[] {
	if (Array.isArray(value)) {
		return [`${path}[${value.length}]`, ...value.flatMap((item, i) => shape(item, `${path}.${i}`))];
	}
	if (value && typeof value === 'object') {
		return Object.entries(value).flatMap(([key, item]) => shape(item, `${path}.${key}`));
	}
	return [path];
}

describe('dictionaries', () => {
	const [first, ...others] = locales.map(dictionary);

	it('share one shape', () => {
		for (const other of others) expect(shape(other)).toEqual(shape(first));
	});

	it('have no empty text', () => {
		for (const locale of locales) {
			const text = JSON.stringify(dictionary(locale));
			expect(text).not.toMatch(/:""/);
		}
	});

	it('only use known motifs and keep section ids in step', () => {
		for (const locale of locales) {
			const sections = dictionary(locale).sections;
			expect(sections.map((s) => s.id)).toEqual(first?.sections.map((s) => s.id));
			for (const card of sections.flatMap((s) => s.cards)) expect(motifs).toContain(card.motif);
		}
	});
});

describe('locale paths', () => {
	it('serves English at the root', () => {
		expect(homePath('en')).toBe('/');
		expect(pageUrl('en')).toBe('https://assh.space/');
		expect(pageUrl('pt-br')).toBe('https://assh.space/pt-br');
	});

	it('falls back to English for anything else', () => {
		expect(localeFrom(undefined)).toBe('en');
		expect(localeFrom('fr')).toBe('en');
		expect(localeFrom('pt-br')).toBe('pt-br');
	});

	it('finds the language of a request path', () => {
		expect(localeOfPath('/pt-br')).toBe('pt-br');
		expect(localeOfPath('/')).toBe('en');
		expect(localeOfPath('/sitemap.xml')).toBe('en');
	});
});
