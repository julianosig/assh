<script lang="ts">
	let { class: className = 'size-7' }: { class?: string } = $props();
</script>

<!-- A prompt chevron and cursor: the mark of a terminal that stays. -->
<svg viewBox="0 0 32 32" class={className} aria-hidden="true">
	<rect x="1.5" y="3.5" width="29" height="25" rx="6" class="fill-surface stroke-line" />
	<path
		d="m8 11 6 5-6 5"
		class="fill-none stroke-accent"
		stroke-width="2.6"
		stroke-linecap="round"
		stroke-linejoin="round"
	/>
	<rect x="16" y="19" width="8" height="2.6" rx="1.3" class="animate-blink fill-session" />
</svg>
