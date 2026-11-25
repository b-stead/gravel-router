<script lang="ts">
	import { mapState } from '#lib/map/state.svelte.ts';

	const c = $derived(mapState.cursor);
</script>

<div class="coords panel">
	{#if c}
		<span>{c.lat.toFixed(5)}, {c.lon.toFixed(5)}</span>
		<span>E {Math.round(c.easting)} N {Math.round(c.northing)}</span>
		{#if c.gridRef}<span>{c.gridRef}</span>{/if}
		<span>z{mapState.zoom.toFixed(1)}</span>
		{#if mapState.elevation != null}<span>{Math.round(mapState.elevation)} m</span>{/if}
	{:else}
		<span>move the mouse over the map</span>
	{/if}
</div>

<style>
	.coords {
		display: flex;
		gap: 14px;
		padding: 5px 9px;
		font-family: var(--mono);
		font-size: 12px;
		white-space: nowrap;
	}
</style>
