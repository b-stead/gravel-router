// Everything drawn on top of the OS base style that is not route- or path-related:
// relief raster, national parks, nature reserves, borders and POI layers.

import type { ExpressionSpecification, Map as MlMap } from 'maplibre-gl';
import type GeoJSON from 'geojson';
import { poiImage } from './icons';
import { addPaths, setPathsVisible } from './paths';
import { mapState, type OverlayId, type PoiConfig } from './state.svelte';

type FC = GeoJSON.FeatureCollection;
const cache = new Map<string, Promise<FC | null>>();

function geo(name: string): Promise<FC | null> {
	if (!cache.has(name)) {
		cache.set(
			name,
			fetch(`/data/${name}.geojson`)
				.then((r) => (r.ok ? r.json() : null))
				.catch(() => null)
		);
	}
	return cache.get(name)!;
}

const layerIds = (map: MlMap) => map.getStyle().layers.map((l) => l.id);

/** Relief sits above the OS land/sea fills and below everything else. */
function firstLayerAfterSea(map: MlMap): string | undefined {
	const ids = layerIds(map);
	const i = ids.indexOf('sea');
	return i >= 0 ? ids[i + 1] : undefined;
}

function firstSymbolLayer(map: MlMap): string | undefined {
	return map.getStyle().layers.find((l) => l.type === 'symbol')?.id;
}

function centroid(f: GeoJSON.Feature): [number, number] {
	const g = f.geometry as GeoJSON.Polygon | GeoJSON.MultiPolygon;
	const ring =
		g.type === 'Polygon'
			? g.coordinates[0]
			: g.coordinates.slice().sort((a, b) => b[0].length - a[0].length)[0][0];
	let x = 0;
	let y = 0;
	for (const c of ring) {
		x += c[0];
		y += c[1];
	}
	return [x / ring.length, y / ring.length];
}

const SUFFIXES = ['', '-fill', '-line', '-pts'];
export const overlayLayerIds = (k: string) => SUFFIXES.map((s) => `ov-${k}${s}`);
export const poiLayerId = (k: string) => `pin-${k}`;

function setVisible(map: MlMap, ids: string[], on: boolean) {
	for (const id of ids) {
		if (map.getLayer(id)) map.setLayoutProperty(id, 'visibility', on ? 'visible' : 'none');
	}
}

export function setOverlay(id: OverlayId, on: boolean) {
	if (id === 'paths') return setPathsVisible(on);
	mapState.overlays[id] = on;
	if (mapState.map) setVisible(mapState.map, overlayLayerIds(id), on);
}

export function setPoi(id: string, on: boolean) {
	mapState.poiOn[id] = on;
	if (mapState.map) setVisible(mapState.map, [poiLayerId(id)], on);
}

/** (Re)build all overlay layers; called on every `style.load` because setStyle wipes them. */
export async function addOverlays(map: MlMap): Promise<void> {
	const vis = (k: OverlayId) => ({ visibility: mapState.overlays[k] ? 'visible' : 'none' }) as const;
	// A style switch while we are awaiting data invalidates this pass.
	const style = mapState.style;
	const stale = () => mapState.style !== style || mapState.map !== map;

	// The OS styles paint sea polygons over a land-coloured background, so outside their data extent
	// everything looks like land. Swap: sea-coloured background, and our own GB land polygon
	// underneath everything at low zoom.
	const bg = map.getLayer('background') && map.getPaintProperty('background', 'background-color');
	const sea = map.getLayer('sea') && map.getPaintProperty('sea', 'fill-color');
	if (typeof bg === 'string' && typeof sea === 'string') {
		map.setPaintProperty('background', 'background-color', ['interpolate', ['linear'], ['zoom'], 8.5, sea, 9, bg]);
		const land = await geo('land');
		if (stale()) return;
		if (land) {
			if (!map.getSource('land')) map.addSource('land', { type: 'geojson', data: land });
			map.addLayer(
				{ id: 'ov-land', type: 'fill', source: 'land', maxzoom: 9, paint: { 'fill-color': bg, 'fill-antialias': false } },
				layerIds(map).includes('sea shadow') ? 'sea shadow' : 'sea'
			);
		}
	}

	if (!map.getSource('relief')) {
		map.addSource('relief', {
			type: 'raster',
			tiles: [`${location.origin}/tiles/relief/{z}/{x}/{y}.png`],
			tileSize: 256,
			minzoom: 5,
			maxzoom: 11
		});
	}
	map.addLayer(
		{
			id: 'ov-relief',
			type: 'raster',
			source: 'relief',
			maxzoom: 13,
			paint: {
				'raster-opacity': ['interpolate', ['linear'], ['zoom'], 10, 0.9, 11.5, 0.5, 13, 0],
				'raster-fade-duration': 0
			},
			layout: vis('relief')
		},
		firstLayerAfterSea(map)
	);

	const [np, nnr, bd] = await Promise.all([geo('national_parks'), geo('nnr'), geo('boundaries')]);
	if (stale()) return;
	const before = firstSymbolLayer(map);

	if (np) {
		map.addSource('national_parks', { type: 'geojson', data: np });
		map.addLayer(
			{ id: 'ov-national_parks-fill', type: 'fill', source: 'national_parks', layout: vis('national_parks'), paint: { 'fill-color': '#338c40', 'fill-opacity': 0.08 } },
			before
		);
		map.addLayer(
			{
				id: 'ov-national_parks',
				type: 'line',
				source: 'national_parks',
				layout: vis('national_parks'),
				paint: { 'line-color': '#2e7d32', 'line-width': ['interpolate', ['linear'], ['zoom'], 5, 1.2, 12, 3] }
			},
			before
		);
	}
	if (nnr) {
		map.addSource('nnr', { type: 'geojson', data: nnr });
		map.addLayer(
			{ id: 'ov-nnr', type: 'fill', source: 'nnr', layout: vis('nnr'), paint: { 'fill-color': '#d9591a', 'fill-opacity': 0.35, 'fill-outline-color': '#b5500f' } },
			before
		);
		map.addLayer(
			{ id: 'ov-nnr-line', type: 'line', source: 'nnr', layout: vis('nnr'), paint: { 'line-color': '#b5500f', 'line-width': 1 } },
			before
		);
		// small reserves get a dot so they can be found when zoomed out
		map.addSource('nnr-pts', {
			type: 'geojson',
			data: {
				type: 'FeatureCollection',
				features: nnr.features
					.filter((f) => (f.properties?.area_km2 ?? 0) < 5)
					.map((f) => ({ type: 'Feature', properties: f.properties, geometry: { type: 'Point', coordinates: centroid(f) } }))
			}
		});
		map.addLayer({
			id: 'ov-nnr-pts',
			type: 'circle',
			source: 'nnr-pts',
			layout: vis('nnr'),
			maxzoom: 11,
			paint: { 'circle-radius': 4, 'circle-color': '#d9640f', 'circle-stroke-color': '#fff', 'circle-stroke-width': 1 }
		});
	}
	if (bd) {
		map.addSource('boundaries', { type: 'geojson', data: bd });
		map.addLayer({
			id: 'ov-boundaries',
			type: 'line',
			source: 'boundaries',
			layout: vis('boundaries'),
			paint: { 'line-color': '#5a5a5a', 'line-width': 2, 'line-dasharray': [4, 2] }
		});
	}
	const hasPaths = await addPaths(map);
	if (stale()) return;
	mapState.hasPaths = hasPaths;
	await addPois(map, stale);
}

let poiConfigLoaded: Promise<Record<string, PoiConfig>> | null = null;

async function addPois(map: MlMap, stale: () => boolean) {
	poiConfigLoaded ??= fetch('/data/poi_layers.json')
		.then((r) => (r.ok ? r.json() : {}))
		.catch(() => ({}));
	const cfg = await poiConfigLoaded;
	if (stale()) return;
	if (!Object.keys(mapState.poiConfig).length) {
		mapState.poiConfig = cfg;
		for (const k of Object.keys(cfg)) mapState.poiOn[k] = true;
	}

	for (const [name, c] of Object.entries(cfg)) {
		const gj = await geo(`poi_${name}`);
		if (stale()) return;
		if (!gj) continue;
		mapState.poiCount[name] = gj.features.length;
		const id = poiLayerId(name);
		const badge = c.symbol === 'wave' || c.symbol === 'bike';
		if (!map.hasImage(id)) map.addImage(id, poiImage(c.symbol, c.colour), { pixelRatio: 2 });
		if (!map.getSource(id)) map.addSource(id, { type: 'geojson', data: gj });

		const sizes = Object.entries(c.size ?? {}).flat();
		const size: ExpressionSpecification | number = sizes.length
			? (['match', ['get', 'class'], ...sizes, 0.8] as unknown as ExpressionSpecification)
			: 0.8;
		const halo =
			c.label_halo === false
				? { 'text-halo-width': 0 }
				: typeof c.label_halo === 'object'
					? { 'text-halo-color': c.label_halo.colour ?? '#fff', 'text-halo-width': (c.label_halo.width ?? 2) * 0.9, 'text-halo-blur': 0.6 }
					: { 'text-halo-color': '#fff', 'text-halo-width': 1.6 };
		const labelled: ExpressionSpecification | boolean =
			c.label === 'all' ? true : c.label ? ['==', ['get', 'class'], c.label] : false;

		map.addLayer({
			id,
			type: 'symbol',
			source: id,
			layout: {
				'icon-image': id,
				'icon-size': ['*', badge ? 0.7 : 0.9, size],
				'icon-anchor': badge ? 'center' : 'bottom',
				'icon-allow-overlap': true,
				'text-field': ['case', labelled, ['get', 'name'], ''],
				'text-font': ['Source Sans Pro Bold'],
				'text-size': 13,
				'text-variable-anchor': ['left', 'right', 'top', 'bottom', 'top-left', 'top-right', 'bottom-left', 'bottom-right'],
				'text-radial-offset': badge ? 0.9 : 1.1,
				'text-justify': 'auto',
				'text-optional': true,
				'symbol-sort-key': c.priority ?? 5,
				visibility: mapState.poiOn[name] ? 'visible' : 'none'
			},
			paint: { 'text-color': c.label_colour ?? c.colour, ...halo }
		});
	}
}

/** Layers whose features open an info popup when clicked. */
export function popupLayers(map: MlMap): string[] {
	return ['ov-nnr', 'ov-nnr-pts', 'ov-national_parks-fill', ...Object.keys(mapState.poiConfig).map(poiLayerId)].filter(
		(id) => map.getLayer(id)
	);
}
