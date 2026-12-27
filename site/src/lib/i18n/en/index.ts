import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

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
	features,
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
