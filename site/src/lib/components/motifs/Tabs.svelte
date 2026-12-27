<script lang="ts">
	import Art from './Art.svelte';
</script>

<Art>
	<rect x="14" y="10" width="132" height="76" rx="8" class="fill-term stroke-line" />
	{#each [0, 1, 2, 3] as i (i)}
		<rect
			x={22 + i * 30}
			y="18"
			width="26"
			height="12"
			rx="3"
			class={i === 1 ? 'fill-accent' : 'fill-line/60'}
		/>
	{/each}
	<path d="M24 44h70M24 56h96M24 68h52" class="stroke-muted/40" />
</Art>
