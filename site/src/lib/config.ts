/** Every external address the site links to lives here, once. */
const repo = 'https://github.com/julianosig/assh';

export const site = {
	name: 'ASSH',
	url: 'https://assh.space',
	year: 2026,
	license: 'MIT'
} as const;

export const links = {
	repo,
	readme: `${repo}/blob/main/docs/guide.md`,
	releases: `${repo}/releases`,
	changelog: `${repo}/blob/main/CHANGELOG.md`,
	license: `${repo}/blob/main/LICENSE`,
	issues: `${repo}/issues`,
	download: `${repo}/releases/latest/download`
} as const;

/** The one line visitors paste into a terminal; it runs static/install.sh. */
export const installCommand = 'curl -fsSL https://assh.space/install.sh | sh';
