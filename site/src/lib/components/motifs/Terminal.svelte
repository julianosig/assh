<script lang="ts">
	import Art from './Art.svelte';
	import Window from './Window.svelte';
</script>

<Art>
	<Window />
	<path d="m32 40 8 6-8 6" class="stroke-accent" />
	<path d="M46 52h40M32 66h60M32 76h36" class="stroke-muted/40" />
	<rect x="90" y="48" width="10" height="5" rx="1" class="animate-blink fill-session" />
</Art>
