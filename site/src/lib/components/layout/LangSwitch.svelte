<script lang="ts">
	import { dictionary, locales, type Locale } from '#lib/i18n/index.ts';
	import HomeLink from '../ui/HomeLink.svelte';

	let { locale, label }: { locale: Locale; label: string } = $props();
</script>

<nav
	aria-label={label}
	class="flex items-center rounded-full border border-line p-0.5 font-mono text-xs"
>
	{#each locales as other (other)}
		<HomeLink
			locale={other}
			hreflang={dictionary(other).htmlLang}
			aria-current={other === locale ? 'page' : undefined}
			class={[
				'rounded-full px-2.5 py-1 uppercase transition-colors',
				other === locale ? 'bg-wash text-ink' : 'text-muted hover:text-ink'
			]}
		>
			{other === 'en' ? 'EN' : 'PT'}
		</HomeLink>
	{/each}
</nav>
