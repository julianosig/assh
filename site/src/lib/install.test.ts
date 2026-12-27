import { describe, expect, it } from 'vitest';
import { commands, platforms } from './install.ts';

describe('install commands', () => {
	it('verify the release download before installing it', () => {
		for (const [platform, tool] of [
			['macos', 'shasum -a 256 -c'],
			['linux', 'sha256sum -c']
		] as const) {
			const lines = commands(platform);
			const verify = lines.findIndex((line) => line.endsWith(tool));
			const install = lines.findIndex((line) => line.includes('install -m 755'));
			expect(verify).toBeGreaterThan(0);
			expect(install).toBeGreaterThan(verify);
			expect(lines[install]).toContain('mkdir -p ~/.local/bin');
		}
	});

	it('download the asset names the packaging script writes', () => {
		expect(commands('macos').join('\n')).toContain('/releases/latest/download/assh-macos-arm64');
		expect(commands('linux').join('\n')).toContain('/releases/latest/download/assh-linux-x86_64');
	});

	it('has commands for every tab', () => {
		for (const platform of platforms) expect(commands(platform).length).toBeGreaterThan(0);
	});
});
