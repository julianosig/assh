<script lang="ts">
	import type { Snippet } from 'svelte';

	let { children }: { children: Snippet } = $props();
</script>

<!-- Shared canvas for card illustrations: 160×96 units, decorative only. -->
<svg
	viewBox="0 0 160 96"
	class="h-24 w-40 overflow-visible"
	aria-hidden="true"
	fill="none"
	stroke-width="2"
	stroke-linecap="round"
	stroke-linejoin="round"
>
	{@render children()}
</svg>
