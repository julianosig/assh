<script lang="ts">
	import Art from './Art.svelte';

	const bars = [
		{ y: 22, fill: 'fill-tunnel', w: 70 },
		{ y: 44, fill: 'fill-accent', w: 48 },
		{ y: 66, fill: 'fill-session', w: 88 }
	];
</script>

<Art>
	{#each bars as bar (bar.y)}
		<rect x="20" y={bar.y} width="120" height="10" rx="5" class="fill-line/60" />
		<rect x="20" y={bar.y} width={bar.w} height="10" rx="5" class={bar.fill} />
	{/each}
</Art>
