import { links } from './config.ts';

export const platforms = ['macos', 'linux', 'source'] as const;
export type Platform = (typeof platforms)[number];

/** Release asset names, as `scripts/package-macos.sh` writes them. */
const assets = { macos: 'assh-macos-arm64', linux: 'assh-linux-x86_64' } as const;
const sums = { macos: 'shasum -a 256 -c', linux: 'sha256sum -c' } as const;

function release(platform: keyof typeof assets): string[] {
	const asset = assets[platform];
	return [
		'cd "$(mktemp -d)"',
		`curl -fsSLO ${links.download}/${asset}`,
		`curl -fsSLO ${links.download}/SHA256SUMS`,
		`grep ' ${asset}$' SHA256SUMS | ${sums[platform]}`,
		`mkdir -p ~/.local/bin && install -m 755 ${asset} ~/.local/bin/assh`,
		'assh'
	];
}

const source = [
	`git clone ${links.repo}.git && cd assh`,
	'cargo build --locked --release',
	'./target/release/assh'
];

/** The shell lines shown, and copied, for one platform. */
export function commands(platform: Platform): string[] {
	return platform === 'source' ? source : release(platform);
}
