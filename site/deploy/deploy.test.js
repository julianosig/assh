import { execFileSync, spawnSync } from 'node:child_process';
import {
	chmodSync,
	existsSync,
	mkdirSync,
	mkdtempSync,
	readFileSync,
	readlinkSync,
	readdirSync,
	symlinkSync,
	writeFileSync
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const here = import.meta.dirname;

/** A directory of fake commands that log their arguments to `calls`. */
function fakes(scripts) {
	const dir = mkdtempSync(join(tmpdir(), 'assh-site-'));
	for (const [name, body] of Object.entries(scripts)) {
		const file = join(dir, 'bin', name);
		mkdirSync(join(dir, 'bin'), { recursive: true });
		writeFileSync(file, `#!/bin/sh\necho "${name} $*" >> "${dir}/calls"\n${body}\n`);
		chmodSync(file, 0o755);
	}
	const calls = () =>
		existsSync(join(dir, 'calls')) ? readFileSync(join(dir, 'calls'), 'utf8') : '';
	return { dir, path: `${join(dir, 'bin')}:${process.env.PATH}`, calls };
}

describe('SSH targets', () => {
	const hostile = ['', '-oProxyCommand=touch x', 'host;id', 'a b', '$(id)', 'h`id`', "it's"];

	it.each(['deploy.sh', 'setup.sh'])(
		'%s refuses hostile targets before running anything',
		(script) => {
			const env = fakes({ ssh: '', npm: '' });
			for (const target of hostile) {
				// Run as documented, so a lost executable bit fails here too.
				const run = spawnSync(join(here, script), [target], {
					env: { ...process.env, PATH: env.path }
				});
				expect(run.status, target).toBe(2);
			}
			expect(env.calls()).toBe('');
		}
	);

	it('provision.sh refuses a key that could break out of its quotes', () => {
		const env = fakes({ ssh: '' });
		const key = join(env.dir, 'key.pub');
		writeFileSync(key, "ssh-ed25519 AAAA'$(id)' me@host\n");
		const run = spawnSync(join(here, 'provision.sh'), ['root@host', key], {
			env: { ...process.env, PATH: env.path }
		});
		expect(run.status).toBe(2);
		expect(env.calls()).toBe('');
	});
});

/** A site root with releases 1..n and `current` pointing at release 1. */
function siteRoot(n) {
	const root = mkdtempSync(join(tmpdir(), 'assh-root-'));
	for (let i = 1; i <= n; i++) mkdirSync(join(root, 'releases', String(i)), { recursive: true });
	symlinkSync('releases/1', join(root, 'current'));
	return root;
}

function activate(root, release, scripts) {
	const env = fakes(scripts);
	const run = spawnSync('sh', [join(here, 'remote/activate.sh'), release], {
		env: {
			...process.env,
			PATH: env.path,
			ASSH_SITE_ROOT: root,
			ASSH_SITE_TRIES: '2',
			ASSH_SITE_WAIT: '0'
		}
	});
	return { run, calls: env.calls() };
}

const answersOnlyFrom = (release) =>
	`[ "$(readlink "$ASSH_SITE_ROOT/current")" = "releases/${release}" ]`;

describe('activate.sh', () => {
	it('switches to a release that answers and keeps the five newest', () => {
		const root = siteRoot(7);
		const { run } = activate(root, '7', { systemctl: '', curl: 'exit 0' });
		expect(run.status).toBe(0);
		expect(readlinkSync(join(root, 'current'))).toBe('releases/7');
		expect(readdirSync(join(root, 'releases')).sort()).toEqual(['3', '4', '5', '6', '7']);
	});

	it('goes back to the previous release when the new one does not answer', () => {
		const root = siteRoot(2);
		const { run, calls } = activate(root, '2', { systemctl: '', curl: answersOnlyFrom(1) });
		expect(run.status).toBe(1);
		expect(readlinkSync(join(root, 'current'))).toBe('releases/1');
		expect(calls.match(/systemctl --user restart assh-site.service/g)).toHaveLength(2);
	});

	it('goes back when the restart itself fails', () => {
		const root = siteRoot(2);
		const { run } = activate(root, '2', { systemctl: answersOnlyFrom(1), curl: 'exit 0' });
		expect(run.status).toBe(1);
		expect(readlinkSync(join(root, 'current'))).toBe('releases/1');
	});

	it('fails when the link cannot be switched', () => {
		const root = siteRoot(2);
		const { run } = activate(root, '2', { ln: 'exit 1', systemctl: '', curl: 'exit 0' });
		expect(run.status).toBe(1);
		expect(run.stdout.toString()).not.toContain('live');
	});

	it('bounds each health request', () => {
		const root = siteRoot(1);
		const { calls } = activate(root, '1', { systemctl: '', curl: 'exit 0' });
		expect(calls).toMatch(/^curl .*--max-time 5/m);
	});

	it('refuses a release name that is not digits', () => {
		const root = siteRoot(1);
		const { run, calls } = activate(root, '../1', { systemctl: '', curl: '' });
		expect(run.status).toBe(2);
		expect(calls).toBe('');
	});
});

it('the shell scripts parse', () => {
	for (const file of [
		'lib.sh',
		'deploy.sh',
		'setup.sh',
		'provision.sh',
		'remote/activate.sh',
		'remote/install.sh',
		'remote/provision.sh'
	]) {
		execFileSync('sh', ['-n', join(here, file)]);
	}
});
