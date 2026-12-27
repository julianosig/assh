<script lang="ts">
	import { dictionary, locales, type Locale } from '#lib/i18n/index.ts';
	import HomeLink from '../ui/HomeLink.svelte';
	import Icon from '../ui/Icon.svelte';

	let { locale, label }: { locale: Locale; label: string } = $props();
	let open = $state(false);
	let root: HTMLElement | undefined = $state();

	/** Closes the menu on a click outside it or on Escape. */
	function dismiss(event: MouseEvent | KeyboardEvent) {
		if (!open) return;
		if (
			event instanceof KeyboardEvent
				? event.key === 'Escape'
				: !root?.contains(event.target as Node)
		) {
			open = false;
		}
	}
</script>

<svelte:window onclick={dismiss} onkeydown={dismiss} />

<nav aria-label={label} class="relative" bind:this={root}>
	<button
		type="button"
		aria-expanded={open}
		aria-controls="language-menu"
		onclick={() => (open = !open)}
		class="flex items-center gap-1.5 rounded-full border border-line px-3 py-1.5 font-mono text-xs text-muted uppercase transition-colors hover:text-ink"
	>
		<Icon name="globe" class="size-3.5" />
		<span class="sr-only">{label}:</span>
		{locale.split('-')[0]}
	</button>
	<ul
		id="language-menu"
		hidden={!open}
		class="absolute right-0 mt-2 w-52 rounded-xl border border-line bg-surface p-1.5 shadow-xl"
	>
		{#each locales as other (other)}
			<li>
				<HomeLink
					locale={other}
					hreflang={dictionary(other).htmlLang}
					lang={dictionary(other).htmlLang}
					aria-current={other === locale ? 'page' : undefined}
					onclick={() => (open = false)}
					class={[
						'block rounded-lg px-3 py-1.5 text-sm transition-colors',
						other === locale ? 'bg-wash text-ink' : 'text-muted hover:bg-wash hover:text-ink'
					]}
				>
					{dictionary(other).languageName}
				</HomeLink>
			</li>
		{/each}
	</ul>
</nav>
