import type { IconName } from '../icons.ts';

export interface Badge {
	icon: IconName;
	strong: string;
	rest: string;
}

/** One everyday task: what ssh already gives, and what assh adds on top. */
export interface Comparison {
	icon: IconName;
	title: string;
	before: string;
	after: string;
}

export interface Point {
	icon: IconName;
	title: string;
	text: string;
}

export type FooterLink = 'features' | 'install' | 'docs' | 'releases' | 'changelog' | 'repo';
export type FooterExtra = 'license' | 'issues';

/** All text a visitor reads, for one language. */
export interface Dictionary {
	htmlLang: string;
	ogLocale: string;
	languageName: string;
	meta: { title: string; description: string };
	nav: {
		skip: string;
		home: string;
		primary: string;
		features: string;
		install: string;
		docs: string;
		language: string;
	};
	hero: {
		before: string;
		accent: string;
		/** The start of the second line, before the word that changes. */
		lead: string;
		words: string[];
		summary: string;
		badges: Badge[];
	};
	install: {
		heading: string;
		caption: string;
		source: string;
		copy: string;
		copied: string;
		failed: string;
	};
	compare: { eyebrow: string; title: string; before: string; after: string; items: Comparison[] };
	security: { eyebrow: string; title: string; items: Point[] };
	footer: {
		product: string;
		developers: string;
		project: string;
		language: string;
		labels: Record<FooterLink | FooterExtra, string>;
	};
}
