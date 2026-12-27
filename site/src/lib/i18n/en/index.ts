import type { Dictionary } from '../types.ts';

export const en: Dictionary = {
	htmlLang: 'en',
	ogLocale: 'en_US',
	languageName: 'English',
	meta: {
		title: 'ASSH: the missing SSH workspace',
		description:
			'Built on your SSH, not instead of it: sessions that survive dropped connections, files pasted straight to the server and ports with one key. Same keys, same ~/.ssh/config. No root on servers.'
	},
	nav: {
		skip: 'Skip to content',
		home: 'ASSH home',
		primary: 'Primary',
		features: 'Features',
		install: 'Install',
		docs: 'Docs',
		language: 'Language'
	},
	hero: {
		before: 'The missing',
		accent: 'SSH workspace',
		lead: "that's",
		words: ['secure.', 'persistent.', 'post-quantum.', 'open source.', 'free.'],
		summary:
			'Built on your SSH, not instead of it. Same keys, same ~/.ssh/config. Plus sessions that survive, files you paste and ports with one key.',
		badges: [
			{ icon: 'license', strong: 'Open source', rest: 'MIT' },
			{ icon: 'terminal', strong: 'Your OpenSSH', rest: '~/.ssh/config' },
			{ icon: 'no-root', strong: 'No root', rest: 'on servers' }
		]
	},
	install: {
		heading: 'Install',
		caption: 'macOS (Apple Silicon) and Linux x86_64 · installs to ~/.local/bin, no sudo',
		source: 'Source on GitHub',
		copy: 'Copy',
		copied: 'Copied',
		failed: 'Copy failed'
	},
	compare: {
		eyebrow: 'SSH + ASSH',
		title: 'Keep SSH. Add what it never had.',
		before: 'SSH',
		after: '+ ASSH',
		items: [
			{
				icon: 'unplug',
				title: 'Sessions that survive',
				before: 'Connects you to the server.',
				after: 'Keeps the session alive when the connection drops.'
			},
			{
				icon: 'server',
				title: 'Nothing to set up',
				before: 'Opens a shell on any server.',
				after: 'Makes it last, with no tmux and no root.'
			},
			{
				icon: 'window',
				title: 'One window, every server',
				before: 'One connection per terminal.',
				after: 'Every server in numbered tabs: Ctrl+B and a number.'
			},
			{
				icon: 'paste',
				title: 'Paste files and images',
				before: 'Carries what you type.',
				after: 'Carries what you copy too: Ctrl+B p uploads it.'
			},
			{
				icon: 'download',
				title: 'Browse and download',
				before: 'Runs commands on the server.',
				after: "Browses the server's folders: Ctrl+B g downloads."
			},
			{
				icon: 'network',
				title: 'Ports with one key',
				before: 'Forwards ports with -L.',
				after: 'Press t and type the port; it remembers.'
			}
		]
	},
	security: {
		eyebrow: 'Safe by default',
		title: 'Your secrets stay sealed',
		items: [
			{ icon: 'vault', title: 'Encrypted vault', text: 'XChaCha20-Poly1305 with an Argon2id key.' },
			{
				icon: 'quantum',
				title: 'Post-quantum',
				text: 'With OpenSSH 9+ on both ends, key exchange is post-quantum; the vault uses only 256-bit symmetric keys.'
			},
			{
				icon: 'timer',
				title: 'Locks itself',
				text: 'After five idle minutes; sessions keep running.'
			},
			{
				icon: 'backup',
				title: 'Encrypted backups',
				text: 'Sealed on your machine before Cloudflare R2.'
			}
		]
	},
	footer: {
		product: 'Product',
		developers: 'Developers',
		project: 'Project',
		language: 'Language',
		labels: {
			features: 'Features',
			install: 'Install',
			docs: 'Documentation',
			releases: 'Releases',
			changelog: 'Changelog',
			repo: 'GitHub',
			license: 'MIT license',
			issues: 'Issues'
		}
	}
};
