<script lang="ts">
	import type { Feature } from '#lib/i18n/types.ts';
	import { art } from '../motifs/index.ts';

	// A repeat only fills the loop: screen readers skip it, and so does a
	// visitor who asked for less motion, since the row then stands still.
	let { item, repeat = false }: { item: Feature; repeat?: boolean } = $props();
	const Art = $derived(art[item.motif]);
</script>

<li
	aria-hidden={repeat || undefined}
	class="w-[17rem] shrink-0 rounded-2xl border border-line bg-surface p-6 sm:w-[20rem] {repeat
		? 'motion-reduce:hidden'
		: ''}"
>
	<div class="flex h-28 items-center justify-center rounded-xl bg-wash/60">
		<Art />
	</div>
	<h3 class="mt-5 text-lg font-semibold tracking-tight">{item.title}</h3>
	<p class="mt-1.5 text-sm leading-relaxed text-pretty text-muted">{item.text}</p>
</li>
