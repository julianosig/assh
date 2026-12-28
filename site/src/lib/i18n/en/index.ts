import type { Dictionary } from '../types.ts';
import { features } from './features.ts';

export const en: Dictionary = {
	htmlLang: 'en',
	ogLocale: 'en_US',
	languageName: 'English',
	meta: {
		title: 'ASSH: the missing SSH workspace for you and your agents',
		description:
			'Your shells and agents keep running when the connection drops. One tab per server, screenshots pasted to the server, ports opened with one key. Built on your SSH. No root on servers.'
	},
	nav: {
		skip: 'Skip to content',
		home: 'ASSH home',
		language: 'Language'
	},
	hero: {
		title: 'The missing SSH workspace',
		lead: 'for ',
		emphasis: 'you and your agents.',
		summary:
			"A dropped connection kills your session, and your agent's work with it. Not anymore. With ASSH, shells and agents keep running on the server until you come back.",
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
