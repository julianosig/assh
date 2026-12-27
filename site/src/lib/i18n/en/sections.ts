import type { FeatureSection } from '../types.ts';

export const sections: FeatureSection[] = [
	{
		id: 'servers',
		eyebrow: 'On your servers',
		title: 'Nothing to install by hand',
		lead: 'A small agent in your home directory keeps the shells. No root, no service manager, no open port.',
		cards: [
			{
				motif: 'terminal',
				title: 'Shells that stay',
				text: 'Disconnect, close the laptop, quit assh: the shell keeps running and the tab reattaches by name.'
			},
			{
				motif: 'install',
				title: 'Installs itself',
				text: 'On first connect it sends a static agent to ~/.local/bin over SSH. No sudo, no manual deploy.'
			},
			{
				motif: 'cycle',
				title: 'Updates itself',
				text: 'When the agent is the same version but another build, it is checked by SHA-256 and swapped atomically.'
			},
			{
				motif: 'socket',
				title: 'No open ports',
				text: 'The agent talks through a private Unix socket with mode 0600 and never listens on TCP.'
			},
			{
				motif: 'image',
				title: 'Replay on return',
				text: 'Up to 16 MiB of output per session is replayed when you come back, graphics included.'
			},
			{
				motif: 'gauge',
				title: 'Live server load',
				text: 'CPU, memory and disk of the server in the footer, refreshed every two seconds.'
			}
		]
	},
	{
		id: 'keyboard',
		eyebrow: 'At your keyboard',
		title: 'Ctrl+B, then one key',
		lead: 'Everything you do often is one shortcut away, and the footer only lists keys that work right now.',
		cards: [
			{
				motif: 'tabs',
				title: 'Tabs like a browser',
				text: 'Every tab in a strip at the top. Ctrl+B and a number from 0 to 99 jumps straight to it.'
			},
			{
				motif: 'upload',
				title: 'Paste files and images',
				text: 'Ctrl+B p uploads what you copied and types the escaped remote path into the shell.'
			},
			{
				motif: 'progress',
				title: 'Uploads with progress',
				text: 'Big files show a progress box and reuse one shared SSH connection, with no new login.'
			},
			{
				motif: 'folder',
				title: 'Browse and download',
				text: "Ctrl+B g opens the server's folders where you are working. Enter saves the file locally."
			},
			{
				motif: 'port',
				title: 'Mirror a port',
				text: 'Press t and type the port. If it is taken on your computer, assh picks the next free one.'
			},
			{
				motif: 'language',
				title: 'English and Português',
				text: 'Press l in the dashboard to switch languages. Messages and help follow.'
			}
		]
	},
	{
		id: 'security',
		eyebrow: 'Safe by default',
		title: 'Sealed before it is saved',
		lead: 'Tabs, mirrors and credentials stay encrypted at rest and in your backups.',
		cards: [
			{
				motif: 'vault',
				title: 'Sealed vault',
				text: 'XChaCha20-Poly1305 under a key Argon2id derives from your password, with 128 MiB per try.'
			},
			{
				motif: 'lock',
				title: 'Locks itself',
				text: 'After five idle minutes the screen locks. Tunnels and sessions keep running behind it.'
			},
			{
				motif: 'cloud',
				title: 'Encrypted backups',
				text: 'Config, SSH config and keys are sealed on your machine before they reach Cloudflare R2.'
			},
			{
				motif: 'shield',
				title: 'Post-quantum first',
				text: 'Backups offer the hybrid X25519MLKEM768 exchange first and fall back to classical TLS 1.3.'
			},
			{
				motif: 'cycle',
				title: 'Undo a removal',
				text: 'A removal keeps the state before it. assh recover NUMBER adds back the tabs and mirrors now missing.'
			},
			{
				motif: 'socket',
				title: 'Secrets stay quiet',
				text: 'Passwords never go into arguments, environment variables, logs or error messages.'
			}
		]
	}
];
