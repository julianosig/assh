import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in German: each one a pain it removes. */
export const features: Dictionary['features'] = {
	eyebrow: 'Was es löst',
	title: 'SSH bleibt. Dazu kommt, was ihm immer fehlte.',
	pause: 'Pause',
	play: 'Abspielen',
	rows: [
		{
			name: 'Wenn die Verbindung abbricht',
			items: [
				{
					motif: 'cycle',
					title: 'WLAN weg. Die Arbeit läuft weiter.',
					text: 'Shells und Agenten laufen auf dem Server weiter. Der Tab kommt zurück, wo er war.'
				},
				{
					motif: 'tabs',
					title: 'Ein Tab pro Agent',
					text: 'Alle Server und alle Agenten in einem Fenster. Ctrl+B und eine Zahl.'
				},
				{
					motif: 'gauge',
					title: 'Sieh, was den Server auslastet',
					text: 'CPU, Speicher und Festplatte live in der Fußzeile.'
				},
				{
					motif: 'install',
					title: 'Nichts einzurichten',
					text: 'Kein tmux, kein root. ASSH installiert sich selbst per SSH.'
				},
				{
					motif: 'terminal',
					title: 'Dein Terminal, unverändert',
					text: 'Farben, Maus, Links und Bilder gehen direkt durch.'
				}
			]
		},
		{
			name: 'Dateien und Ports',
			items: [
				{
					motif: 'image',
					title: 'Zeig deinem Agenten einen Screenshot',
					text: 'Kopieren, Ctrl+B p drücken. Der Pfad landet im Prompt.'
				},
				{
					motif: 'upload',
					title: 'Dateien einfügen statt scp',
					text: 'Kopierte Dateien landen auf dem Server, der Pfad steht schon da.'
				},
				{
					motif: 'folder',
					title: 'Dateien zurückholen',
					text: 'Ctrl+B g: den Server durchsuchen und herunterladen.'
				},
				{
					motif: 'port',
					title: 'Öffne, was dein Agent gestartet hat',
					text: 'Ctrl+B t drücken, Port eingeben: Er öffnet sich auf deinem Rechner.'
				}
			]
		},
		{
			name: 'Sicher ab Werk',
			items: [
				{
					motif: 'vault',
					title: 'Verschlüsselter Tresor',
					text: 'Tabs und Geheimnisse, versiegelt mit deinem Passwort.'
				},
				{
					motif: 'shield',
					title: 'Post-Quantum',
					text: 'Tresor und Backups nutzen quantensichere Verschlüsselung.'
				},
				{
					motif: 'lock',
					title: 'Sperrt, wenn du gehst',
					text: 'Nach fünf Minuten Leerlauf. Deine Agenten laufen weiter.'
				},
				{
					motif: 'cloud',
					title: 'Laptop weg, nichts verloren',
					text: 'Verschlüsselte Backups von Schlüsseln und Tabs in deinem R2-Bucket.'
				},
				{
					motif: 'socket',
					title: 'Keine offenen Ports',
					text: 'Läuft als dein Benutzer, auf einem privaten Socket.'
				}
			]
		}
	]
};
