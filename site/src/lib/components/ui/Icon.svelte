<script lang="ts">
	import type { ClassValue } from 'svelte/elements';
	import { icons, type IconName } from '#lib/icons.ts';

	let { name, class: className }: { name: IconName; class?: ClassValue } = $props();
	const Glyph = $derived(icons[name]);
</script>

<!-- Decorative: the text beside it always says the same thing. -->
<Glyph class={className} aria-hidden="true" />
