<script lang="ts">
	import Logo from './Logo.svelte';
</script>

<!-- The full logo, mark and name, large at the foot of the page. -->
<div
	aria-hidden="true"
	class="pointer-events-none mt-16 flex items-center justify-center gap-[0.12em] pb-[0.12em] text-[clamp(4.5rem,24vw,16rem)] leading-[0.85] font-bold tracking-tighter text-ink/90 select-none"
>
	<Logo class="size-[0.82em] shrink-0" />
	<span>ASSH</span>
</div>
