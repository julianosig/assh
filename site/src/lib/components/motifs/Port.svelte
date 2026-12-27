<script lang="ts">
	import Art from './Art.svelte';
</script>

<Art>
	<rect x="8" y="30" width="44" height="36" rx="6" class="fill-term stroke-line" />
	<rect x="108" y="30" width="44" height="36" rx="6" class="fill-term stroke-line" />
	<path d="M52 48h56" class="stroke-tunnel" stroke-dasharray="4 5" />
	<circle cx="80" cy="48" r="4" class="fill-tunnel" />
	<text x="80" y="30" text-anchor="middle" class="fill-muted font-mono text-[11px]" stroke="none">
		:5432
	</text>
</Art>
