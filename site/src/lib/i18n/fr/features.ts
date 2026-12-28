import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in French: each one a pain it removes. */
export const features: Dictionary['features'] = {
	eyebrow: 'Ce que ça résout',
	title: 'Gardez SSH. Ajoutez ce qui lui a toujours manqué.',
	pause: 'Pause',
	play: 'Lecture',
	rows: [
		{
			name: 'Quand la connexion tombe',
			items: [
				{
					motif: 'cycle',
					title: 'Le Wi-Fi tombe. Le travail continue.',
					text: "Shells et agents continuent de tourner sur le serveur. L'onglet revient là où il était."
				},
				{
					motif: 'tabs',
					title: 'Un onglet par agent',
					text: 'Tous les serveurs et tous les agents dans une seule fenêtre. Ctrl+B et un numéro.'
				},
				{
					motif: 'gauge',
					title: 'Voyez ce qui pèse sur le serveur',
					text: 'CPU, mémoire et disque en direct dans la barre du bas.'
				},
				{
					motif: 'install',
					title: 'Rien à configurer',
					text: "Sans tmux, sans root. ASSH s'installe tout seul via SSH."
				},
				{
					motif: 'terminal',
					title: 'Votre terminal, intact',
					text: 'Couleurs, souris, liens et images passent tels quels.'
				}
			]
		},
		{
			name: 'Fichiers et ports',
			items: [
				{
					motif: 'image',
					title: 'Montrez une capture à votre agent',
					text: 'Copiez-la, appuyez sur Ctrl+B p. Le chemin arrive dans le prompt.'
				},
				{
					motif: 'upload',
					title: 'Collez des fichiers, oubliez scp',
					text: 'Les fichiers copiés partent sur le serveur, chemin déjà saisi.'
				},
				{
					motif: 'folder',
					title: 'Récupérez vos fichiers',
					text: 'Ctrl+B g : parcourez le serveur et téléchargez.'
				},
				{
					motif: 'port',
					title: 'Ouvrez ce que votre agent a lancé',
					text: "Appuyez sur t, tapez le port : il s'ouvre sur votre ordinateur."
				}
			]
		},
		{
			name: 'Sûr par défaut',
			items: [
				{
					motif: 'vault',
					title: 'Vos clés dans un coffre',
					text: 'Onglets et secrets scellés par votre mot de passe.'
				},
				{
					motif: 'shield',
					title: 'Post-quantique',
					text: 'Le coffre et les sauvegardes utilisent un chiffrement résistant au quantique.'
				},
				{
					motif: 'lock',
					title: 'Se verrouille en votre absence',
					text: "Après cinq minutes d'inactivité. Vos agents continuent de tourner."
				},
				{
					motif: 'cloud',
					title: 'Portable perdu, rien de perdu',
					text: 'Sauvegardes chiffrées des clés et des onglets dans votre bucket R2.'
				},
				{
					motif: 'socket',
					title: 'Aucun port ouvert',
					text: 'Tourne sous votre utilisateur, sur un socket privé.'
				}
			]
		}
	]
};
