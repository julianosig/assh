import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in French. */
export const features: Dictionary['features'] = {
	eyebrow: 'SSH + ASSH',
	title: 'Gardez SSH. Ajoutez ce qui lui a toujours manqué.',
	pause: 'Pause',
	play: 'Lecture',
	rows: [
		{
			name: 'Sessions et serveurs',
			items: [
				{
					motif: 'cycle',
					title: 'Des sessions qui survivent',
					text: "SSH tombe avec le Wi-Fi. ASSH garde le shell actif et rouvre l'onglet."
				},
				{
					motif: 'install',
					title: 'Rien à configurer',
					text: "Il s'installe tout seul sur le serveur via SSH. Sans tmux, sans root."
				},
				{
					motif: 'tabs',
					title: 'Tous vos serveurs en onglets',
					text: 'Une fenêtre, des onglets numérotés : Ctrl+B et un numéro.'
				},
				{
					motif: 'gauge',
					title: 'Charge serveur en direct',
					text: 'CPU, mémoire et disque des serveurs Linux, en direct dans la barre du bas.'
				},
				{
					motif: 'language',
					title: 'Anglais et portugais',
					text: 'Appuyez sur l pour changer ; le choix est conservé.'
				}
			]
		},
		{
			name: 'Fichiers et ports',
			items: [
				{
					motif: 'upload',
					title: 'Collez des fichiers',
					text: 'Copiez un fichier, appuyez sur Ctrl+B p : il arrive sur le serveur, chemin déjà saisi.'
				},
				{
					motif: 'image',
					title: "Collez des captures d'écran",
					text: 'Les images du presse-papiers partent en PNG.'
				},
				{
					motif: 'progress',
					title: "Suivez l'envoi",
					text: 'Une barre montre ce que le serveur a déjà reçu.'
				},
				{
					motif: 'folder',
					title: 'Parcourez et téléchargez',
					text: 'Ctrl+B g parcourt les dossiers du serveur et enregistre le fichier.'
				},
				{
					motif: 'port',
					title: 'Des ports en une touche',
					text: "Appuyez sur t et tapez le port ; s'il est pris, on passe au suivant."
				},
				{
					motif: 'terminal',
					title: 'Votre terminal, intact',
					text: 'Couleurs, souris, liens et images passent tels quels.'
				}
			]
		},
		{
			name: 'Sûr par défaut',
			items: [
				{
					motif: 'vault',
					title: 'Coffre chiffré',
					text: 'Onglets et secrets scellés avec XChaCha20-Poly1305 et Argon2id.'
				},
				{
					motif: 'shield',
					title: 'Post-quantique',
					text: "Échange de clés d'OpenSSH 9+, et un coffre à clés symétriques uniquement."
				},
				{
					motif: 'lock',
					title: 'Se verrouille seul',
					text: "Après cinq minutes d'inactivité. Les sessions continuent."
				},
				{
					motif: 'cloud',
					title: 'Sauvegardes chiffrées',
					text: 'Scellées sur votre machine avant Cloudflare R2.'
				},
				{
					motif: 'socket',
					title: 'Aucun port ouvert',
					text: "L'agent écoute sur un socket privé, sous votre utilisateur."
				}
			]
		}
	]
};
