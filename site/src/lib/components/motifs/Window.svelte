<svelte:options namespace="svg" />

<script lang="ts">
	let {
		x = 20,
		y = 8,
		w = 120,
		h = 80
	}: { x?: number; y?: number; w?: number; h?: number } = $props();
</script>

<!-- A terminal window frame with its three dots, reused by several motifs. -->
<rect {x} {y} width={w} height={h} rx="8" class="fill-term stroke-line" />
<path d="M{x} {y + 16}h{w}" class="stroke-line" />
{#each [0, 1, 2] as i (i)}
	<circle cx={x + 10 + i * 8} cy={y + 8} r="2" class="fill-muted/50" />
{/each}
