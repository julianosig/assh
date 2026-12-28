import { installCommand, links, site } from '../config.ts';
import { dictionary, locales, markdownPath, pageUrl, type Locale } from '../i18n/index.ts';

/**
 * What the page says, as data: the one source for its Markdown version and
 * for the tools agents call on it, so neither can drift from the page.
 */
export function facts(locale: Locale) {
	const t = dictionary(locale);
	return {
		name: site.name,
		title: t.meta.title,
		summary: t.hero.summary,
		install: { command: installCommand, systems: t.install.caption },
		features: t.features.rows.map((row) => ({
			group: row.name,
			items: row.items.map(({ title, text }) => ({ title, text }))
		})),
		links: {
			guide: links.readme,
			releases: links.releases,
			source: links.repo,
			changelog: links.changelog,
			issues: links.issues,
			license: links.license
		},
		languages: locales.map((other) => ({
			language: dictionary(other).languageName,
			page: pageUrl(other),
			markdown: `${site.url}${markdownPath(other)}`
		}))
	};
}

export type Facts = ReturnType<typeof facts>;
