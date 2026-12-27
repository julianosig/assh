<script lang="ts">
	import { stack } from '#lib/config.ts';
	import type { Dictionary } from '#lib/i18n/types.ts';
	import Chips from '../ui/Chips.svelte';

	let { t }: { t: Dictionary } = $props();
	const r = $derived(t.requirements);
</script>

<div class="mx-auto mt-8 flex max-w-4xl flex-col items-center gap-3 px-5 pb-20">
	<Chips label={r.client} items={r.clientItems} />
	<Chips label={r.server} items={r.serverItems} />
	<Chips label={r.builtWith} items={stack} />
</div>
