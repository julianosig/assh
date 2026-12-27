/** Every external address the site links to lives here, once. */
const repo = 'https://github.com/julianosig/assh';

export const site = {
	name: 'assh',
	url: 'https://assh.space',
	year: 2026,
	license: 'MIT'
} as const;

export const links = {
	repo,
	readme: `${repo}#readme`,
	releases: `${repo}/releases`,
	changelog: `${repo}/blob/main/CHANGELOG.md`,
	license: `${repo}/blob/main/LICENSE`,
	issues: `${repo}/issues`,
	download: `${repo}/releases/latest/download`
} as const;

/** Tools assh is built on, shown as chips under the install block. */
export const stack = ['Rust', 'Tokio', 'Ratatui', 'OpenSSH', 'XChaCha20', 'Cloudflare R2'] as const;
