<script lang="ts">
	import { onMount } from 'svelte';
	import BuilderPanel from '#lib/components/BuilderPanel.svelte';
	import CoordReadout from '#lib/components/CoordReadout.svelte';
	import ExplorePanel from '#lib/components/ExplorePanel.svelte';
	import LayerPanel from '#lib/components/LayerPanel.svelte';
	import MapView from '#lib/components/MapView.svelte';
	import { mapState } from '#lib/map/state.svelte.ts';
	import { builder } from '#lib/route/builder.svelte.ts';

	onMount(() => {
		builder.init();
	});

	function onKey(e: KeyboardEvent) {
		// never steal keys from a text field
		const t = e.target as HTMLElement | null;
		if (t?.closest('input, textarea, select, [contenteditable]')) return;
		const mod = e.metaKey || e.ctrlKey;
		if (mod && e.key.toLowerCase() === 'z') {
			e.preventDefault();
			if (e.shiftKey) builder.redo();
			else builder.undo();
			return;
		}
		if (mod || e.altKey || builder.mode !== 'build') return;
		switch (e.key) {
			case 'Escape':
				if (builder.dragging) builder.endDrag(false);
				builder.hoverDist = null;
				break;
			case 'Backspace':
				e.preventDefault();
				builder.removeLast();
				break;
			case 'r':
			case 'R':
				builder.reverse();
				break;
			case 's':
			case 'S':
				e.preventDefault();
				builder.save();
				break;
		}
	}

	// warn before closing the tab on unsaved work
	function beforeUnload(e: BeforeUnloadEvent) {
		if (builder.dirty && builder.route) e.preventDefault();
	}
</script>

<svelte:window onkeydown={onKey} onbeforeunload={beforeUnload} />

<div class="app">
	<aside>
		<header>
			<h1>Gravel Router</h1>
			<div class="modes" role="tablist" aria-label="Mode">
				<button role="tab" aria-selected={builder.mode === 'build'} onclick={() => (builder.mode = 'build')}>Build</button>
				<button role="tab" aria-selected={builder.mode === 'explore'} onclick={() => (builder.mode = 'explore')}>Explore</button>
			</div>
		</header>
		<div class="scroll">
			{#if builder.mode === 'build'}
				<BuilderPanel />
			{:else}
				<ExplorePanel />
			{/if}
		</div>
	</aside>
	<main>
		<MapView />
		<div class="top-left"><LayerPanel showLegend={builder.mode === 'build'} /></div>
		<div class="bottom-left"><CoordReadout /></div>
		{#if mapState.status}
			<div class="status panel" role="status">{mapState.status}</div>
		{:else if mapState.baseMapMissing}
			<div class="status panel" role="status">OS Zoomstack base map not found — check <code>poster_root</code> in config.toml.</div>
		{/if}
	</main>
</div>

<style>
	.app {
		position: fixed;
		inset: 0;
		display: grid;
		grid-template-columns: var(--panel-w) 1fr;
	}
	aside {
		display: flex;
		flex-direction: column;
		min-height: 0;
		background: var(--bg);
		border-right: 1px solid var(--border);
		z-index: 6;
	}
	header {
		display: flex;
		align-items: center;
		justify-content: space-between;
		padding: 10px 12px;
		border-bottom: 1px solid var(--border);
	}
	h1 {
		margin: 0;
		font-size: 15px;
		letter-spacing: -0.01em;
	}
	.modes {
		display: flex;
		padding: 2px;
		border-radius: 6px;
		background: var(--bg-sunken);
	}
	.modes button {
		padding: 3px 12px;
		border: 0;
		border-radius: 4px;
		background: none;
		cursor: pointer;
		color: var(--fg-muted);
	}
	.modes button[aria-selected='true'] {
		background: var(--bg);
		color: var(--fg);
		font-weight: 600;
		box-shadow: 0 0 0 1px var(--border);
	}
	.scroll {
		overflow-y: auto;
		min-height: 0;
		flex: 1;
	}
	main {
		position: relative;
		min-width: 0;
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
		bottom: 10px;
	}
	.status {
		left: 50%;
		top: 10px;
		transform: translateX(-50%);
		padding: 6px 12px;
		white-space: nowrap;
	}
	code {
		font-family: var(--mono);
	}
</style>
