<script lang="ts">
	import { setPathsUnpavedOnly } from '#lib/map/paths.ts';
	import { mapState } from '#lib/map/state.svelte.ts';
	import Legend from './Legend.svelte';
</script>

<div class="explore">
	<p class="hint">Browse the off-road network. Hover a way for its name, surface and legal status; click a reserve or point of interest for details.</p>
	{#if mapState.hasPaths}
		<label class="filter">
			<input type="checkbox" checked={mapState.pathsUnpavedOnly} onchange={(e) => setPathsUnpavedOnly(e.currentTarget.checked)} />
			Show only unpaved + rideable
		</label>
		<Legend large />
		<p class="hint small">
			Legal status follows the rules in <code>profiles/legal.toml</code>: England and Wales allow cycling on bridleways and byways but not
			footpaths; Scotland allows responsible access on most paths. Data © OpenStreetMap contributors, and only as good as its tagging.
		</p>
	{:else}
		<p class="hint">The paths layer has not been built yet. Run <code>osm-import</code> and restart the server.</p>
	{/if}
</div>

<style>
	.explore {
		display: grid;
		gap: 14px;
		padding: 12px;
	}
	.hint {
		margin: 0;
		color: var(--fg-muted);
		font-size: 12px;
	}
	.small {
		font-size: 11px;
	}
	.filter {
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 8px 10px;
		border-radius: 4px;
		background: var(--bg-sunken);
		font-weight: 600;
		cursor: pointer;
	}
	.filter input {
		margin: 0;
	}
	code {
		font-family: var(--mono);
		font-size: 0.95em;
	}
</style>
