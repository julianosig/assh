import { spawnSync } from 'node:child_process';
import {
	chmodSync,
	existsSync,
	mkdirSync,
	mkdtempSync,
	readFileSync,
	readdirSync,
	realpathSync,
	writeFileSync
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { commands, platforms } from './install.ts';

/** Runs a platform's commands with fake tools; `checksum` decides the verdict. */
function run(platform: 'macos' | 'linux', checksum: 0 | 1) {
	const dir = mkdtempSync(join(tmpdir(), 'assh-install-'));
	const [bin, home, temp, start] = [
		join(dir, 'bin'),
		join(dir, 'home'),
		join(dir, 'tmp'),
		join(dir, 'start')
	];
	const log = join(dir, 'log');
	const fake = (file: string, body: string) => {
		const name = file.split('/').pop();
		writeFileSync(file, `#!/bin/sh\necho "${name} $*" >> "${log}"\n${body}\n`);
		chmodSync(file, 0o755);
	};
	for (const d of [bin, temp, start, join(home, '.local/bin')]) mkdirSync(d, { recursive: true });
	// The manifest lists both assets, so the filter has to pick the right one.
	const manifest = 'printf "%s  assh-macos-arm64\\n%s  assh-linux-x86_64\\n" aaa bbb';
	fake(join(bin, 'curl'), `f=\${2##*/}; [ "$f" = SHA256SUMS ] && ${manifest} > "$f" || touch "$f"`);
	// macOS mktemp ignores TMPDIR; this one makes the cleanup observable.
	fake(join(bin, 'mktemp'), 'mkdir "$TMPDIR/work" && echo "$TMPDIR/work"');
	const verify = `sed 's/^/checked /' >> "${log}"; exit ${checksum}`;
	for (const tool of ['shasum', 'sha256sum']) fake(join(bin, tool), verify);
	fake(join(bin, 'install'), '');
	// An older assh already installed must not run when the new one fails.
	fake(join(home, '.local/bin/assh'), `echo "assh ran in $(pwd)" >> "${log}"`);
	const env = { PATH: `${bin}:/usr/bin:/bin`, HOME: home, TMPDIR: temp };
	const result = spawnSync('/bin/sh', ['-c', commands(platform).join('\n')], { cwd: start, env });
	const calls = existsSync(log) ? readFileSync(log, 'utf8') : '';
	return { status: result.status, calls, leftovers: readdirSync(temp), start: realpathSync(start) };
}

describe('install commands', () => {
	it.each(['macos', 'linux'] as const)(
		'%s: a bad checksum installs and runs nothing',
		(platform) => {
			const { status, calls, leftovers } = run(platform, 1);
			expect(status).not.toBe(0);
			expect(calls).toMatch(/^(shasum|sha256sum) /m);
			expect(calls).not.toMatch(/^install /m);
			expect(calls).not.toMatch(/assh ran/);
			expect(leftovers).toEqual([]);
		}
	);

	it.each(['macos', 'linux'] as const)(
		'%s: a good checksum installs and starts where you were',
		(platform) => {
			const { status, calls, leftovers, start } = run(platform, 0);
			expect(status).toBe(0);
			expect(calls).toMatch(/^install -m 755 assh-[a-z0-9_-]+ .*\/\.local\/bin\/assh$/m);
			expect(calls).toContain(`assh ran in ${start}`);
			const asset = platform === 'macos' ? 'aaa  assh-macos-arm64' : 'bbb  assh-linux-x86_64';
			expect(calls.match(/^checked .*$/gm)).toEqual([`checked ${asset}`]);
			expect(calls).toMatch(platform === 'macos' ? /^shasum -a 256 -c$/m : /^sha256sum -c$/m);
			expect(leftovers).toEqual([]);
		}
	);

	it('download the asset names the packaging script writes', () => {
		expect(commands('macos').join('\n')).toContain('/releases/latest/download/assh-macos-arm64');
		expect(commands('linux').join('\n')).toContain('/releases/latest/download/assh-linux-x86_64');
	});

	it.each(platforms)('%s: chains every step', (platform) => {
		expect(
			commands(platform)
				.slice(0, -1)
				.every((line) => line.endsWith('&&'))
		).toBe(true);
	});
});
