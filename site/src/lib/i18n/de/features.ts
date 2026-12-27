import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in German. */
export const features: Dictionary['features'] = {
	eyebrow: 'SSH + ASSH',
	title: 'SSH bleibt. Dazu kommt, was ihm immer fehlte.',
	pause: 'Pause',
	play: 'Abspielen',
	rows: [
		{
			name: 'Sessions und Server',
			items: [
				{
					motif: 'cycle',
					title: 'Sessions, die überleben',
					text: 'SSH bricht mit dem WLAN ab. ASSH hält die Shell am Laufen und holt den Tab zurück.'
				},
				{
					motif: 'install',
					title: 'Nichts einzurichten',
					text: 'Installiert sich per SSH selbst auf dem Server. Kein tmux, kein root.'
				},
				{
					motif: 'tabs',
					title: 'Alle Server in Tabs',
					text: 'Ein Fenster, nummerierte Tabs: Ctrl+B und eine Zahl.'
				},
				{
					motif: 'gauge',
					title: 'Serverlast live',
					text: 'CPU, Speicher und Festplatte von Linux-Servern, live in der Fußzeile.'
				},
				{
					motif: 'language',
					title: 'Englisch und Portugiesisch',
					text: 'Mit l umschalten; die Wahl bleibt gespeichert.'
				}
			]
		},
		{
			name: 'Dateien und Ports',
			items: [
				{
					motif: 'upload',
					title: 'Dateien einfügen',
					text: 'Datei kopieren, Ctrl+B p drücken: sie landet auf dem Server, der Pfad steht schon da.'
				},
				{
					motif: 'image',
					title: 'Screenshots einfügen',
					text: 'Bilder aus der Zwischenablage gehen als PNG hoch.'
				},
				{
					motif: 'progress',
					title: 'Fortschritt im Blick',
					text: 'Ein Balken zeigt, wie viel der Server schon empfangen hat.'
				},
				{
					motif: 'folder',
					title: 'Durchsuchen und laden',
					text: 'Ctrl+B g geht durch die Ordner des Servers und speichert die Datei.'
				},
				{
					motif: 'port',
					title: 'Ports mit einer Taste',
					text: 't drücken, Port eingeben; ist er belegt, geht es zum nächsten.'
				},
				{
					motif: 'terminal',
					title: 'Dein Terminal, unverändert',
					text: 'Farben, Maus, Links und Bilder gehen direkt durch.'
				}
			]
		},
		{
			name: 'Sicher ab Werk',
			items: [
				{
					motif: 'vault',
					title: 'Verschlüsselter Tresor',
					text: 'Tabs und Geheimnisse, versiegelt mit XChaCha20-Poly1305 und Argon2id.'
				},
				{
					motif: 'shield',
					title: 'Post-Quantum',
					text: 'Schlüsseltausch von OpenSSH 9+ und ein Tresor nur mit symmetrischen Schlüsseln.'
				},
				{
					motif: 'lock',
					title: 'Sperrt sich selbst',
					text: 'Nach fünf Minuten Leerlauf. Sessions laufen weiter.'
				},
				{
					motif: 'cloud',
					title: 'Verschlüsselte Backups',
					text: 'Auf deinem Rechner versiegelt, bevor sie zu Cloudflare R2 gehen.'
				},
				{
					motif: 'socket',
					title: 'Keine offenen Ports',
					text: 'Der Agent lauscht auf einem privaten Socket, als dein Benutzer.'
				}
			]
		}
	]
};
