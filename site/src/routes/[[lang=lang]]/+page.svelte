<script lang="ts">
	import Footer from '#lib/components/layout/Footer.svelte';
	import Header from '#lib/components/layout/Header.svelte';
	import Seo from '#lib/components/layout/Seo.svelte';
	import Features from '#lib/components/home/Features.svelte';
	import Hero from '#lib/components/home/Hero.svelte';
	import Install from '#lib/components/home/Install.svelte';
	import { facts } from '#lib/agents/facts.ts';
	import { registerTools } from '#lib/agents/webmcp.ts';
	import { onMount } from 'svelte';
	import type { PageProps } from './$types';

	let { data }: PageProps = $props();
	let t = $derived(data.t);

	// Agents in a browser with WebMCP call these instead of reading the page;
	// they answer in the language on screen, also after switching.
	onMount(() => registerTools(() => facts(data.locale)));

	// The server sets <html lang>; keep it right after client-side navigation.
	$effect(() => {
		document.documentElement.lang = t.htmlLang;
	});
</script>

<Seo locale={data.locale} {t} />

<a
	href="#main"
	class="sr-only z-50 rounded-lg bg-accent px-4 py-2 text-white focus:not-sr-only focus:fixed focus:top-4 focus:left-4"
>
	{t.nav.skip}
</a>

<Header locale={data.locale} {t} />

<main id="main" tabindex="-1" class="overflow-x-clip outline-none">
	<Hero {t} />
	<Install {t} />
	<Features {t} />
</main>

<Footer locale={data.locale} {t} />
