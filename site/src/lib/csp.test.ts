import { describe, expect, it } from 'vitest';
import { csp } from './csp.ts';

describe('content security policy', () => {
	it('denies by default and allows only this origin for fonts', () => {
		expect(csp['default-src']).toEqual(['none']);
		expect(csp['font-src']).toEqual(['self']);
	});

	it("lets the zone's Web Analytics beacon load and report", () => {
		expect(csp['script-src']).toContain('https://static.cloudflareinsights.com');
		expect(csp['connect-src']).toContain('https://cloudflareinsights.com');
	});

	it('allows no inline script and no inline style beyond one hash', () => {
		expect(csp['script-src']).not.toContain('unsafe-inline');
		expect(csp['style-src']).not.toContain('unsafe-inline');
		expect(csp['style-src'].filter((source: string) => source.startsWith('sha256-'))).toHaveLength(
			1
		);
	});
});
