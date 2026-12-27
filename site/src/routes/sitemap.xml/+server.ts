import { locales, pageUrl } from '#lib/i18n/index.ts';

export const prerender = true;

export function GET(): Response {
	const urls = locales.map((locale) => `<url><loc>${pageUrl(locale)}</loc></url>`).join('');
	const xml = `<?xml version="1.0" encoding="UTF-8"?><urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">${urls}</urlset>`;
	return new Response(xml, { headers: { 'content-type': 'application/xml; charset=utf-8' } });
}
