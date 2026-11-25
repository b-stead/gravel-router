// The off-road network from /tiles/paths: colour = legal status, casing = surface.
//   paved   solid dark casing      gravel   dotted casing
//   unpaved plain line             unknown  plain line, lighter

import type { ExpressionSpecification, FilterSpecification, LayerSpecification, Map as MlMap } from 'maplibre-gl';
import { mapState } from './state.svelte';

export const RIDEABLE_COLOURS = { allowed: '#2e7d32', uncertain: '#d98e04', no: '#8a8a8a' } as const;
export type Rideable = keyof typeof RIDEABLE_COLOURS;
export type SurfaceClass = 'paved' | 'gravel' | 'unpaved' | 'unknown';

/** Hover and click hit-testing use this wide transparent layer so thin lines are easy to target. */
export const PATHS_HIT_LAYER = 'paths-hit';
const LAYERS = ['paths-casing-paved', 'paths-casing-gravel', 'paths-line', 'paths-no', PATHS_HIT_LAYER];

const colour: ExpressionSpecification = [
	'match',
	['get', 'rideable'],
	'allowed',
	RIDEABLE_COLOURS.allowed,
	'uncertain',
	RIDEABLE_COLOURS.uncertain,
	RIDEABLE_COLOURS.no
];
const width = (scale = 1, add = 0): ExpressionSpecification => [
	'interpolate',
	['linear'],
	['zoom'],
	8,
	0.7 * scale + add,
	12,
	1.6 * scale + add,
	15,
	3 * scale + add,
	18,
	5.5 * scale + add
];

type Expr = ExpressionSpecification;
const rideable: Expr = ['!=', ['get', 'rideable'], 'no'];
const exploreOnly: Expr = [
	'all',
	['==', ['get', 'rideable'], 'allowed'],
	['in', ['get', 'surface_class'], ['literal', ['gravel', 'unpaved']]]
];

function filters(unpavedRideableOnly: boolean): Record<string, FilterSpecification> {
	const and = (...f: Expr[]): Expr => ['all', ...f, ...(unpavedRideableOnly ? [exploreOnly] : [])];
	return {
		'paths-casing-paved': and(rideable, ['==', ['get', 'surface_class'], 'paved']),
		'paths-casing-gravel': and(rideable, ['==', ['get', 'surface_class'], 'gravel']),
		'paths-line': and(rideable),
		// "no" ways disappear entirely under the explore filter
		'paths-no': unpavedRideableOnly ? ['==', ['get', 'rideable'], '__none__'] : ['==', ['get', 'rideable'], 'no'],
		[PATHS_HIT_LAYER]: unpavedRideableOnly ? exploreOnly : ['has', 'rideable']
	};
}

/** Add the paths source and layers under the base map's labels. Safe to call on every style load. */
export async function addPaths(map: MlMap): Promise<boolean> {
	const tj = await fetch('/tiles/paths.json').catch(() => null);
	if (!tj?.ok) return false; // no import yet
	if (map.getSource('paths')) return true;
	map.addSource('paths', { type: 'vector', url: `${location.origin}/tiles/paths.json` });
	const before = map.getStyle().layers.find((l) => l.type === 'symbol')?.id;
	const f = filters(mapState.pathsUnpavedOnly);
	const visibility = mapState.overlays.paths ? 'visible' : 'none';
	const base = { type: 'line', source: 'paths', 'source-layer': 'paths' } as const;
	const layers: LayerSpecification[] = [
		{
			...base,
			id: 'paths-casing-paved',
			minzoom: 11,
			filter: f['paths-casing-paved'],
			layout: { 'line-cap': 'round', 'line-join': 'round', visibility },
			paint: { 'line-color': '#1f3d21', 'line-width': width(1, 1.6), 'line-opacity': 0.55 }
		},
		{
			...base,
			id: 'paths-casing-gravel',
			minzoom: 11,
			filter: f['paths-casing-gravel'],
			layout: { 'line-cap': 'round', 'line-join': 'round', visibility },
			paint: { 'line-color': '#1f3d21', 'line-width': width(1, 2.2), 'line-dasharray': [0, 1.5], 'line-opacity': 0.75 }
		},
		{
			...base,
			id: 'paths-line',
			filter: f['paths-line'],
			layout: { 'line-cap': 'round', 'line-join': 'round', visibility },
			paint: {
				'line-color': colour,
				'line-width': width(),
				'line-opacity': ['match', ['get', 'surface_class'], 'unknown', 0.55, 0.92]
			}
		},
		{
			...base,
			id: 'paths-no',
			filter: f['paths-no'],
			layout: { visibility },
			paint: { 'line-color': RIDEABLE_COLOURS.no, 'line-width': width(0.75), 'line-dasharray': [2.5, 2], 'line-opacity': 0.85 }
		},
		{
			...base,
			id: PATHS_HIT_LAYER,
			filter: f[PATHS_HIT_LAYER],
			layout: { visibility },
			paint: { 'line-color': '#000', 'line-opacity': 0, 'line-width': 12 }
		}
	];
	for (const l of layers) map.addLayer(l, before);
	return true;
}

export function setPathsVisible(on: boolean) {
	mapState.overlays.paths = on;
	const map = mapState.map;
	if (!map) return;
	for (const id of LAYERS) if (map.getLayer(id)) map.setLayoutProperty(id, 'visibility', on ? 'visible' : 'none');
}

/** Explore-mode filter: only ways that are both definitely rideable and unsealed. */
export function setPathsUnpavedOnly(on: boolean) {
	mapState.pathsUnpavedOnly = on;
	const map = mapState.map;
	if (!map) return;
	for (const [id, f] of Object.entries(filters(on))) if (map.getLayer(id)) map.setFilter(id, f);
}

export interface PathProps {
	highway?: string;
	surface?: string;
	tracktype?: string;
	designation?: string;
	rideable?: Rideable;
	surface_class?: SurfaceClass;
	name?: string;
	ref?: string;
	reason?: string;
}

const HIGHWAY_LABELS: Record<string, string> = {
	track: 'Track',
	path: 'Path',
	bridleway: 'Bridleway',
	cycleway: 'Cycleway',
	footway: 'Footway',
	byway: 'Byway',
	steps: 'Steps',
	service: 'Service road'
};
const DESIGNATION_LABELS: Record<string, string> = {
	public_footpath: 'Public footpath',
	public_bridleway: 'Public bridleway',
	restricted_byway: 'Restricted byway',
	byway_open_to_all_traffic: 'Byway open to all traffic',
	core_path: 'Core path'
};
export const RIDEABLE_LABELS: Record<Rideable, string> = {
	allowed: 'Rideable',
	uncertain: 'Uncertain',
	no: 'Not rideable'
};
const tidy = (s: string) => s.replaceAll('_', ' ');

/** Tooltip content for a path feature, built as DOM (feature properties are untrusted text). */
export function pathTooltip(p: PathProps): HTMLElement {
	const root = document.createElement('div');
	root.className = 'path-tip';
	const title = document.createElement('b');
	title.textContent = p.name || p.ref || HIGHWAY_LABELS[p.highway ?? ''] || 'Way';
	root.append(title);
	const row = (label: string, value: string | undefined) => {
		if (!value) return;
		const div = document.createElement('div');
		const k = document.createElement('span');
		k.className = 'k';
		k.textContent = label;
		div.append(k, value);
		root.append(div);
	};
	row('Type', HIGHWAY_LABELS[p.highway ?? ''] ?? tidy(p.highway ?? ''));
	if (p.name && p.ref) row('Ref', p.ref);
	row('Surface', [p.surface && tidy(p.surface), p.tracktype].filter(Boolean).join(', ') || (p.surface_class === 'unknown' ? 'not recorded' : p.surface_class));
	row('Status', p.designation && (DESIGNATION_LABELS[p.designation] ?? tidy(p.designation)));
	const status = document.createElement('div');
	status.className = 'status';
	const dot = document.createElement('i');
	dot.style.background = RIDEABLE_COLOURS[p.rideable ?? 'no'];
	status.append(dot, `${RIDEABLE_LABELS[p.rideable ?? 'no']}${p.reason ? ` — ${p.reason}` : ''}`);
	root.append(status);
	return root;
}
