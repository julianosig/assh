<script lang="ts">
	import type { Snippet } from 'svelte';
	import type { HTMLAnchorAttributes } from 'svelte/elements';

	/** Only absolute or in-page addresses: routes go through resolve() instead. */
	type Props = Omit<HTMLAnchorAttributes, 'href'> & {
		href: `https://${string}` | `#${string}`;
		children: Snippet;
	};

	let { href, children, ...rest }: Props = $props();
</script>

<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- the type above admits no route -->
<a {href} {...rest}>{@render children()}</a>
