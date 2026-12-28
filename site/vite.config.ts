import adapter from '@sveltejs/adapter-node';
import { sveltekit } from '@sveltejs/kit/vite';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'vitest/config';
import { csp } from './src/lib/csp.ts';

export default defineConfig({
	plugins: [
		tailwindcss(),
		sveltekit({
			compilerOptions: {
				runes: ({ filename }) =>
					filename.split(/[/\\]/).includes('node_modules') ? undefined : true
			},
			adapter: adapter({ precompress: true }),
			csp: { mode: 'hash', directives: csp },
			// The whole stylesheet (about 7 KB compressed) goes inside each page, so
			// the first paint waits for no second request.
			inlineStyleThreshold: 48 * 1024,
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
