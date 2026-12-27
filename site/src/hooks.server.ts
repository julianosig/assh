import type { Handle } from '@sveltejs/kit/hooks';
import { dictionary, localeOfPath } from '#lib/i18n/index.ts';

/** Fills `<html lang>` in app.html for the language of the page. */
export const handle: Handle = ({ event, resolve }) => {
	const lang = dictionary(localeOfPath(event.url.pathname)).htmlLang;
	return resolve(event, { transformPageChunk: ({ html }) => html.replace('%lang%', lang) });
};
