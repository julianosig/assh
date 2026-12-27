<script lang="ts">
	import { installCommand, links } from '#lib/config.ts';
	import type { Dictionary } from '#lib/i18n/types.ts';
	import CopyButton from '../ui/CopyButton.svelte';
	import GitHub from '../ui/GitHub.svelte';
	import Link from '../ui/Link.svelte';

	let { t }: { t: Dictionary } = $props();
</script>

<section
	id="install"
	aria-label={t.install.heading}
	class="mx-auto w-[min(44rem,calc(100%-2.5rem))]"
>
	<div
		class="flex items-center gap-3 rounded-2xl border border-line bg-term py-2.5 pr-2.5 pl-4 shadow-2xl shadow-accent/5"
	>
		<span class="font-mono text-accent select-none" aria-hidden="true">$</span>
		<code class="min-w-0 flex-1 overflow-x-auto font-mono text-sm whitespace-nowrap sm:text-[15px]">
			{installCommand}
		</code>
		<CopyButton text={installCommand} labels={t.install} />
	</div>
	<p class="mt-4 flex flex-wrap items-center justify-center gap-x-4 gap-y-1 text-sm text-muted">
		<span>{t.install.caption}</span>
		<Link
			href={links.repo}
			class="flex items-center gap-1.5 text-ink transition-colors hover:text-accent"
		>
			<GitHub />{t.install.source}
		</Link>
	</p>
</section>
