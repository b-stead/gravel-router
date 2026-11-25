<script lang="ts">
	import { builder } from '#lib/route/builder.svelte.ts';
	import { LEGAL_LABELS, LEGAL_ORDER, SURFACE_COLOURS, SURFACE_LABELS, SURFACE_ORDER } from '#lib/route/colours.ts';
	import { fmtDuration, fmtKm, fmtM } from '#lib/route/geo.ts';
	import { ROUTE_COLOURS } from '#lib/route/layer.ts';
	import BreakdownBar from './BreakdownBar.svelte';
	import ElevationProfile from './ElevationProfile.svelte';
	import SavedRoutes from './SavedRoutes.svelte';

	const p = $derived(builder.route?.properties ?? null);
	const profile = $derived(builder.profiles.find((x) => x.id === builder.profile));
	let copied = $state(false);

	const surfaceItems = $derived(
		SURFACE_ORDER.map((k) => ({ key: k, label: SURFACE_LABELS[k], metres: p?.breakdown.by_surface_class[k] ?? 0, colour: SURFACE_COLOURS[k] }))
	);
	const legalItems = $derived(
		LEGAL_ORDER.map((k) => ({ key: k, label: LEGAL_LABELS[k], metres: p?.breakdown.by_rideable[k] ?? 0, colour: ROUTE_COLOURS[k] }))
	);

	async function copy() {
		copied = await builder.copyGeoJson();
		if (copied) setTimeout(() => (copied = false), 1500);
	}
</script>

<div class="builder">
	<label class="field">
		<span>Profile</span>
		<select value={builder.profile} onchange={(e) => builder.setProfile(e.currentTarget.value)} disabled={!builder.routingAvailable}>
			{#each builder.profiles as pr (pr.id)}
				<option value={pr.id}>{pr.name}</option>
			{/each}
		</select>
	</label>
	{#if profile?.description}<p class="hint">{profile.description}</p>{/if}

	<div class="toolbar" role="toolbar" aria-label="Route editing">
		<button onclick={() => builder.undo()} disabled={!builder.canUndo} title="Undo (⌘Z)">Undo</button>
		<button onclick={() => builder.redo()} disabled={!builder.canRedo} title="Redo (⇧⌘Z)">Redo</button>
		<button onclick={() => builder.reverse()} disabled={builder.waypoints.length < 2} title="Reverse the route (R)">Reverse</button>
		<button onclick={() => builder.backToStart()} disabled={builder.waypoints.length < 2} title="Return to the first waypoint">Loop</button>
		<button onclick={() => builder.clear()} disabled={!builder.waypoints.length} title="Remove every waypoint">Clear</button>
	</div>

	{#if builder.profileError}
		<p class="error" role="status">A profile file has an error; using the last good version.<br /><code>{builder.profileError.split('\n')[0]}</code></p>
	{/if}
	{#if builder.error}
		<p class="error" role="alert">{builder.error}</p>
	{/if}

	{#if !builder.waypoints.length}
		<p class="hint start">
			Click the map to place the start, then click again to route. Drag a waypoint to move it, click it to remove it, drag the line to add
			a via point, right-click the line to avoid a section.
		</p>
	{:else if builder.waypoints.length === 1}
		<p class="hint start">
			{#if builder.lone}
				Starting on <b>{builder.lone.name || builder.lone.highway}</b>. Click the map again to route.
			{:else}
				Click the map again to route.
			{/if}
		</p>
	{/if}

	{#if p}
		<div class="stats" class:busy={builder.busy}>
			<div><span>Distance</span><b>{fmtKm(p.distance_m)}</b></div>
			<div><span>Ascent</span><b>{fmtM(p.ascent_m)}</b></div>
			<div><span>Descent</span><b>{fmtM(p.descent_m)}</b></div>
			<div>
				<span>Time at
					<input
						type="number"
						min="3"
						max="60"
						step="1"
						value={builder.speedKmh}
						onchange={(e) => builder.setSpeed(Number(e.currentTarget.value))}
						aria-label="Average speed in km/h"
					/> km/h</span>
				<b>{fmtDuration(p.distance_m / 1000 / builder.speedKmh)}</b>
			</div>
		</div>

		<BreakdownBar title="Surface" items={surfaceItems} />
		<BreakdownBar title="Legal status" items={legalItems} />

		{#if p.warnings.length || builder.avoid.length}
			<ul class="warnings">
				{#each p.warnings as w (w)}
					<li>{w}</li>
				{/each}
				{#if builder.avoid.length}
					<li class="avoid">
						Avoiding {builder.avoid.length} section{builder.avoid.length === 1 ? '' : 's'}
						<button onclick={() => builder.clearAvoid()}>clear</button>
					</li>
				{/if}
			</ul>
		{/if}

		<ElevationProfile />

		<div class="save">
			<input placeholder={builder.defaultName()} bind:value={builder.name} aria-label="Route name" />
			<button class="primary" onclick={() => builder.save()} title="Save (S)">
				{builder.savedId != null && !builder.dirty ? 'Saved' : builder.savedId != null ? 'Update' : 'Save'}
			</button>
		</div>
		<div class="export">
			<button onclick={() => builder.exportGpx()}>Download GPX</button>
			<button onclick={copy}>{copied ? 'Copied' : 'Copy GeoJSON'}</button>
		</div>
	{/if}

	<SavedRoutes />
</div>

<style>
	.builder {
		display: grid;
		gap: 12px;
		padding: 12px;
	}
	.field {
		display: grid;
		grid-template-columns: auto 1fr;
		align-items: center;
		gap: 8px;
	}
	.field span {
		font-size: 11px;
		text-transform: uppercase;
		letter-spacing: 0.05em;
		color: var(--fg-muted);
	}
	select,
	input {
		padding: 5px 6px;
		border: 1px solid var(--border);
		border-radius: 4px;
		background: var(--bg);
		min-width: 0;
	}
	.hint {
		margin: -6px 0 0;
		font-size: 12px;
		color: var(--fg-muted);
	}
	.hint.start {
		margin: 0;
		padding: 8px 10px;
		background: var(--bg-sunken);
		border-radius: 4px;
	}
	.toolbar,
	.export {
		display: flex;
		gap: 4px;
	}
	button {
		padding: 5px 8px;
		border: 1px solid var(--border);
		border-radius: 4px;
		background: var(--bg);
		cursor: pointer;
		flex: 1;
		white-space: nowrap;
	}
	button:hover:not(:disabled) {
		border-color: var(--fg-muted);
	}
	button:disabled {
		opacity: 0.45;
		cursor: default;
	}
	button.primary {
		flex: none;
		background: var(--accent);
		border-color: var(--accent);
		color: #fff;
		font-weight: 600;
		min-width: 68px;
	}
	.error {
		margin: 0;
		padding: 7px 10px;
		border-radius: 4px;
		background: color-mix(in srgb, #c0392b 14%, transparent);
		color: #b03224;
		font-size: 12px;
	}
	@media (prefers-color-scheme: dark) {
		.error {
			color: #ff9d8f;
		}
	}
	.error code {
		font-family: var(--mono);
		font-size: 11px;
		word-break: break-all;
	}
	.stats {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 8px 12px;
		transition: opacity 0.15s;
	}
	.stats.busy {
		opacity: 0.55;
	}
	.stats div {
		display: grid;
	}
	.stats span {
		font-size: 11px;
		color: var(--fg-muted);
	}
	.stats b {
		font-size: 18px;
		font-variant-numeric: tabular-nums;
		line-height: 1.2;
	}
	.stats input {
		width: 40px;
		padding: 0 2px;
		font-size: 11px;
		text-align: right;
	}
	.warnings {
		margin: 0;
		padding: 7px 10px 7px 24px;
		border-radius: 4px;
		background: color-mix(in srgb, var(--uncertain) 16%, transparent);
		font-size: 12px;
	}
	.warnings .avoid {
		list-style: '⊘  ';
	}
	.warnings button {
		padding: 0 5px;
		margin-left: 4px;
		font-size: 11px;
	}
	.save {
		display: flex;
		gap: 4px;
	}
	.save input {
		flex: 1;
	}
</style>
