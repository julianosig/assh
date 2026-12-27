import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const de: Dictionary = {
	htmlLang: 'de',
	ogLocale: 'de_DE',
	languageName: 'Deutsch',
	meta: {
		title: 'ASSH: der SSH-Workspace, der noch fehlte',
		description:
			'Baut auf deinem SSH auf, statt es zu ersetzen: Sessions, die Verbindungsabbrüche überstehen, Dateien, die du direkt auf den Server einfügst, und Ports mit einer Taste. Dieselben Schlüssel, dieselbe ~/.ssh/config. Kein root auf den Servern.'
	},
	nav: {
		skip: 'Zum Inhalt springen',
		home: 'ASSH-Startseite',
		primary: 'Hauptnavigation',
		features: 'Funktionen',
		install: 'Installieren',
		docs: 'Doku',
		language: 'Sprache'
	},
	hero: {
		before: 'Der',
		accent: 'SSH-Workspace',
		lead: 'der noch fehlte:',
		words: ['sicher.', 'persistent.', 'Post-Quantum.', 'Open Source.', 'kostenlos.'],
		summary:
			'Baut auf deinem SSH auf, statt es zu ersetzen. Dieselben Schlüssel, dieselbe ~/.ssh/config. Dazu: Sessions, die überleben, Dateien per Einfügen und Ports mit einer Taste.',
		badges: [
			{ icon: 'license', strong: 'Open Source', rest: 'MIT' },
			{ icon: 'terminal', strong: 'Dein OpenSSH', rest: '~/.ssh/config' },
			{ icon: 'no-root', strong: 'Kein root', rest: 'auf Servern' }
		]
	},
	install: {
		heading: 'Installieren',
		caption: 'macOS (Apple Silicon) und Linux x86_64 · installiert nach ~/.local/bin, ohne sudo',
		source: 'Quellcode auf GitHub',
		copy: 'Kopieren',
		copied: 'Kopiert',
		failed: 'Kopieren fehlgeschlagen'
	},
	features,
	footer: {
		product: 'Produkt',
		developers: 'Entwickler',
		project: 'Projekt',
		language: 'Sprache',
		labels: {
			features: 'Funktionen',
			install: 'Installieren',
			docs: 'Dokumentation',
			releases: 'Releases',
			changelog: 'Changelog',
			repo: 'GitHub',
			license: 'MIT-Lizenz',
			issues: 'Issues'
		}
	}
};
