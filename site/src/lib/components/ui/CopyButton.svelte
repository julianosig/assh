<script lang="ts">
	import Check from '@lucide/svelte/icons/check';
	import Copy from '@lucide/svelte/icons/copy';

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
	class="flex shrink-0 items-center gap-1.5 rounded-lg bg-accent px-3 py-2 font-mono text-xs font-semibold tracking-wider text-paper uppercase transition hover:brightness-110"
>
	{#if status === 'copied'}
		<Check class="size-3.5" aria-hidden="true" />
	{:else}
		<Copy class="size-3.5" aria-hidden="true" />
	{/if}
	<span aria-live="polite">{label}</span>
</button>
