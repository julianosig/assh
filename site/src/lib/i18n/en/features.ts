import type { Dictionary } from '../types.ts';

/** The moving rows of feature cards, in English. */
export const features: Dictionary['features'] = {
	eyebrow: 'SSH + ASSH',
	title: 'Keep SSH. Add what it never had.',
	pause: 'Pause',
	play: 'Play',
	rows: [
		{
			name: 'Sessions and servers',
			items: [
				{
					motif: 'cycle',
					title: 'Sessions that survive',
					text: 'SSH drops with the Wi-Fi. ASSH keeps the shell running and brings the tab back.'
				},
				{
					motif: 'install',
					title: 'Nothing to set up',
					text: 'It installs itself on the server over SSH. No tmux, no root.'
				},
				{
					motif: 'tabs',
					title: 'Every server in tabs',
					text: 'One window, numbered tabs: Ctrl+B and a number.'
				},
				{
					motif: 'gauge',
					title: 'Live server load',
					text: 'CPU, memory and disk of Linux servers, live in the footer.'
				},
				{
					motif: 'language',
					title: 'English and Portuguese',
					text: 'Press l to switch; the choice is kept.'
				}
			]
		},
		{
			name: 'Files and ports',
			items: [
				{
					motif: 'upload',
					title: 'Paste files',
					text: 'Copy a file, press Ctrl+B p: it lands on the server, path typed.'
				},
				{
					motif: 'image',
					title: 'Paste screenshots',
					text: 'Images on the clipboard go up as PNG.'
				},
				{
					motif: 'progress',
					title: 'Watch it arrive',
					text: 'A bar shows how much the server has received.'
				},
				{
					motif: 'folder',
					title: 'Browse and download',
					text: "Ctrl+B g walks the server's folders and saves the file."
				},
				{
					motif: 'port',
					title: 'Ports with one key',
					text: 'Press t and type the port; a busy one moves to the next.'
				},
				{
					motif: 'terminal',
					title: 'Your terminal, untouched',
					text: 'Colors, mouse, links and images pass straight through.'
				}
			]
		},
		{
			name: 'Safe by default',
			items: [
				{
					motif: 'vault',
					title: 'Encrypted vault',
					text: 'Tabs and secrets sealed with XChaCha20-Poly1305 and Argon2id.'
				},
				{
					motif: 'shield',
					title: 'Post-quantum',
					text: 'OpenSSH 9+ key exchange, and a vault with symmetric keys only.'
				},
				{
					motif: 'lock',
					title: 'Locks itself',
					text: 'After five idle minutes. Sessions keep running.'
				},
				{
					motif: 'cloud',
					title: 'Encrypted backups',
					text: 'Sealed on your machine before Cloudflare R2.'
				},
				{
					motif: 'socket',
					title: 'No open ports',
					text: 'The agent listens on a private socket, as your user.'
				}
			]
		}
	]
};
