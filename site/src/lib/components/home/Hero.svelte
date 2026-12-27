<script lang="ts">
	import Icon from '../ui/Icon.svelte';
	import type { Dictionary } from '#lib/i18n/types.ts';

	let { t }: { t: Dictionary } = $props();

	// One colour per badge, in the dashboard's order: servers, tunnels, sessions.
	const tones = ['text-server', 'text-tunnel', 'text-session'];
</script>

<section class="relative isolate overflow-hidden px-5 pt-20 pb-10 text-center sm:pt-28">
	<div class="absolute inset-0 -z-10 grid-fade opacity-60"></div>
	<div class="absolute inset-x-0 top-0 -z-10 h-96 glow"></div>
	<h1 class="text-[clamp(3rem,12vw,6.5rem)] leading-none font-semibold tracking-tighter">
		<span class="text-muted">{t.hero.before}</span>
		<span class="border-b-[6px] border-accent">{t.hero.accent}</span>
	</h1>
	<p class="mx-auto mt-8 max-w-2xl text-lg leading-relaxed text-pretty text-muted sm:text-xl">
		{t.hero.summary}
	</p>
	<ul
		class="mx-auto mt-7 flex max-w-3xl flex-wrap items-center justify-center gap-x-6 gap-y-2 text-sm sm:text-base"
	>
		{#each t.hero.badges as badge, i (badge.strong)}
			<li class="flex items-center gap-2">
				<Icon name={badge.icon} class={['size-4', tones[i % tones.length]]} />
				<strong class="font-semibold">{badge.strong}</strong>
				<span class="text-muted">{badge.rest}</span>
			</li>
		{/each}
	</ul>
</section>
