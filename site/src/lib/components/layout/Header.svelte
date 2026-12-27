<script lang="ts">
	import { links } from '#lib/config.ts';
	import type { Locale } from '#lib/i18n/index.ts';
	import type { Dictionary } from '#lib/i18n/types.ts';
	import GitHub from '../ui/GitHub.svelte';
	import HomeLink from '../ui/HomeLink.svelte';
	import Icon from '../ui/Icon.svelte';
	import Link from '../ui/Link.svelte';
	import LangSwitch from './LangSwitch.svelte';
	import Logo from './Logo.svelte';

	let { locale, t }: { locale: Locale; t: Dictionary } = $props();

	const nav = $derived([
		{ href: '#features', label: t.nav.features, icon: 'features' },
		{ href: '#install', label: t.nav.install, icon: 'terminal' },
		{ href: links.readme, label: t.nav.docs, icon: 'book' }
	] as const);
</script>

<header class="sticky top-3 z-40 mx-auto mt-3 w-[min(72rem,calc(100%-1.5rem))]">
	<div
		class="flex h-14 items-center justify-between gap-4 rounded-2xl border border-line bg-surface/75 px-3 backdrop-blur-md sm:px-4"
	>
		<HomeLink
			{locale}
			class="flex items-center gap-2 text-lg font-semibold"
			aria-label={t.nav.home}
		>
			<Logo class="size-8" />
			<span>ASSH</span>
		</HomeLink>
		<nav aria-label={t.nav.primary} class="hidden items-center gap-1 md:flex">
			{#each nav as item (item.href)}
				<Link
					href={item.href}
					class="flex items-center gap-2 rounded-lg px-3 py-1.5 text-sm text-muted transition-colors hover:bg-wash hover:text-ink"
				>
					<Icon name={item.icon} class="size-4 text-accent" />
					{item.label}
				</Link>
			{/each}
		</nav>
		<div class="flex items-center gap-2">
			<LangSwitch {locale} label={t.nav.language} />
			<Link
				href={links.repo}
				class="flex items-center gap-2 rounded-xl border border-line px-3 py-1.5 text-sm font-medium transition-colors hover:bg-wash"
			>
				<GitHub />
				<span class="sr-only sm:not-sr-only">GitHub</span>
			</Link>
		</div>
	</div>
</header>
