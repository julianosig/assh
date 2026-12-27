<script lang="ts">
	import Icon from '../ui/Icon.svelte';
	import type { Dictionary } from '#lib/i18n/types.ts';
	import Section from '../ui/Section.svelte';

	let { t }: { t: Dictionary } = $props();
	const c = $derived(t.compare);
</script>

<Section id="features" eyebrow={c.eyebrow} title={c.title}>
	<ul class="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
		{#each c.items as item (item.title)}
			<li
				class="rounded-2xl border border-line bg-surface p-5 transition-colors hover:border-accent/50"
			>
				<span class="grid size-10 place-items-center rounded-xl border border-line bg-wash glow">
					<Icon name={item.icon} class="size-5 text-accent" />
				</span>
				<h3 class="mt-4 text-lg font-semibold tracking-tight">{item.title}</h3>
				<dl class="mt-3 space-y-2 text-sm leading-relaxed">
					<div class="flex gap-3">
						<dt class="w-9 shrink-0 font-mono text-xs leading-6 text-muted/70">{c.before}</dt>
						<dd class="text-muted line-through decoration-muted/40">{item.before}</dd>
					</div>
					<div class="flex gap-3">
						<dt class="w-9 shrink-0 font-mono text-xs leading-6 text-accent">{c.after}</dt>
						<dd>{item.after}</dd>
					</div>
				</dl>
			</li>
		{/each}
	</ul>
</Section>
