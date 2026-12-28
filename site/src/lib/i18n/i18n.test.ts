import { describe, expect, it } from 'vitest';
import { dictionary, homePath, localeFrom, localeOfPath, locales, pageUrl } from './index.ts';
import { icons } from '../icons.ts';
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

	it('mark one headline part and space the two where the language does', () => {
		// Chinese and Japanese write without spaces; the hero adds none of its own.
		const unspaced = ['zh-cn', 'ja'];
		for (const locale of locales) {
			const [first, second] = dictionary(locale).hero.headline;
			expect(first.mark !== second.mark, locale).toBe(true);
			const spaced = first.text.endsWith(' ') || second.text.startsWith(' ');
			expect(spaced, locale).toBe(!unspaced.includes(locale));
		}
	});

	it('only use icons and illustrations that exist', () => {
		for (const locale of locales) {
			const t = dictionary(locale);
			for (const badge of t.hero.badges) expect(Object.keys(icons)).toContain(badge.icon);
			for (const row of t.features.rows) {
				for (const item of row.items) expect(motifs).toContain(item.motif);
			}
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
		expect(localeFrom('xx')).toBe('en');
		expect(localeFrom('pt-br')).toBe('pt-br');
	});

	it('finds the language of a request path', () => {
		expect(localeOfPath('/pt-br')).toBe('pt-br');
		expect(localeOfPath('/')).toBe('en');
		expect(localeOfPath('/sitemap.xml')).toBe('en');
	});
});
