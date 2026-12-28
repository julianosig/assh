import type { IconName } from '../icons.ts';
import type { Motif } from './motifs.ts';

/** A space between the parts goes inside one of them, in languages that use spaces. */
export interface HeadlinePart {
	text: string;
	mark: boolean;
}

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
		language: string;
	};
	hero: {
		/** The headline in two parts, in reading order; the marked one is underlined. */
		headline: [HeadlinePart, HeadlinePart];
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
