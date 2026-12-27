import { defineParams } from '@sveltejs/kit/params';
import { defaultLocale, isLocale } from '#lib/i18n/index.ts';

export const params = defineParams({
	// English is served at the root, so only the other languages match here.
	lang: (param) => (isLocale(param) && param !== defaultLocale ? param : undefined)
});
