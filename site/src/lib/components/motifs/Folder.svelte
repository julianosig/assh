<script lang="ts">
	import Art from './Art.svelte';
</script>

<Art>
	<path d="M16 26h22l6 6h38v42H16z" class="fill-term stroke-line" />
	<path d="M16 38h66" class="stroke-line" />
	{#each [24, 40, 56, 72] as y, i (y)}
		<rect
			x="96"
			y={y - 6}
			width="48"
			height="12"
			rx="3"
			class={i === 2 ? 'fill-accent/30 stroke-accent' : 'fill-term stroke-line'}
		/>
	{/each}
</Art>
