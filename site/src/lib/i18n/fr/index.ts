import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const fr: Dictionary = {
	htmlLang: 'fr',
	ogLocale: 'fr_FR',
	languageName: 'Français',
	meta: {
		title: 'ASSH : le workspace SSH qui manquait',
		description:
			'Construit sur votre SSH, pas à sa place : des sessions qui survivent aux coupures, des fichiers collés directement sur le serveur et des ports en une touche. Mêmes clés, même ~/.ssh/config. Pas de root sur les serveurs.'
	},
	nav: {
		skip: 'Aller au contenu',
		home: 'Accueil ASSH',
		primary: 'Principal',
		features: 'Fonctionnalités',
		install: 'Installer',
		docs: 'Docs',
		language: 'Langue'
	},
	hero: {
		before: 'Le',
		accent: 'workspace SSH',
		lead: 'qui manquait :',
		words: ['sécurisé.', 'persistant.', 'post-quantique.', 'open source.', 'gratuit.'],
		summary:
			'Construit sur votre SSH, pas à sa place. Mêmes clés, même ~/.ssh/config. En plus : des sessions qui survivent, des fichiers à coller et des ports en une touche.',
		badges: [
			{ icon: 'license', strong: 'Open source', rest: 'MIT' },
			{ icon: 'terminal', strong: 'Votre OpenSSH', rest: '~/.ssh/config' },
			{ icon: 'no-root', strong: 'Sans root', rest: 'sur les serveurs' }
		]
	},
	install: {
		heading: 'Installer',
		caption: "macOS (Apple Silicon) et Linux x86_64 · s'installe dans ~/.local/bin, sans sudo",
		source: 'Code source sur GitHub',
		copy: 'Copier',
		copied: 'Copié',
		failed: 'Échec de la copie'
	},
	features,
	footer: {
		product: 'Produit',
		developers: 'Développeurs',
		project: 'Projet',
		language: 'Langue',
		labels: {
			features: 'Fonctionnalités',
			install: 'Installer',
			docs: 'Documentation',
			releases: 'Versions',
			changelog: 'Changelog',
			repo: 'GitHub',
			license: 'Licence MIT',
			issues: 'Tickets'
		}
	}
};
