<script lang="ts">
	let { class: className = 'size-7' }: { class?: string } = $props();
</script>

<!-- The assh mark: a prompt whose cursor loops back, as a session returns.
     Same paths as src/lib/brand/mark.svg, coloured by the theme. -->
<svg viewBox="0 0 64 64" class={className} aria-hidden="true">
	<path class="fill-ink" d="M4 8h12l20 20-20 20H4l20-20Z" />
	<path class="fill-accent" d="M36 36h12a12 12 0 0 1 0 24H8a4 4 0 0 1 0-8h40a4 4 0 0 0 0-8H36Z" />
</svg>
