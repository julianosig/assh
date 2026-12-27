import type { Dictionary } from '../types.ts';

export const en: Dictionary = {
	htmlLang: 'en',
	ogLocale: 'en_US',
	languageName: 'English',
	meta: {
		title: 'assh: ssh, evolved',
		description:
			'The ssh you already use, evolved: sessions that survive dropped connections, files pasted straight to the server and ports with one key. Runs on your OpenSSH and ~/.ssh/config. No root on servers.'
	},
	nav: {
		skip: 'Skip to content',
		home: 'assh home',
		primary: 'Primary',
		features: 'Features',
		install: 'Install',
		docs: 'Docs',
		language: 'Language'
	},
	hero: {
		before: 'ssh,',
		accent: 'evolved.',
		summary:
			'Same OpenSSH, same ~/.ssh/config. Now your sessions survive drops, files paste straight to the server and ports open with one key.',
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
		eyebrow: 'ssh vs assh',
		title: 'Everything you already do, minus the pain',
		before: 'ssh',
		after: 'assh',
		items: [
			{
				icon: 'unplug',
				title: 'Sessions that survive',
				before: 'Wi-Fi drops and the shell dies with it.',
				after: 'The shell keeps running; the tab comes back.'
			},
			{
				icon: 'server',
				title: 'Nothing to set up',
				before: 'tmux or screen on every server, by hand.',
				after: 'An agent goes over SSH by itself. No root.'
			},
			{
				icon: 'window',
				title: 'One window, every server',
				before: 'A terminal window per server.',
				after: 'Numbered tabs: Ctrl+B and the number.'
			},
			{
				icon: 'paste',
				title: 'Paste files and images',
				before: 'scp in another tab just to send a screenshot.',
				after: 'Ctrl+B p uploads it and types the path.'
			},
			{
				icon: 'download',
				title: 'Browse and download',
				before: 'scp back, guessing the remote path.',
				after: "Ctrl+B g browses the server's folders."
			},
			{
				icon: 'network',
				title: 'Ports with one key',
				before: 'ssh -L 5432:localhost:5432 from memory.',
				after: 'Press t, type the port. Taken? The next free one.'
			}
		]
	},
	security: {
		eyebrow: 'Safe by default',
		title: 'Your secrets stay sealed',
		items: [
			{ icon: 'vault', title: 'Encrypted vault', text: 'XChaCha20-Poly1305 with an Argon2id key.' },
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
