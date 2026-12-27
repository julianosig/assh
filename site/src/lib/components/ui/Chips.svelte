<script lang="ts">
	let { label, items }: { label: string; items: readonly string[] } = $props();
</script>

<!-- A labelled row of mono chips, such as the requirements under the install block. -->
<dl
	class="flex flex-wrap items-center justify-center gap-x-4 gap-y-1.5 font-mono text-[11px] tracking-wider uppercase"
>
	<dt class="text-ink">{label}</dt>
	{#each items as item (item)}
		<dd class="flex items-center gap-1.5 text-muted">
			<span class="size-1 rounded-full bg-accent" aria-hidden="true"></span>{item}
		</dd>
	{/each}
</dl>
