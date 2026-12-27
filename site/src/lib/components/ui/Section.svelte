<script lang="ts">
	import type { Snippet } from 'svelte';

	let {
		id,
		eyebrow,
		title,
		children
	}: { id: string; eyebrow: string; title: string; children: Snippet } = $props();
</script>

<section {id} aria-labelledby="{id}-title" class="mx-auto w-[min(72rem,calc(100%-2.5rem))] py-14">
	<p class="font-mono text-xs tracking-widest text-accent uppercase">{eyebrow}</p>
	<h2 id="{id}-title" class="mt-2 mb-8 text-3xl font-semibold tracking-tight sm:text-4xl">
		{title}
	</h2>
	{@render children()}
</section>
