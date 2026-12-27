<script lang="ts">
	import type { Dictionary } from '#lib/i18n/types.ts';
	import Icon from '../ui/Icon.svelte';
	import Marquee from './Marquee.svelte';

	let { t }: { t: Dictionary } = $props();
	const f = $derived(t.features);
	// Moving content needs a way to stop it (WCAG 2.2.2); hover and focus
	// also hold a row still while it is read.
	let paused = $state(false);
</script>

<section
	id="features"
	aria-labelledby="features-title"
	data-paused={paused}
	class="group/features py-14"
>
	<div class="mx-auto mb-8 flex w-[min(72rem,calc(100%-2.5rem))] items-end justify-between gap-4">
		<div>
			<p class="font-mono text-xs tracking-widest text-accent uppercase">{f.eyebrow}</p>
			<h2 id="features-title" class="mt-2 text-3xl font-semibold tracking-tight sm:text-4xl">
				{f.title}
			</h2>
		</div>
		<button
			type="button"
			aria-pressed={paused}
			onclick={() => (paused = !paused)}
			class="flex shrink-0 items-center gap-1.5 rounded-lg px-2.5 py-1.5 font-mono text-xs tracking-widest text-muted uppercase transition hover:bg-wash hover:text-ink focus-visible:outline-2 focus-visible:outline-accent motion-reduce:hidden"
		>
			<Icon name={paused ? 'play' : 'pause'} class="size-3.5" />
			{paused ? f.play : f.pause}
		</button>
	</div>
	<div class="flex flex-col gap-4">
		{#each f.rows as row, i (row.name)}
			<Marquee {row} reverse={i % 2 === 1} />
		{/each}
	</div>
</section>
