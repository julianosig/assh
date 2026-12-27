import { describe, expect, it } from 'vitest';
import { extraType, port, securityHeaders } from './headers.js';

describe('securityHeaders', () => {
	const headers = new Map(securityHeaders());

	it('forbids framing and sniffing', () => {
		expect(headers.get('Content-Security-Policy')).toBe("frame-ancestors 'none'");
		expect(headers.get('X-Frame-Options')).toBe('DENY');
		expect(headers.get('X-Content-Type-Options')).toBe('nosniff');
	});

	it('pins HTTPS for two years', () => {
		expect(headers.get('Strict-Transport-Security')).toMatch(/^max-age=63072000\b/);
	});

	it('names each header once', () => {
		expect(headers.size).toBe(securityHeaders().length);
	});
});

describe('port', () => {
	it('takes a valid port', () => expect(port('4310', 1)).toBe(4310));
	it.each(['', 'abc', '0', '70000', '43.1', undefined])('falls back for %s', (value) =>
		expect(port(value, 4310)).toBe(4310)
	);
});

describe('extraType', () => {
	it('shows shell scripts as text', () => {
		expect(extraType('/install.sh')).toBe('text/plain; charset=utf-8');
		expect(extraType('/install.sh?v=1')).toBe('text/plain; charset=utf-8');
	});
	it('leaves everything else to the static server', () => {
		expect(extraType('/')).toBeUndefined();
		expect(extraType('/favicon.ico')).toBeUndefined();
	});
});
