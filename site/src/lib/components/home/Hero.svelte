<script lang="ts">
	import type { Dictionary } from '#lib/i18n/types.ts';
	import RotatingWord from './RotatingWord.svelte';

	let { t }: { t: Dictionary } = $props();

	// One colour per badge, in the dashboard's order: servers, tunnels, sessions.
	const tones = ['bg-server', 'bg-tunnel', 'bg-session'];
</script>

<section class="relative isolate overflow-hidden px-5 pt-20 pb-10 text-center sm:pt-28">
	<div class="absolute inset-0 -z-10 grid-fade opacity-60"></div>
	<div class="absolute inset-x-0 top-0 -z-10 h-96 glow"></div>
	<h1
		class="mx-auto max-w-4xl text-[clamp(2.1rem,8.5vw,3.75rem)] leading-[1.08] font-semibold tracking-tight text-balance"
	>
		{t.hero.before}
		<RotatingWord words={t.hero.words} />
	</h1>
	<ul
		class="mx-auto mt-8 flex max-w-3xl flex-wrap items-center justify-center gap-x-5 gap-y-2 text-sm sm:text-base"
	>
		{#each t.hero.badges as badge, i (badge.strong)}
			<li class="flex items-center gap-2">
				<span class={['size-2.5 rounded-[3px]', tones[i % tones.length]]}></span>
				<strong class="font-semibold">{badge.strong}</strong>
				<span class="text-muted">{badge.rest}</span>
			</li>
		{/each}
	</ul>
	<p class="mx-auto mt-7 max-w-2xl text-base leading-relaxed text-pretty text-muted sm:text-lg">
		{t.hero.summary}
	</p>
</section>
