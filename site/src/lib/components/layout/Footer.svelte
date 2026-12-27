<script lang="ts">
	import { links, site } from '#lib/config.ts';
	import { dictionary, locales, type Locale } from '#lib/i18n/index.ts';
	import type { Dictionary, FooterExtra, FooterLink } from '#lib/i18n/types.ts';
	import HomeLink from '../ui/HomeLink.svelte';
	import Link from '../ui/Link.svelte';
	import Wordmark from './Wordmark.svelte';

	let { locale, t }: { locale: Locale; t: Dictionary } = $props();

	const href: Record<FooterLink | FooterExtra, `https://${string}` | `#${string}`> = {
		features: '#servers',
		install: '#install',
		docs: links.readme,
		releases: links.releases,
		changelog: links.changelog,
		repo: links.repo,
		license: links.license,
		issues: links.issues
	};

	const columns = $derived([
		{ title: t.footer.product, keys: ['features', 'install'] as const },
		{ title: t.footer.developers, keys: ['docs', 'releases', 'changelog'] as const },
		{ title: t.footer.project, keys: ['repo', 'license', 'issues'] as const }
	]);
</script>

<footer class="mt-10 overflow-hidden border-t border-line">
	<div class="mx-auto grid w-[min(72rem,calc(100%-2.5rem))] grid-cols-2 gap-8 pt-14 sm:grid-cols-4">
		{#each columns as column (column.title)}
			<nav aria-label={column.title}>
				<h2 class="font-mono text-xs tracking-widest text-muted uppercase">{column.title}</h2>
				<ul class="mt-4 space-y-2.5 text-sm">
					{#each column.keys as key (key)}
						<li>
							<Link href={href[key]} class="text-muted transition-colors hover:text-ink">
								{t.footer.labels[key]}
							</Link>
						</li>
					{/each}
				</ul>
			</nav>
		{/each}
		<nav aria-label={t.footer.language}>
			<h2 class="font-mono text-xs tracking-widest text-muted uppercase">{t.footer.language}</h2>
			<ul class="mt-4 space-y-2.5 text-sm">
				{#each locales as other (other)}
					<li>
						<HomeLink
							locale={other}
							hreflang={dictionary(other).htmlLang}
							aria-current={other === locale ? 'page' : undefined}
							class={other === locale ? 'text-ink' : 'text-muted transition-colors hover:text-ink'}
						>
							{dictionary(other).languageName}
						</HomeLink>
					</li>
				{/each}
			</ul>
		</nav>
	</div>
	<p
		class="mx-auto mt-12 w-[min(72rem,calc(100%-2.5rem))] border-t border-line pt-6 font-mono text-xs text-muted"
	>
		© {site.year}
		{site.name} · {t.footer.rights}
	</p>
	<Wordmark />
</footer>
