import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
	chmodSync,
	existsSync,
	lstatSync,
	mkdirSync,
	mkdtempSync,
	readFileSync,
	readdirSync,
	symlinkSync,
	writeFileSync
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

const script = resolve(import.meta.dirname, '../../static/install.sh');
const assets = ['assh-macos-arm64', 'assh-linux-x86_64'];

interface Setup {
	system: string;
	machine: string;
	corrupt?: boolean;
}

/** A release folder, fake uname and curl, and an install folder. */
function setup({ system, machine, corrupt = false }: Setup) {
	const dir = mkdtempSync(join(tmpdir(), 'assh-installer-'));
	const [bin, release, target] = [join(dir, 'bin'), join(dir, 'release'), join(dir, 'install')];
	for (const d of [bin, release]) mkdirSync(d);
	const sums = assets.map((asset) => {
		const body = `#!/bin/sh\necho "assh 9.9.9 (${asset})"\n`;
		writeFileSync(join(release, asset), corrupt ? `${body}# changed\n` : body);
		return `${createHash('sha256').update(body).digest('hex')}  ${asset}`;
	});
	writeFileSync(join(release, 'SHA256SUMS'), sums.join('\n') + '\n');
	const fake = (name: string, body: string) => {
		writeFileSync(join(bin, name), `#!/bin/sh\n${body}\n`);
		chmodSync(join(bin, name), 0o755);
	};
	fake('uname', `[ "$1" = -s ] && echo ${system} || echo ${machine}`);
	// curl -fsSL -o OUT URL: serve the file named at the end of the URL.
	fake('curl', `cp "${release}/\${4##*/}" "$3"`);
	const run = () =>
		spawnSync('/bin/sh', [script], {
			env: {
				PATH: `${bin}:/usr/bin:/bin`,
				HOME: dir,
				ASSH_INSTALL_DIR: target,
				ASSH_DOWNLOAD_URL: 'https://example.test/dl'
			}
		});
	return { dir, target, run };
}

describe('install.sh', () => {
	it.each([
		['Darwin', 'arm64', 'assh-macos-arm64'],
		['Linux', 'x86_64', 'assh-linux-x86_64']
	])('installs the %s %s build', (system, machine, asset) => {
		const { target, run } = setup({ system, machine });
		const result = run();
		expect(result.status, result.stderr.toString()).toBe(0);
		expect(result.stdout.toString()).toContain(`assh 9.9.9 (${asset}) installed`);
		expect(lstatSync(join(target, 'assh')).mode & 0o777).toBe(0o755);
		expect(readdirSync(target)).toEqual(['assh']);
	});

	it('refuses a platform it has no build for', () => {
		const { target, run } = setup({ system: 'Darwin', machine: 'x86_64' });
		const result = run();
		expect(result.status).toBe(1);
		expect(result.stderr.toString()).toContain('no build for Darwin x86_64');
		expect(existsSync(target)).toBe(false);
	});

	it('installs nothing when the checksum does not match', () => {
		const { target, run } = setup({ system: 'Linux', machine: 'x86_64', corrupt: true });
		mkdirSync(target);
		writeFileSync(join(target, 'assh'), 'old');
		const result = run();
		expect(result.status).toBe(1);
		expect(result.stderr.toString()).toContain('checksum mismatch');
		expect(readFileSync(join(target, 'assh'), 'utf8')).toBe('old');
		expect(readdirSync(target)).toEqual(['assh']);
	});

	it('replaces a link at the install path instead of writing through it', () => {
		const { dir, target, run } = setup({ system: 'Darwin', machine: 'arm64' });
		mkdirSync(target);
		writeFileSync(join(dir, 'elsewhere'), 'keep');
		symlinkSync(join(dir, 'elsewhere'), join(target, 'assh'));
		expect(run().status).toBe(0);
		expect(lstatSync(join(target, 'assh')).isSymbolicLink()).toBe(false);
		expect(readFileSync(join(dir, 'elsewhere'), 'utf8')).toBe('keep');
	});
});
