import { dictionary, localeFrom } from '#lib/i18n/index.ts';
import type { PageLoad } from './$types';

export const load: PageLoad = ({ params }) => {
	const locale = localeFrom(params.lang);
	return { locale, t: dictionary(locale) };
};
