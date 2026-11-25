<script lang="ts">
	import { setOverlay, setPoi } from '#lib/map/overlays.ts';
	import { mapState, OVERLAYS, STYLE_NAMES, type OverlayId } from '#lib/map/state.svelte.ts';

	const overlayIds = Object.keys(OVERLAYS) as OverlayId[];
</script>

<div class="layers panel">
	<h4>Base map</h4>
	{#each STYLE_NAMES as name (name)}
		<label><input type="radio" name="style" value={name} bind:group={mapState.style} /> {name}</label>
	{/each}

	<h4>Overlays</h4>
	{#each overlayIds as id (id)}
		<label class:missing={id === 'paths' && !mapState.hasPaths} title={id === 'paths' && !mapState.hasPaths ? 'Run osm-import to build the paths layer' : undefined}>
			<input type="checkbox" checked={mapState.overlays[id]} onchange={(e) => setOverlay(id, e.currentTarget.checked)} />
			<span class="sw" style:background={OVERLAYS[id][1]}></span>
			{OVERLAYS[id][0]}
		</label>
	{/each}

	{#if Object.keys(mapState.poiConfig).length}
		<h4>Points of interest</h4>
		{#each Object.entries(mapState.poiConfig) as [id, cfg] (id)}
			<label>
				<input type="checkbox" checked={mapState.poiOn[id]} onchange={(e) => setPoi(id, e.currentTarget.checked)} />
				<span class="sw round" style:background={cfg.colour}></span>
				{cfg.title}
				<span class="count">({mapState.poiCount[id] ?? 0})</span>
			</label>
		{/each}
	{/if}
</div>

<style>
	.layers {
		padding: 10px 12px;
		min-width: 200px;
		max-height: calc(100vh - 40px);
		overflow: auto;
	}
	h4 {
		margin: 8px 0 4px;
		font-size: 11px;
		text-transform: uppercase;
		letter-spacing: 0.05em;
		color: var(--fg-muted);
	}
	h4:first-child {
		margin-top: 0;
	}
	label {
		display: flex;
		align-items: center;
		gap: 6px;
		padding: 2px 0;
		cursor: pointer;
		white-space: nowrap;
	}
	input {
		margin: 0;
	}
	.sw {
		width: 10px;
		height: 10px;
		border-radius: 2px;
		flex: none;
	}
	.sw.round {
		border-radius: 50%;
	}
	.missing {
		opacity: 0.5;
	}
	.count {
		color: var(--fg-muted);
	}
</style>
