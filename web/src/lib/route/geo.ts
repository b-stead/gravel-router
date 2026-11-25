// Small geometry helpers for route lines (WGS84 [lon, lat, …]).

import type { ImportedTrack } from './types';

const R = 6371008.8;
const rad = (d: number) => (d * Math.PI) / 180;

export function haversine(a: number[], b: number[]): number {
	const dLat = rad(b[1] - a[1]);
	const dLon = rad(b[0] - a[0]);
	const h = Math.sin(dLat / 2) ** 2 + Math.cos(rad(a[1])) * Math.cos(rad(b[1])) * Math.sin(dLon / 2) ** 2;
	return 2 * R * Math.asin(Math.sqrt(h));
}

/** Distance from the start of the line to each vertex. */
export function cumulative(coords: number[][]): number[] {
	const out = new Array<number>(coords.length);
	let d = 0;
	for (let i = 0; i < coords.length; i++) {
		if (i > 0) d += haversine(coords[i - 1], coords[i]);
		out[i] = d;
	}
	return out;
}

/** The point `d` metres along the line (clamped to its ends). */
export function pointAt(coords: number[][], cum: number[], d: number): [number, number] {
	if (!coords.length) return [0, 0];
	if (d <= 0) return [coords[0][0], coords[0][1]];
	const last = coords.length - 1;
	if (d >= cum[last]) return [coords[last][0], coords[last][1]];
	let lo = 0;
	let hi = last;
	while (hi - lo > 1) {
		const mid = (lo + hi) >> 1;
		if (cum[mid] <= d) lo = mid;
		else hi = mid;
	}
	const span = cum[hi] - cum[lo];
	const t = span > 0 ? (d - cum[lo]) / span : 0;
	return [coords[lo][0] + (coords[hi][0] - coords[lo][0]) * t, coords[lo][1] + (coords[hi][1] - coords[lo][1]) * t];
}

/** Index of the vertex nearest to a point (planar approximation; fine at route scale). */
export function nearestIndex(coords: number[][], p: number[]): number {
	const kx = Math.cos(rad(p[1]));
	let best = 0;
	let bestD = Infinity;
	for (let i = 0; i < coords.length; i++) {
		const dx = (coords[i][0] - p[0]) * kx;
		const dy = coords[i][1] - p[1];
		const d = dx * dx + dy * dy;
		if (d < bestD) {
			bestD = d;
			best = i;
		}
	}
	return best;
}

export function bounds(coords: number[][]): [[number, number], [number, number]] | null {
	if (!coords.length) return null;
	let [w, s, e, n] = [Infinity, Infinity, -Infinity, -Infinity];
	for (const c of coords) {
		w = Math.min(w, c[0]);
		e = Math.max(e, c[0]);
		s = Math.min(s, c[1]);
		n = Math.max(n, c[1]);
	}
	return [
		[w, s],
		[e, n]
	];
}

export const fmtKm = (m: number) => (m >= 100000 ? `${(m / 1000).toFixed(0)} km` : `${(m / 1000).toFixed(1)} km`);
export const fmtM = (m: number) => `${Math.round(m).toLocaleString('en-GB')} m`;
export function fmtDuration(hours: number): string {
	if (!isFinite(hours) || hours <= 0) return '–';
	const mins = Math.round(hours * 60);
	return mins < 60 ? `${mins} min` : `${Math.floor(mins / 60)} h ${String(mins % 60).padStart(2, '0')}`;
}

// ---- import -----------------------------------------------------------------------------------

function lineFromGeoJson(g: unknown): number[][] {
	const o = g as { type?: string; coordinates?: unknown; geometry?: unknown; features?: unknown[]; geometries?: unknown[] };
	switch (o?.type) {
		case 'LineString':
			return o.coordinates as number[][];
		case 'MultiLineString':
			return (o.coordinates as number[][][]).flat();
		case 'Feature':
			return lineFromGeoJson(o.geometry);
		case 'FeatureCollection':
			return (o.features ?? []).flatMap(lineFromGeoJson);
		case 'GeometryCollection':
			return (o.geometries ?? []).flatMap(lineFromGeoJson);
		default:
			return [];
	}
}

function lineFromGpx(text: string): { name: string; coords: number[][] } {
	const doc = new DOMParser().parseFromString(text, 'application/xml');
	if (doc.querySelector('parsererror')) throw new Error('not a valid GPX file');
	const pts = (sel: string) =>
		[...doc.querySelectorAll(sel)].map((el) => {
			const c = [Number(el.getAttribute('lon')), Number(el.getAttribute('lat'))];
			const ele = el.querySelector('ele')?.textContent;
			if (ele != null && ele.trim() !== '' && isFinite(Number(ele))) c.push(Number(ele));
			return c;
		});
	// prefer the recorded/planned track, then a route, then loose waypoints
	const coords = [pts('trkpt'), pts('rtept'), pts('wpt')].find((l) => l.length >= 2) ?? [];
	const name = doc.querySelector('trk > name, rte > name, metadata > name')?.textContent?.trim() ?? '';
	return { name, coords };
}

/** Parse a GPX or GeoJSON file into a line to display. Throws with a readable message. */
export function parseTrackFile(fileName: string, text: string): ImportedTrack {
	let name = fileName.replace(/\.[^.]+$/, '');
	let coords: number[][];
	if (/^\s*</.test(text)) {
		const gpx = lineFromGpx(text);
		coords = gpx.coords;
		if (gpx.name) name = gpx.name;
	} else {
		let json: unknown;
		try {
			json = JSON.parse(text);
		} catch {
			throw new Error('not a GPX or GeoJSON file');
		}
		coords = lineFromGeoJson(json);
		const n = (json as { properties?: { name?: unknown } })?.properties?.name;
		if (typeof n === 'string' && n) name = n;
	}
	coords = coords.filter((c) => Array.isArray(c) && isFinite(c[0]) && isFinite(c[1]) && Math.abs(c[0]) <= 180 && Math.abs(c[1]) <= 90);
	if (coords.length < 2) throw new Error('no line found in that file');
	const cum = cumulative(coords);
	return { name, coordinates: coords, distance_m: cum[cum.length - 1], ascent_m: null };
}
