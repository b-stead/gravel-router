<script lang="ts">
	import { RIDEABLE_COLOURS } from '#lib/map/paths.ts';

	let { large = false }: { large?: boolean } = $props();
</script>

<div class="legend" class:large>
	<div class="group">
		<h4>Can I ride it?</h4>
		<div><svg viewBox="0 0 34 8"><line x1="1" y1="4" x2="33" y2="4" stroke={RIDEABLE_COLOURS.allowed} stroke-width="3" stroke-linecap="round" /></svg>
			<span><b>Yes</b>{#if large} — bridleway, byway, cycleway, or cycling explicitly permitted{/if}</span></div>
		<div><svg viewBox="0 0 34 8"><line x1="1" y1="4" x2="33" y2="4" stroke={RIDEABLE_COLOURS.uncertain} stroke-width="3" stroke-linecap="round" /></svg>
			<span><b>Uncertain</b>{#if large} — a track or path with no recorded status; may be private{/if}</span></div>
		<div><svg viewBox="0 0 34 8"><line x1="1" y1="4" x2="33" y2="4" stroke={RIDEABLE_COLOURS.no} stroke-width="2.4" stroke-dasharray="5 4" /></svg>
			<span><b>No</b>{#if large} — footpath, private, or cycling prohibited (shown from zoom 12){/if}</span></div>
	</div>
	<div class="group">
		<h4>Surface</h4>
		<div><svg viewBox="0 0 34 8"><line x1="1" y1="4" x2="33" y2="4" stroke="#1f3d21" stroke-width="6" stroke-linecap="round" opacity=".55" /><line x1="1" y1="4" x2="33" y2="4" stroke={RIDEABLE_COLOURS.allowed} stroke-width="3" stroke-linecap="round" /></svg>
			<span><b>Paved</b>{#if large} — solid edge{/if}</span></div>
		<div><svg viewBox="0 0 34 8"><line x1="2" y1="4" x2="33" y2="4" stroke="#1f3d21" stroke-width="6" stroke-linecap="round" stroke-dasharray="0 5" /><line x1="1" y1="4" x2="33" y2="4" stroke={RIDEABLE_COLOURS.allowed} stroke-width="3" stroke-linecap="round" /></svg>
			<span><b>Gravel</b>{#if large} — dotted edge{/if}</span></div>
		<div><svg viewBox="0 0 34 8"><line x1="1" y1="4" x2="33" y2="4" stroke={RIDEABLE_COLOURS.allowed} stroke-width="3" stroke-linecap="round" /></svg>
			<span><b>Unpaved</b>{#if large} — dirt, grass, ground{/if}</span></div>
		<div><svg viewBox="0 0 34 8"><line x1="1" y1="4" x2="33" y2="4" stroke={RIDEABLE_COLOURS.allowed} stroke-width="3" stroke-linecap="round" opacity=".5" /></svg>
			<span><b>Not recorded</b>{#if large} — fainter line{/if}</span></div>
	</div>
</div>

<style>
	.legend {
		display: grid;
		gap: 8px;
	}
	.legend:not(.large) {
		grid-template-columns: 1fr 1fr;
	}
	h4 {
		margin: 0 0 3px;
		font-size: 11px;
		text-transform: uppercase;
		letter-spacing: 0.05em;
		color: var(--fg-muted);
	}
	.group > div {
		display: grid;
		grid-template-columns: 34px 1fr;
		align-items: center;
		gap: 8px;
		padding: 1px 0;
		font-size: 12px;
	}
	.large .group > div {
		padding: 3px 0;
		font-size: 13px;
		align-items: start;
	}
	.large svg {
		margin-top: 5px;
	}
	svg {
		width: 34px;
		height: 8px;
	}
	b {
		font-weight: 600;
	}
	.legend:not(.large) b {
		font-weight: 400;
	}
</style>
