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
 * Content type for files the static server cannot name, so a browser shows
 * install.sh as text instead of downloading it.
 * @param {string | undefined} url
 */
export function extraType(url) {
	return url?.split('?')[0]?.endsWith('.sh') ? 'text/plain; charset=utf-8' : undefined;
}
