<script lang="ts">
	import { site } from '#lib/config.ts';
	import { dictionary, locales, markdownPath, pageUrl, type Locale } from '#lib/i18n/index.ts';
	import type { Dictionary } from '#lib/i18n/types.ts';

	let { locale, t }: { locale: Locale; t: Dictionary } = $props();
</script>

<svelte:head>
	<title>{t.meta.title}</title>
	<meta name="description" content={t.meta.description} />
	<link rel="canonical" href={pageUrl(locale)} />
	{#each locales as other (other)}
		<link rel="alternate" hreflang={dictionary(other).htmlLang} href={pageUrl(other)} />
	{/each}
	<link rel="alternate" hreflang="x-default" href={pageUrl('en')} />
	<link rel="alternate" type="text/markdown" href={markdownPath(locale)} />
	<meta property="og:type" content="website" />
	<meta property="og:site_name" content={site.name} />
	<meta property="og:title" content={t.meta.title} />
	<meta property="og:description" content={t.meta.description} />
	<meta property="og:url" content={pageUrl(locale)} />
	<meta property="og:locale" content={t.ogLocale} />
	<meta name="twitter:card" content="summary" />
	<meta name="theme-color" content="#000000" media="(prefers-color-scheme: dark)" />
	<meta name="theme-color" content="#ffffff" media="(prefers-color-scheme: light)" />
</svelte:head>
