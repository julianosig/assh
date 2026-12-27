import type { IconName } from '../icons.ts';
import type { Motif } from './motifs.ts';

export interface Badge {
	icon: IconName;
	strong: string;
	rest: string;
}

/** A card in the moving rows: an illustration, a title and one sentence. */
export interface Feature {
	motif: Motif;
	title: string;
	text: string;
}

/** One moving row of cards; the name is read by screen readers only. */
export interface FeatureRow {
	name: string;
	items: Feature[];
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
	features: { eyebrow: string; title: string; pause: string; play: string; rows: FeatureRow[] };
	footer: {
		product: string;
		developers: string;
		project: string;
		language: string;
		labels: Record<FooterLink | FooterExtra, string>;
	};
}
