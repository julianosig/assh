<script lang="ts">
	import Art from './Art.svelte';
</script>

<Art>
	<rect x="40" y="12" width="80" height="72" rx="10" class="fill-term stroke-line" />
	<circle cx="80" cy="48" r="18" class="stroke-session" />
	<circle cx="80" cy="48" r="4" class="fill-session" />
	<path d="M80 30v6M80 60v6M62 48h6M92 48h6" class="stroke-session/70" />
	<path d="M112 36v24" class="stroke-muted/60" stroke-width="4" />
</Art>
