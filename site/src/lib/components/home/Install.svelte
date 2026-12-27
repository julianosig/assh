<script lang="ts">
	import type { Dictionary } from '#lib/i18n/types.ts';
	import { commands, platforms, type Platform } from '#lib/install.ts';
	import CopyButton from '../ui/CopyButton.svelte';

	let { t }: { t: Dictionary } = $props();
	let active = $state<Platform>('macos');
	const lines = $derived(commands(active));

	/** Arrow keys move between tabs, as the ARIA tabs pattern expects. */
	function onkeydown(event: KeyboardEvent) {
		const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
		if (!step) return;
		const next =
			platforms[(platforms.indexOf(active) + step + platforms.length) % platforms.length];
		if (next) active = next;
		document.getElementById(`tab-${active}`)?.focus();
	}
</script>

<section
	id="install"
	aria-label={t.install.heading}
	class="mx-auto w-[min(60rem,calc(100%-2.5rem))]"
>
	<div class="overflow-hidden rounded-2xl border border-line bg-term shadow-2xl shadow-accent/5">
		<div class="flex items-center gap-3 border-b border-line px-3 py-2">
			<span class="hidden gap-1.5 sm:flex" aria-hidden="true">
				{#each [0, 1, 2] as dot (dot)}<span class="size-2.5 rounded-full bg-line"></span>{/each}
			</span>
			<div
				role="tablist"
				tabindex="-1"
				aria-label={t.install.heading}
				class="flex gap-1"
				{onkeydown}
			>
				{#each platforms as platform (platform)}
					<button
						id="tab-{platform}"
						role="tab"
						type="button"
						aria-selected={active === platform}
						aria-controls="install-panel"
						tabindex={active === platform ? 0 : -1}
						onclick={() => (active = platform)}
						class={[
							'rounded-md px-2.5 py-1 font-mono text-[11px] font-semibold tracking-wider uppercase transition-colors',
							active === platform
								? 'border border-line bg-wash text-ink'
								: 'text-muted hover:text-ink'
						]}
					>
						{t.install.tabs[platform]}
					</button>
				{/each}
			</div>
			<span
				class="ml-auto hidden font-mono text-[11px] tracking-wider text-muted uppercase sm:block"
			>
				{t.install.targets}
			</span>
		</div>
		<div
			id="install-panel"
			role="tabpanel"
			aria-labelledby="tab-{active}"
			class="flex flex-col-reverse gap-3 p-4 sm:flex-row sm:items-start"
		>
			<pre class="min-w-0 flex-1 overflow-x-auto font-mono text-[13px] leading-6"><code
					>{#each lines as line, i (i)}<span class="block"
							><span class="text-accent select-none" aria-hidden="true"
								>{i === 0 ? '›' : ' '}&nbsp;</span
							>{line}</span
						>{/each}</code
				></pre>
			<CopyButton text={lines.join('\n')} labels={t.install} />
		</div>
		<p class="border-t border-line px-4 py-2.5 text-sm text-muted">{t.install.notes[active]}</p>
	</div>
</section>
