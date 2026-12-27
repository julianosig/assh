import adapter from '@sveltejs/adapter-node';
import { sveltekit } from '@sveltejs/kit/vite';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'vitest/config';

export default defineConfig({
	plugins: [
		tailwindcss(),
		sveltekit({
			compilerOptions: {
				runes: ({ filename }) =>
					filename.split(/[/\\]/).includes('node_modules') ? undefined : true
			},
			adapter: adapter({ precompress: true }),
			// Prerendered pages carry this policy in a <meta> tag with hashes of
			// SvelteKit's own inline script; server.js adds frame-ancestors.
			csp: {
				mode: 'hash',
				directives: {
					'default-src': ['none'],
					// Cloudflare Web Analytics, which the zone injects: no cookies.
					'script-src': ['self', 'https://static.cloudflareinsights.com'],
					// Only the exact style attribute of SvelteKit's route announcer.
					'style-src': [
						'self',
						'unsafe-hashes',
						'sha256-S8qMpvofolR8Mpjy4kQvEm7m1q8clzU4dfDH0AmvZjo='
					],
					'img-src': ['self', 'data:'],
					'font-src': ['self'],
					'connect-src': ['self', 'https://cloudflareinsights.com'],
					'manifest-src': ['self'],
					'base-uri': ['none'],
					'form-action': ['none']
				}
			},
			prerender: {
				entries: ['*', '/sitemap.xml'],
				handleHttpError: 'fail',
				handleMissingId: 'fail'
			}
		})
	],
	build: {
		// Fonts stay files, so font-src 'self' holds and browsers cache them.
		assetsInlineLimit: (file) => (/\.woff2?$/.test(file) ? false : undefined)
	},
	test: {
		include: ['src/**/*.test.ts', 'server/**/*.test.js', 'deploy/**/*.test.js']
	}
});
