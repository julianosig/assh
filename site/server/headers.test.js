import { describe, expect, it } from 'vitest';
import { extraType, forceType, linkHeader, port, securityHeaders } from './headers.js';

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
	it('names the files written for agents', () => {
		expect(extraType('/pt-br/index.md')).toBe('text/markdown; charset=utf-8');
		expect(extraType('/llms.txt')).toBe('text/plain; charset=utf-8');
		expect(extraType('/.well-known/api-catalog')).toBe('application/linkset+json');
	});
	it('leaves everything else to the static server', () => {
		expect(extraType('/')).toBeUndefined();
		expect(extraType('/favicon.ico')).toBeUndefined();
	});
});

describe('linkHeader', () => {
	it('points each page at its own Markdown and the agent files', () => {
		expect(linkHeader('/')).toContain('</index.md>; rel="alternate"; type="text/markdown"');
		expect(linkHeader('/pt-br?x=1')).toContain('</pt-br/index.md>; rel="alternate"');
		expect(linkHeader('/ko')).toContain('</.well-known/api-catalog>; rel="api-catalog"');
	});
	it('lets the API catalog name itself', () => {
		expect(linkHeader('/.well-known/api-catalog')).toBe(
			'</.well-known/api-catalog>; rel="api-catalog"'
		);
	});
	it('sends nothing for files', () => {
		expect(linkHeader('/install.sh')).toBeUndefined();
		expect(linkHeader('/_app/immutable/x.js')).toBeUndefined();
	});
});

describe('forceType', () => {
	it('wins over the type the static server names', () => {
		/** @type {Record<string, unknown>} */
		const sent = {};
		const res = {
			setHeader: (/** @type {string} */ name, /** @type {unknown} */ value) => (sent[name] = value),
			writeHead: (/** @type {number} */ _status, /** @type {Record<string, string>} */ headers) => {
				Object.assign(sent, headers);
				return res;
			}
		};
		forceType(/** @type {any} */ (res), 'text/markdown; charset=utf-8');
		res.writeHead(200, { 'content-type': 'text/markdown', etag: '"x"' });
		expect(sent['content-type']).toBe('text/markdown; charset=utf-8');
		expect(sent.etag).toBe('"x"');
	});
});
