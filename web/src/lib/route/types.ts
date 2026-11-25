export type LonLat = [number, number];
export type Rideable = 'allowed' | 'uncertain' | 'no';
export type SurfaceClass = 'paved' | 'gravel' | 'unpaved' | 'unknown';

export interface Leg {
	distance_m: number;
	ascent_m: number;
	descent_m: number;
	start_idx: number;
	end_idx: number;
}

/** `[start_idx, end_idx, highway, surface_class, rideable, name]` */
export type Segment = [number, number, string, SurfaceClass, Rideable, string];

export interface RouteProps {
	distance_m: number;
	ascent_m: number;
	descent_m: number;
	legs: Leg[];
	breakdown: {
		by_rideable: Partial<Record<Rideable, number>>;
		by_surface_class: Partial<Record<SurfaceClass, number>>;
		by_highway: Record<string, number>;
	};
	segments: Segment[];
	warnings: string[];
	waypoints: { lon: number; lat: number; edge_id: number; snap_m: number }[];
	edge_ids: number[];
	profile: string;
}

export interface RouteFeature {
	type: 'Feature';
	geometry: { type: 'LineString'; coordinates: number[][] };
	properties: RouteProps;
}

export interface ProfileInfo {
	id: string;
	name: string;
	description: string;
}

export interface SnapResult {
	lon: number;
	lat: number;
	edge_id: number;
	name: string;
	highway: string;
	rideable: Rideable;
	reason: string;
	distance_m: number;
}

export interface RouteSummary {
	id: number;
	name: string;
	profile: string;
	distance_m: number;
	ascent_m: number;
	created: number;
	updated: number;
}

export interface SavedRoute extends RouteSummary {
	waypoints: LonLat[];
	geometry: RouteFeature['geometry'] | null;
	stats: Partial<RouteProps>;
}

export interface ElevationSample {
	d_m: number;
	elev_m: number;
}

/** A GPX or GeoJSON file shown on the map for reference (not editable in v1). */
export interface ImportedTrack {
	name: string;
	coordinates: number[][];
	distance_m: number;
	ascent_m: number | null;
}
