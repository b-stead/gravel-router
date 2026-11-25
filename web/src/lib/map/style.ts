import type { StyleSpecification } from 'maplibre-gl';
import type { StyleName } from './state.svelte';

/** Load an OS Zoomstack GL style and repoint its tiles, glyphs and sprite at the local server. */
export async function loadStyle(name: StyleName): Promise<StyleSpecification> {
	const origin = location.origin;
	const res = await fetch(`/assets/styles/${name.toLowerCase()}.json`);
	if (!res.ok) throw new Error(`style ${name}: ${res.status}`);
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
