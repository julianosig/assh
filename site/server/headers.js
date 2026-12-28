/**
 * Security headers sent with every response. The page's own policy for
 * scripts and styles is a <meta> tag with hashes (see vite.config.ts); a
 * <meta> policy cannot set frame-ancestors, so that one travels here.
 * @returns {[string, string][]}
 */
export function securityHeaders() {
	return [
		['Strict-Transport-Security', 'max-age=63072000; includeSubDomains'],
		['Content-Security-Policy', "frame-ancestors 'none'"],
		['X-Frame-Options', 'DENY'],
		['X-Content-Type-Options', 'nosniff'],
		['Referrer-Policy', 'strict-origin-when-cross-origin'],
		['Permissions-Policy', 'camera=(), microphone=(), geolocation=(), payment=(), usb=()'],
		['Cross-Origin-Opener-Policy', 'same-origin'],
		['Cross-Origin-Resource-Policy', 'same-origin']
	];
}

/**
 * Port from the environment, or the default when it is not a valid one.
 * @param {string | undefined} value
 * @param {number} fallback
 */
export function port(value, fallback) {
	const number = Number(value);
	return Number.isInteger(number) && number > 0 && number < 65536 ? number : fallback;
}

/**
 * Content type for files the static server cannot name: install.sh shows as
 * text instead of downloading, and the agent files get their own types.
 * @param {string | undefined} url
 */
export function extraType(url) {
	const path = url?.split('?')[0] ?? '';
	if (path.endsWith('.sh') || path.endsWith('.txt')) return 'text/plain; charset=utf-8';
	if (path.endsWith('.md')) return 'text/markdown; charset=utf-8';
	if (path === '/.well-known/api-catalog') return 'application/linkset+json';
	return undefined;
}

/**
 * `Link` header (RFC 8288) for a page, pointing agents at the files written
 * for them, and the API catalog's link to itself; nothing for any other path.
 * @param {string | undefined} url
 */
export function linkHeader(url) {
	const path = url?.split('?')[0] ?? '';
	// RFC 9727: the catalog names itself.
	if (path === '/.well-known/api-catalog') return '</.well-known/api-catalog>; rel="api-catalog"';
	if (!/^\/([a-z]{2}(-[a-z]{2})?)?$/.test(path)) return undefined;
	const markdown = path === '/' ? '/index.md' : `${path}/index.md`;
	return [
		`<${markdown}>; rel="alternate"; type="text/markdown"`,
		'</llms.txt>; rel="describedby"; type="text/plain"',
		'</.well-known/agent-skills/index.json>; rel="describedby"; type="application/json"',
		'</.well-known/api-catalog>; rel="api-catalog"',
		'</sitemap.xml>; rel="sitemap"'
	].join(', ');
}

/**
 * Sends `type` as the response's Content-Type even when the static server
 * names one of its own (it would send text/markdown without a charset).
 * @param {import('node:http').ServerResponse} res
 * @param {string} type
 */
export function forceType(res, type) {
	res.setHeader('Content-Type', type);
	const writeHead = res.writeHead.bind(res);
	/** @type {(status: number, ...rest: any[]) => import('node:http').ServerResponse} */
	const replaced = (status, ...rest) => {
		for (const headers of rest) {
			if (!headers || typeof headers !== 'object' || Array.isArray(headers)) continue;
			for (const name of Object.keys(headers)) {
				if (name.toLowerCase() === 'content-type') headers[name] = type;
			}
		}
		return writeHead(status, ...rest);
	};
	res.writeHead = /** @type {typeof res.writeHead} */ (replaced);
}
