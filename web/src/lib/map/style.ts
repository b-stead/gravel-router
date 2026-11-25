import type { StyleSpecification } from 'maplibre-gl';
import type { StyleName } from './state.svelte';

/** Load an OS Zoomstack GL style and repoint its tiles, glyphs and sprite at the local server. */
export async function loadStyle(name: StyleName): Promise<StyleSpecification> {
	const origin = location.origin;
	const res = await fetch(`/assets/styles/${name.toLowerCase()}.json`).catch(() => null);
	const tiles = res?.ok ? await fetch('/tiles/zoomstack.json').catch(() => null) : null;
	if (!res?.ok || !tiles?.ok) return fallbackStyle(name);
	const s = (await res.json()) as StyleSpecification;
	s.sources = { composite: { type: 'vector', url: `${origin}/tiles/zoomstack.json` } };
	s.glyphs = `${origin}/assets/fonts/{fontstack}/{range}.pbf?v=1`;
	s.sprite = `${origin}/assets/sprites/sprites`;
	for (const l of s.layers) {
		// the OS styles name a fallback font we do not ship
		const layout = (l as { layout?: Record<string, unknown> }).layout;
		const f = layout?.['text-font'];
		if (Array.isArray(f)) {
			layout!['text-font'] = f.map((x) => (x === 'Arial Unicode MS Regular' ? 'Open Sans Regular' : x));
		}
	}
	return s;
}

/**
 * A plain background, used when the OS Zoomstack assets are not installed (CI, or a fresh
 * checkout). Paths, routing and the route builder all still work on top of it.
 */
export function fallbackStyle(name: StyleName): StyleSpecification {
	const dark = name === 'Night';
	return {
		version: 8,
		name: 'fallback',
		glyphs: `${location.origin}/assets/fonts/{fontstack}/{range}.pbf?v=1`,
		sources: {},
		layers: [{ id: 'background', type: 'background', paint: { 'background-color': dark ? '#1d2327' : '#eef0e8' } }]
	};
}
