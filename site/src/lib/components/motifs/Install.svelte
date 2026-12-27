<script lang="ts">
	import Art from './Art.svelte';
</script>

<Art>
	<rect x="10" y="24" width="48" height="34" rx="5" class="fill-term stroke-line" />
	<path d="M4 66h60" class="stroke-line" />
	<path d="M66 44h28" class="stroke-accent" stroke-dasharray="4 5" />
	<path d="m90 38 6 6-6 6" class="stroke-accent" />
	{#each [16, 40, 64] as y (y)}
		<rect x="104" {y} width="48" height="18" rx="4" class="fill-term stroke-line" />
		<circle cx="114" cy={y + 9} r="2.5" class="fill-tunnel" />
	{/each}
</Art>
