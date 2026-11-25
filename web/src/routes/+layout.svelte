<script lang="ts">
	import favicon from '#lib/assets/favicon.svg';
	import 'maplibre-gl/dist/maplibre-gl.css';
	import '../app.css';
	import type { LayoutProps } from './$types';

	let { children }: LayoutProps = $props();
</script>

<svelte:head>
	<title>Gravel Router</title>
	<link rel="icon" href={favicon} />
</svelte:head>

{@render children()}
