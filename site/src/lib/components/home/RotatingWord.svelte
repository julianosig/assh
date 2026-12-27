<script lang="ts">
	import { onMount } from 'svelte';

	let { words, interval = 2600 }: { words: string[]; interval?: number } = $props();
	let index = $state(0);

	onMount(() => {
		// Visitors who ask for less motion keep the first word.
		if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
		const timer = setInterval(() => (index = (index + 1) % words.length), interval);
		return () => clearInterval(timer);
	});
</script>

<!-- Screen readers get the whole list once instead of a changing word. -->
<span class="sr-only">{words.join(', ')}</span>
<span aria-hidden="true" class="inline-grid">
	{#key index}
		<span class="animate-word border-b-4 border-accent pb-1 sm:whitespace-nowrap">
			{words[index]}
		</span>
	{/key}
</span>
