import type { Dictionary } from '../types.ts';
import { sections } from './sections.ts';

export const en: Dictionary = {
	htmlLang: 'en',
	ogLocale: 'en_US',
	languageName: 'English',
	meta: {
		title: 'assh: SSH terminals that survive a closed laptop',
		description:
			'An SSH workspace in one Rust binary: tabs that reattach, files pasted into the remote shell, ports mirrored with one key and a sealed vault. No root, no sudo, no tmux on the server.'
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
		before: 'SSH terminals that survive',
		words: ['a closed laptop', 'dropped Wi-Fi', 'a client restart', 'a new network'],
		badges: [
			{ strong: 'Open source', rest: 'MIT' },
			{ strong: 'No root', rest: 'no sudo, no tmux' },
			{ strong: 'Sealed vault', rest: 'XChaCha20 + Argon2id' }
		],
		summary:
			'assh keeps your shells running on the server, reattaches every tab when you come back, pastes files straight into the remote prompt and mirrors ports with one key. One binary is both the client and the agent it installs for you.'
	},
	install: {
		heading: 'Install',
		targets: 'macOS arm64 · Linux x86_64',
		tabs: { macos: 'macOS', linux: 'Linux', source: 'Source' },
		notes: {
			macos:
				'The macOS client carries a static Linux agent and installs it on your servers by itself.',
			linux: 'Static binary: runs on any distribution with OpenSSH. Hosts come from ~/.ssh/config.',
			source:
				'Needs Rust. To carry the Linux agent inside a macOS build, use scripts/package-macos.sh (Zig).'
		},
		copy: 'Copy',
		copied: 'Copied',
		failed: 'Copy failed'
	},
	requirements: {
		client: 'Client',
		server: 'Server',
		clientItems: ['macOS arm64', 'Linux x86_64', 'OpenSSH'],
		serverItems: ['Linux x86_64', 'SSH login', 'No root'],
		builtWith: 'Built with'
	},
	sections,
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
		},
		rights: 'Open source under the MIT license.'
	}
};
