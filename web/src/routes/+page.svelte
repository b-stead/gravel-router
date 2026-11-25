<script lang="ts">
	import CoordReadout from '#lib/components/CoordReadout.svelte';
	import LayerPanel from '#lib/components/LayerPanel.svelte';
	import MapView from '#lib/components/MapView.svelte';
	import { mapState } from '#lib/map/state.svelte.ts';
</script>

<main>
	<MapView />
	<div class="top-left"><LayerPanel /></div>
	<div class="bottom-left"><CoordReadout /></div>
	{#if mapState.status}
		<div class="status panel" role="status">{mapState.status}</div>
	{/if}
</main>

<style>
	main {
		position: fixed;
		inset: 0;
	}
	.top-left,
	.bottom-left,
	.status {
		position: absolute;
		z-index: 5;
	}
	.top-left {
		top: 10px;
		left: 10px;
	}
	.bottom-left {
		left: 10px;
		bottom: 28px;
	}
	.status {
		left: 50%;
		top: 10px;
		transform: translateX(-50%);
		padding: 6px 12px;
	}
</style>
