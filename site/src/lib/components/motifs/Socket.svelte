<script lang="ts">
	import Art from './Art.svelte';
</script>

<Art>
	<rect x="24" y="30" width="72" height="36" rx="10" class="fill-term stroke-line" />
	<circle cx="42" cy="48" r="6" class="stroke-accent" />
	<path d="M48 48h12m-4 0v5" class="stroke-accent" />
	{#each [68, 76, 84] as x (x)}
		<circle cx={x} cy="48" r="2.5" class="fill-ink" />
	{/each}
	<circle cx="120" cy="48" r="13" class="stroke-line" />
	<path d="m113 41 14 14m0-14-14 14" class="stroke-muted/60" />
</Art>
