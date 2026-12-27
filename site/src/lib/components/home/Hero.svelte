<script lang="ts">
	import Icon from '../ui/Icon.svelte';
	import Logo from '../layout/Logo.svelte';
	import RotatingWord from './RotatingWord.svelte';
	import type { Dictionary } from '#lib/i18n/types.ts';

	let { t }: { t: Dictionary } = $props();

	// One colour per badge, in the dashboard's order: servers, tunnels, sessions.
	const tones = ['text-server', 'text-tunnel', 'text-session'];
</script>

<section class="relative isolate overflow-hidden px-5 pt-20 pb-10 text-center sm:pt-28">
	<Logo class="mx-auto mb-8 block size-16 sm:size-20" />
	<h1
		class="mx-auto max-w-6xl text-[clamp(2.5rem,7.5vw,5.25rem)] leading-[1.1] font-semibold tracking-tighter text-balance"
	>
		<span class="block">
			<span class="text-muted">{t.hero.before}</span>
			{t.hero.accent}
		</span>
		<span class="mt-2 block">
			<span class="text-muted">{t.hero.lead}</span>
			<span class="block xl:inline"><RotatingWord words={t.hero.words} /></span>
		</span>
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
