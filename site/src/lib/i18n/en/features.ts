import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in English: each one a pain it removes. */
export const features: Dictionary['features'] = {
	eyebrow: 'What it fixes',
	title: 'Keep SSH. Add what it never had.',
	pause: 'Pause',
	play: 'Play',
	rows: [
		{
			name: 'When the connection drops',
			items: [
				{
					motif: 'cycle',
					title: 'The Wi-Fi drops. Work goes on.',
					text: 'Shells and agents keep running on the server. The tab comes back where it was.'
				},
				{
					motif: 'tabs',
					title: 'One tab per agent',
					text: 'Every server and every agent in one window. Ctrl+B and a number.'
				},
				{
					motif: 'gauge',
					title: 'See what eats the server',
					text: 'Live CPU, memory and disk in the footer.'
				},
				{
					motif: 'install',
					title: 'Nothing to set up',
					text: 'No tmux, no root. ASSH installs itself over SSH.'
				},
				{
					motif: 'terminal',
					title: 'Your terminal, untouched',
					text: 'Colors, mouse, links and images pass straight through.'
				}
			]
		},
		{
			name: 'Files and ports',
			items: [
				{
					motif: 'image',
					title: 'Show your agent a screenshot',
					text: 'Copy it, press Ctrl+B p. The path lands in the prompt.'
				},
				{
					motif: 'upload',
					title: 'Paste files, skip scp',
					text: 'Copied files go to the server, paths typed for you.'
				},
				{
					motif: 'folder',
					title: 'Get files back',
					text: 'Ctrl+B g: browse the server and download.'
				},
				{
					motif: 'port',
					title: 'Open what your agent started',
					text: 'Press Ctrl+B t and the port: it opens on your computer.'
				}
			]
		},
		{
			name: 'Safe by default',
			items: [
				{
					motif: 'vault',
					title: 'Encrypted vault',
					text: 'Tabs and secrets sealed with your password.'
				},
				{
					motif: 'shield',
					title: 'Post-quantum',
					text: 'Vault and backups use quantum-resistant encryption.'
				},
				{
					motif: 'lock',
					title: 'Locks when you leave',
					text: 'After five idle minutes. Your agents keep running.'
				},
				{
					motif: 'cloud',
					title: 'Lost laptop, nothing lost',
					text: 'Encrypted backups of keys and tabs in your R2 bucket.'
				},
				{
					motif: 'socket',
					title: 'No open ports',
					text: 'Runs as your user, on a private socket.'
				}
			]
		}
	]
};
