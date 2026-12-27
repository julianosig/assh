<script lang="ts">
	import type { FeatureSection } from '#lib/i18n/types.ts';
	import Card from '../ui/Card.svelte';

	let { section }: { section: FeatureSection } = $props();
</script>

<section
	id={section.id}
	aria-labelledby="{section.id}-title"
	class="mx-auto w-[min(72rem,calc(100%-2.5rem))] py-14"
>
	<p class="font-mono text-xs tracking-widest text-accent uppercase">{section.eyebrow}</p>
	<h2 id="{section.id}-title" class="mt-2 text-3xl font-semibold tracking-tight sm:text-4xl">
		{section.title}
	</h2>
	<p class="mt-3 max-w-2xl text-muted">{section.lead}</p>
	<ul class="mt-8 grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
		{#each section.cards as card (card.title)}
			<Card {card} />
		{/each}
	</ul>
</section>
