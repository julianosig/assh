import type { Config } from '@sveltejs/kit/vite';

type Directives = NonNullable<NonNullable<Config['csp']>['directives']>;

/**
 * The page's Content Security Policy. Prerendered pages carry it in a
 * <meta> tag, with SvelteKit adding hashes of its own inline script;
 * server.js sends frame-ancestors, which a <meta> policy cannot set.
 */
export const csp = {
	'default-src': ['none'],
	// Cloudflare Web Analytics, which the zone injects: no cookies.
	'script-src': ['self', 'https://static.cloudflareinsights.com'],
	// Only the exact style attribute of SvelteKit's route announcer.
	'style-src': ['self', 'unsafe-hashes', 'sha256-S8qMpvofolR8Mpjy4kQvEm7m1q8clzU4dfDH0AmvZjo='],
	'img-src': ['self', 'data:'],
	'font-src': ['self'],
	'connect-src': ['self', 'https://cloudflareinsights.com'],
	'manifest-src': ['self'],
	'base-uri': ['none'],
	'form-action': ['none']
} satisfies Directives;
