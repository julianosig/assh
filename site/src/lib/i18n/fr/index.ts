import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const fr: Dictionary = {
	htmlLang: 'fr',
	ogLocale: 'fr_FR',
	languageName: 'Français',
	meta: {
		title: 'ASSH : le workspace SSH qui manquait pour vous et vos agents',
		description:
			"Vos shells et vos agents continuent de tourner quand la connexion tombe. Un onglet par serveur, des captures d'écran collées sur le serveur, des ports ouverts en une touche. Construit sur votre SSH. Pas de root sur les serveurs."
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
		title: 'Le workspace SSH qui manquait',
		lead: 'pour ',
		emphasis: 'vous et vos agents.',
		summary:
			'Le Wi-Fi tombe, le portable se met en veille : vos shells et vos agents continuent de tourner sur le serveur. Construit sur votre SSH, pas à sa place.',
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
