<script lang="ts">
	import { resolve } from '$app/paths';
	import type { Snippet } from 'svelte';
	import type { HTMLAnchorAttributes } from 'svelte/elements';
	import { defaultLocale, type Locale } from '#lib/i18n/index.ts';

	type Props = Omit<HTMLAnchorAttributes, 'href'> & { locale: Locale; children: Snippet };

	let { locale, children, ...rest }: Props = $props();
</script>

<!-- The home page of a language: `/` for English, `/pt-br` otherwise. -->
<a
	href={resolve('/[[lang=lang]]', { lang: locale === defaultLocale ? undefined : locale })}
	{...rest}
>
	{@render children()}
</a>
