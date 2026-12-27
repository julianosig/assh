<script lang="ts">
	import type { FeatureRow } from '#lib/i18n/types.ts';
	import FeatureCard from './FeatureCard.svelte';

	let { row, reverse = false }: { row: FeatureRow; reverse?: boolean } = $props();

	// Each copy holds the cards twice, so it is wider than any screen; the
	// track holds two copies and slides by one, so the loop has no seam.
	const cards = $derived([...row.items, ...row.items]);
	// The same speed in every row, whatever its length (literal for Tailwind).
	const durations: Record<number, string> = {
		4: '[animation-duration:64s]',
		5: '[animation-duration:80s]',
		6: '[animation-duration:96s]',
		7: '[animation-duration:112s]'
	};
</script>

<div
	role="region"
	aria-label={row.name}
	class="group/row overflow-hidden [mask-image:linear-gradient(90deg,transparent,#000_6%,#000_94%,transparent)] motion-reduce:overflow-x-auto"
>
	<div
		class="flex w-max animate-marquee group-focus-within/row:[animation-play-state:paused] group-hover/row:[animation-play-state:paused] group-data-[paused=true]/features:[animation-play-state:paused] motion-reduce:animate-none {durations[
			row.items.length
		] ?? ''} {reverse ? '[animation-direction:reverse]' : ''}"
	>
		{#each [0, 1] as copy (copy)}
			<ul
				class="flex gap-4 pr-4 {copy ? 'motion-reduce:hidden' : ''}"
				aria-hidden={copy ? 'true' : undefined}
			>
				{#each cards as item, i (i)}
					<FeatureCard {item} repeat={copy === 1 || i >= row.items.length} />
				{/each}
			</ul>
		{/each}
	</div>
</div>
