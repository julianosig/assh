<script lang="ts">
	import Icon from '../ui/Icon.svelte';
	import type { Dictionary } from '#lib/i18n/types.ts';
	import Section from '../ui/Section.svelte';

	let { t }: { t: Dictionary } = $props();
</script>

<Section id="security" eyebrow={t.security.eyebrow} title={t.security.title}>
	<ul class="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
		{#each t.security.items as item (item.title)}
			<li class="flex gap-3 rounded-2xl border border-line bg-surface p-5">
				<Icon name={item.icon} class="mt-0.5 size-5 shrink-0 text-session" />
				<div>
					<h3 class="font-semibold">{item.title}</h3>
					<p class="mt-1 text-sm text-muted">{item.text}</p>
				</div>
			</li>
		{/each}
	</ul>
</Section>
