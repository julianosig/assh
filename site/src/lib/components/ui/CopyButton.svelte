<script lang="ts">
	let { text, labels }: { text: string; labels: { copy: string; copied: string; failed: string } } =
		$props();

	let status = $state<'idle' | 'copied' | 'failed'>('idle');
	let timer: ReturnType<typeof setTimeout> | undefined;

	async function copy() {
		try {
			await navigator.clipboard.writeText(text);
			status = 'copied';
		} catch {
			status = 'failed';
		}
		clearTimeout(timer);
		timer = setTimeout(() => (status = 'idle'), 2000);
	}

	const label = $derived(status === 'idle' ? labels.copy : labels[status]);
</script>

<button
	type="button"
	onclick={copy}
	class="flex shrink-0 items-center gap-1.5 self-end rounded-lg bg-accent px-3 py-1.5 font-mono text-xs font-semibold tracking-wider text-paper uppercase transition hover:brightness-110 sm:self-auto"
>
	<svg
		viewBox="0 0 16 16"
		class="size-3.5 fill-none stroke-current"
		stroke-width="1.6"
		aria-hidden="true"
	>
		{#if status === 'copied'}
			<path d="m3 8.5 3 3 7-7" stroke-linecap="round" stroke-linejoin="round" />
		{:else}
			<rect x="5" y="5" width="8.5" height="8.5" rx="1.5" />
			<path d="M3 10.5V4a1.5 1.5 0 0 1 1.5-1.5H11" />
		{/if}
	</svg>
	<span aria-live="polite">{label}</span>
</button>
