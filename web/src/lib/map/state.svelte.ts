import type { Map as MlMap } from 'maplibre-gl';

export const STYLE_NAMES = ['Outdoor', 'Road', 'Light', 'Night'] as const;
export type StyleName = (typeof STYLE_NAMES)[number];

/** Overlay id -> [title, swatch colour, on by default]. */
export const OVERLAYS = {
	paths: ['Paths and tracks (legal status)', '#2e7d32', true],
	relief: ['Relief (hillshade + tints)', '#c4925a', true],
	national_parks: ['National parks', '#2e7d32', true],
	nnr: ['National Nature Reserves', '#d9591a', true],
	boundaries: ['Country borders', '#5a5a5a', false]
} as const satisfies Record<string, readonly [string, string, boolean]>;
export type OverlayId = keyof typeof OVERLAYS;

export interface PoiConfig {
	title: string;
	colour: string;
	symbol?: 'pin' | 'wave' | 'bike';
	size?: Record<string, number>;
	label?: string;
	label_colour?: string;
	label_halo?: false | { colour?: string; width?: number };
	priority?: number;
}

export interface Cursor {
	lon: number;
	lat: number;
	easting: number;
	northing: number;
	gridRef: string;
}

const STYLE_KEY = 'gravel-router.base-style';

function initialStyle(): StyleName {
	if (typeof localStorage !== 'undefined') {
		const saved = localStorage.getItem(STYLE_KEY) as StyleName | null;
		if (saved && STYLE_NAMES.includes(saved)) return saved;
	}
	return typeof matchMedia !== 'undefined' && matchMedia('(prefers-color-scheme: dark)').matches ? 'Night' : 'Outdoor';
}

/** Remember an explicit base-map choice; until one is made the map follows the system theme. */
export function rememberStyle(name: StyleName) {
	localStorage.setItem(STYLE_KEY, name);
}

class MapState {
	map = $state.raw<MlMap | null>(null);
	style = $state<StyleName>(initialStyle());
	overlays = $state<Record<OverlayId, boolean>>(
		Object.fromEntries(Object.entries(OVERLAYS).map(([k, v]) => [k, v[2]])) as Record<OverlayId, boolean>
	);
	poiConfig = $state.raw<Record<string, PoiConfig>>({});
	poiOn = $state<Record<string, boolean>>({});
	poiCount = $state<Record<string, number>>({});
	status = $state('Loading…');
	cursor = $state.raw<Cursor | null>(null);
	elevation = $state<number | null>(null);
	zoom = $state(0);
	/** True when the OS Zoomstack assets are not installed and a plain background is shown instead. */
	baseMapMissing = $state(false);
	/** False until a paths tileset exists (i.e. before the first import). */
	hasPaths = $state(false);
	/** Explore filter: show only ways that are rideable and unsealed. */
	pathsUnpavedOnly = $state(false);
	/** Set while dragging a waypoint or the route so the path tooltip does not flicker underneath. */
	tooltipsSuppressed = $state(false);
}

export const mapState = new MapState();
