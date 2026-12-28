import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { installCommand } from '../config.ts';
import { locales } from '../i18n/index.ts';
import { facts } from './facts.ts';
import { markdown } from './markdown.ts';
import { registerTools, tools } from './webmcp.ts';

describe('markdown', () => {
	it('carries the install line, every card and every language', () => {
		for (const locale of locales) {
			const f = facts(locale);
			const text = markdown(f);
			expect(text).toContain(installCommand);
			for (const row of f.features)
				for (const item of row.items) expect(text).toContain(item.title);
			expect(text.match(/\/index\.md\)/g)).toHaveLength(locales.length);
		}
	});
});

describe('WebMCP tools', () => {
	const list = tools(() => facts('pt-br'));
	const call = (name: string) => JSON.parse(list.find((t) => t.name === name)?.execute() ?? '{}');

	it('have valid names, descriptions and read-only hints', () => {
		for (const tool of list) {
			expect(tool.name).toMatch(/^[a-z_]{1,29}$/);
			expect(tool.description.length).toBeGreaterThan(20);
			expect(tool.description.length).toBeLessThan(500);
			expect(tool.annotations.readOnlyHint).toBe(true);
		}
	});

	it('answer with JSON in the language on screen', () => {
		const install = call('get_install_command');
		expect(install.command).toBe(installCommand);
		expect(call('list_features').summary).toBe(facts('pt-br').summary);
	});

	it('register only where the browser offers WebMCP', () => {
		const registered: string[] = [];
		const doc = globalThis as { document?: unknown };
		doc.document = {};
		registerTools(() => facts('en'));
		doc.document = {
			modelContext: { registerTool: (t: { name: string }) => registered.push(t.name) }
		};
		registerTools(() => facts('en'));
		doc.document = { modelContext: { registerTool: () => Promise.reject(new Error('taken')) } };
		registerTools(() => facts('en'));
		delete doc.document;
		expect(registered).toEqual(list.map((t) => t.name));
	});
});

describe('agent skill index', () => {
	it('lists the skill with the digest of the file it serves', () => {
		const index = JSON.parse(readFileSync('static/.well-known/agent-skills/index.json', 'utf8'));
		const skill = readFileSync('static/.well-known/agent-skills/assh/SKILL.md');
		const digest = `sha256:${createHash('sha256').update(skill).digest('hex')}`;
		expect(index.skills[0].digest).toBe(digest);
	});
});
