<script lang="ts">
	import { onMount } from 'svelte';

	let { words, interval = 2400 }: { words: string[]; interval?: number } = $props();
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
<!-- Keyed, so each new word plays the entrance again. -->
<span aria-hidden="true" class="inline-block">
	{#key index}
		<span class="inline-block animate-word border-b-[6px] border-accent whitespace-nowrap text-ink">
			{words[index]}
		</span>
	{/key}
</span>
