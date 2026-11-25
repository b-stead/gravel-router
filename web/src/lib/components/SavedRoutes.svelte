<script lang="ts">
	import { mapState } from '#lib/map/state.svelte.ts';
	import { builder } from '#lib/route/builder.svelte.ts';
	import { bounds, fmtKm, parseTrackFile } from '#lib/route/geo.ts';

	let renaming = $state<number | null>(null);
	let draft = $state('');
	let fileInput: HTMLInputElement;
	let importError = $state<string | null>(null);

	function fit(coords: number[][] | undefined) {
		const b = coords && bounds(coords);
		if (b) mapState.map?.fitBounds(b, { padding: 60, maxZoom: 15, duration: 600 });
	}

	async function open(id: number) {
		if (builder.dirty && builder.route && !confirm('Discard the unsaved changes to the current route?')) return;
		const r = await builder.load(id);
		fit(r?.geometry.coordinates);
	}

	async function commitRename(id: number) {
		const name = draft;
		renaming = null;
		await builder.rename(id, name);
	}

	async function onFile(e: Event) {
		const input = e.currentTarget as HTMLInputElement;
		const file = input.files?.[0];
		input.value = '';
		if (!file) return;
		importError = null;
		try {
			const track = parseTrackFile(file.name, await file.text());
			await builder.setImported(track);
			fit(track.coordinates);
		} catch (err) {
			importError = `${file.name}: ${(err as Error).message}`;
		}
	}

	const date = (secs: number) => new Date(secs * 1000).toLocaleDateString('en-GB', { day: 'numeric', month: 'short' });
</script>

<section>
	<h4>Saved routes</h4>
	{#if builder.saved.length}
		<ul>
			{#each builder.saved as r (r.id)}
				<li class:current={r.id === builder.savedId}>
					{#if renaming === r.id}
						<!-- svelte-ignore a11y_autofocus -->
						<input
							class="rename"
							bind:value={draft}
							autofocus
							onblur={() => commitRename(r.id)}
							onkeydown={(e) => {
								if (e.key === 'Enter') commitRename(r.id);
								if (e.key === 'Escape') renaming = null;
							}}
						/>
					{:else}
						<button class="open" onclick={() => open(r.id)} title="Open this route">
							<span class="name">{r.name}</span>
							<span class="meta">{fmtKm(r.distance_m)} · {Math.round(r.ascent_m)} m ↑ · {date(r.updated)}</span>
						</button>
						<span class="actions">
							<button title="Rename" aria-label="Rename {r.name}" onclick={() => ((renaming = r.id), (draft = r.name))}>✎</button>
							<button title="Duplicate" aria-label="Duplicate {r.name}" onclick={() => builder.duplicate(r.id)}>⧉</button>
							<button title="Download GPX" aria-label="Download GPX of {r.name}" onclick={() => (location.href = `/api/routes/${r.id}.gpx`)}>↓</button>
							<button title="Delete" aria-label="Delete {r.name}" onclick={() => confirm(`Delete “${r.name}”?`) && builder.remove(r.id)}>✕</button>
						</span>
					{/if}
				</li>
			{/each}
		</ul>
	{:else}
		<p class="empty">Nothing saved yet.</p>
	{/if}

	<h4 class="gap">Reference track</h4>
	{#if builder.imported}
		<div class="imported">
			<i></i>
			<span class="name">{builder.imported.name}</span>
			<span class="meta">
				{fmtKm(builder.imported.distance_m)}{builder.imported.ascent_m != null ? ` · ${Math.round(builder.imported.ascent_m)} m ↑` : ''}
			</span>
			<button title="Remove from the map" aria-label="Remove reference track" onclick={() => builder.setImported(null)}>✕</button>
		</div>
	{/if}
	<button class="import" onclick={() => fileInput.click()}>Show a GPX or GeoJSON file…</button>
	<input bind:this={fileInput} type="file" accept=".gpx,.geojson,.json,application/gpx+xml,application/geo+json" hidden onchange={onFile} />
	{#if importError}<p class="error">{importError}</p>{/if}
</section>

<style>
	h4 {
		margin: 0 0 4px;
		font-size: 11px;
		text-transform: uppercase;
		letter-spacing: 0.05em;
		color: var(--fg-muted);
	}
	h4.gap {
		margin-top: 12px;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	li {
		display: flex;
		align-items: center;
		border-radius: 4px;
	}
	li:hover,
	li.current {
		background: var(--bg-sunken);
	}
	li.current .name {
		color: var(--accent);
	}
	button {
		border: 0;
		background: none;
		cursor: pointer;
		padding: 0;
	}
	.open {
		flex: 1;
		min-width: 0;
		text-align: left;
		padding: 4px 6px;
		display: grid;
	}
	.name {
		font-weight: 600;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.meta {
		font-size: 11px;
		color: var(--fg-muted);
		font-variant-numeric: tabular-nums;
	}
	.actions {
		display: none;
		padding-right: 4px;
	}
	li:hover .actions,
	li:focus-within .actions {
		display: flex;
	}
	.actions button {
		width: 22px;
		height: 22px;
		border-radius: 4px;
		color: var(--fg-muted);
	}
	.actions button:hover {
		background: var(--border);
		color: var(--fg);
	}
	.rename {
		flex: 1;
		margin: 3px;
		padding: 3px 5px;
		border: 1px solid var(--accent);
		border-radius: 4px;
		background: var(--bg);
	}
	.empty,
	.error {
		margin: 0;
		font-size: 12px;
		color: var(--fg-muted);
	}
	.error {
		color: #c0392b;
		margin-top: 4px;
	}
	.imported {
		display: grid;
		grid-template-columns: 14px 1fr auto 22px;
		align-items: center;
		gap: 6px;
		margin-bottom: 6px;
	}
	.imported i {
		height: 3px;
		border-top: 3px dashed #1f6feb;
	}
	.import {
		width: 100%;
		padding: 6px;
		border: 1px dashed var(--border);
		border-radius: 4px;
		color: var(--fg-muted);
	}
	.import:hover {
		color: var(--fg);
		border-color: var(--fg-muted);
	}
</style>
