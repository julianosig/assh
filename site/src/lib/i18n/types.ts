import type { Platform } from '../install.ts';
import type { Motif } from './motifs.ts';

export interface Card {
	motif: Motif;
	title: string;
	text: string;
}

export interface FeatureSection {
	id: 'servers' | 'keyboard' | 'security';
	eyebrow: string;
	title: string;
	lead: string;
	cards: Card[];
}

export interface Badge {
	strong: string;
	rest: string;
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
	hero: { before: string; words: string[]; badges: Badge[]; summary: string };
	install: {
		heading: string;
		targets: string;
		tabs: Record<Platform, string>;
		notes: Record<Platform, string>;
		copy: string;
		copied: string;
		failed: string;
	};
	requirements: {
		client: string;
		server: string;
		clientItems: string[];
		serverItems: string[];
		builtWith: string;
	};
	sections: FeatureSection[];
	footer: {
		product: string;
		developers: string;
		project: string;
		language: string;
		labels: Record<FooterLink | FooterExtra, string>;
		rights: string;
	};
}
