import { links } from './config.ts';

export const platforms = ['macos', 'linux', 'source'] as const;
export type Platform = (typeof platforms)[number];

/** Release asset names, as `scripts/package-macos.sh` writes them. */
const assets = { macos: 'assh-macos-arm64', linux: 'assh-linux-x86_64' } as const;
const sums = { macos: 'shasum -a 256 -c', linux: 'sha256sum -c' } as const;

/**
 * Downloads in a throwaway directory inside a subshell. Every step is
 * chained with && (set -e does not apply to a subshell on the left of &&),
 * so a bad checksum installs nothing and runs nothing; assh then starts
 * from the folder the visitor was in.
 */
function release(platform: keyof typeof assets): string[] {
	const asset = assets[platform];
	return [
		`(d=$(mktemp -d) && trap 'rm -rf "$d"' EXIT && cd "$d" &&`,
		`  curl -fsSLO ${links.download}/${asset} &&`,
		`  curl -fsSLO ${links.download}/SHA256SUMS &&`,
		`  grep ' ${asset}$' SHA256SUMS | ${sums[platform]} &&`,
		`  mkdir -p ~/.local/bin && install -m 755 ${asset} ~/.local/bin/assh) &&`,
		'~/.local/bin/assh'
	];
}

const source = [
	`git clone ${links.repo}.git &&`,
	'  cd assh && cargo build --locked --release &&',
	'  ./target/release/assh'
];

/** One shell command, over several lines, shown and copied for a platform. */
export function commands(platform: Platform): string[] {
	return platform === 'source' ? source : release(platform);
}
