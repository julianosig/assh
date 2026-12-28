import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const de: Dictionary = {
	htmlLang: 'de',
	ogLocale: 'de_DE',
	languageName: 'Deutsch',
	meta: {
		title: 'ASSH: der SSH-Workspace, der dir und deinen Agenten noch fehlte',
		description:
			'Deine Shells und Agenten laufen weiter, wenn die Verbindung abbricht. Ein Tab pro Server, Screenshots direkt auf den Server eingefügt, Ports mit einer Taste geöffnet. Baut auf deinem SSH auf. Kein root auf den Servern.'
	},
	nav: {
		skip: 'Zum Inhalt springen',
		home: 'ASSH-Startseite',
		language: 'Sprache'
	},
	hero: {
		title: 'Der SSH-Workspace, der noch fehlte',
		lead: 'für ',
		emphasis: 'dich und deine Agenten.',
		summary:
			'Ein Verbindungsabbruch killt deine Session und die Arbeit deines Agenten gleich mit. Damit ist Schluss. Mit ASSH laufen Shells und Agenten auf dem Server weiter, bis du zurück bist.',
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
