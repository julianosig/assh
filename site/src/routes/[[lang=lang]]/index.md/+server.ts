import { facts } from '#lib/agents/facts.ts';
import { markdown } from '#lib/agents/markdown.ts';
import { defaultLocale, localeFrom, locales } from '#lib/i18n/index.ts';
import type { EntryGenerator, RequestHandler } from './$types';

export const prerender = true;

export const entries: EntryGenerator = () =>
	locales.map((locale) => ({ lang: locale === defaultLocale ? undefined : locale }));

export const GET: RequestHandler = ({ params }) =>
	new Response(markdown(facts(localeFrom(params.lang))), {
		headers: { 'content-type': 'text/markdown; charset=utf-8' }
	});
