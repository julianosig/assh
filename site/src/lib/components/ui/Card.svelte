<script lang="ts">
	import type { Card } from '#lib/i18n/types.ts';
	import { art } from '../motifs/index.ts';

	let { card }: { card: Card } = $props();
	const Art = $derived(art[card.motif]);
</script>

<li
	class="group flex flex-col overflow-hidden rounded-2xl border border-line bg-surface transition-colors hover:border-accent/50"
>
	<div
		class="flex h-36 items-center justify-center border-b border-line bg-wash/60 glow transition-transform group-hover:[&>svg]:scale-105"
	>
		<Art />
	</div>
	<div class="p-5">
		<h3 class="text-lg font-semibold tracking-tight">{card.title}</h3>
		<p class="mt-1.5 text-sm leading-relaxed text-muted">{card.text}</p>
	</div>
</li>
