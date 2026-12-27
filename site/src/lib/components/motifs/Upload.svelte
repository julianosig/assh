<script lang="ts">
	import Art from './Art.svelte';
	import Window from './Window.svelte';
</script>

<Art>
	<Window x={64} w={86} />
	<path d="M10 22h22l8 8v36H10z" class="fill-term stroke-line" />
	<path d="M16 44h18M16 52h12" class="stroke-muted/40" />
	<path d="M44 48h18" class="stroke-accent" stroke-dasharray="3 4" />
	<path d="M74 46h50" class="stroke-tunnel" />
	<path d="M74 60h32" class="stroke-muted/40" />
</Art>
