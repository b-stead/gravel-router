// Thin typed wrappers over the server API. All coordinates are WGS84 [lon, lat].

import type { ElevationSample, LonLat, ProfileInfo, RouteFeature, RouteSummary, SavedRoute, SnapResult } from './route/types';

export class ApiError extends Error {
	constructor(
		message: string,
		readonly status: number,
		readonly code?: string,
		/** 1-based index of the waypoint the error is about, when there is one. */
		readonly waypoint?: number
	) {
		super(message);
	}
}

async function request(url: string, init?: RequestInit): Promise<Response> {
	const r = await fetch(url, init);
	if (!r.ok) {
		let body: { error?: string; code?: string; waypoint?: number } = {};
		try {
			body = await r.json();
		} catch {
			/* not JSON */
		}
		throw new ApiError(body.error ?? `${r.status} ${r.statusText}`, r.status, body.code, body.waypoint ?? undefined);
	}
	return r;
}

export async function getJson<T>(url: string, init?: RequestInit): Promise<T> {
	return (await request(url, init)).json();
}

const json = (method: string, body: unknown, signal?: AbortSignal): RequestInit => ({
	method,
	headers: { 'Content-Type': 'application/json' },
	body: JSON.stringify(body),
	signal
});

export async function elevationAt(lon: number, lat: number, signal?: AbortSignal): Promise<number | null> {
	const r = await getJson<{ elevation_m: number | null }>(`/api/elevation?lon=${lon.toFixed(5)}&lat=${lat.toFixed(5)}`, { signal });
	return r.elevation_m;
}

export const getProfiles = () => getJson<ProfileInfo[]>('/api/profiles');

export const postRoute = (waypoints: LonLat[], profile: string, avoid_edges: number[], signal?: AbortSignal) =>
	getJson<RouteFeature>('/api/route', json('POST', { waypoints, profile, avoid_edges }, signal));

export const getSnap = (p: LonLat, profile: string, signal?: AbortSignal) =>
	getJson<SnapResult>(`/api/snap?lon=${p[0].toFixed(6)}&lat=${p[1].toFixed(6)}&profile=${encodeURIComponent(profile)}`, { signal });

export const postElevationLine = (coords: number[][], signal?: AbortSignal) =>
	getJson<{ samples: ElevationSample[]; ascent_m: number; descent_m: number }>(
		'/api/elevation/line',
		json(
			'POST',
			{ coords: coords.map((c) => [c[0], c[1]]) },
			signal
		)
	);

export const listRoutes = () => getJson<RouteSummary[]>('/api/routes');
export const getRoute = (id: number) => getJson<SavedRoute>(`/api/routes/${id}`);
export const createRoute = (body: unknown) => getJson<SavedRoute>('/api/routes', json('POST', body));
export const updateRoute = (id: number, body: unknown) => getJson<SavedRoute>(`/api/routes/${id}`, json('PUT', body));
export const deleteRoute = (id: number) => request(`/api/routes/${id}`, { method: 'DELETE' });

/** Ask the server for a GPX of an unsaved route and hand it to the browser as a download. */
export async function downloadGpx(body: unknown): Promise<void> {
	const r = await request('/api/gpx', json('POST', body));
	const name = /filename="([^"]+)"/.exec(r.headers.get('Content-Disposition') ?? '')?.[1] ?? 'route.gpx';
	const url = URL.createObjectURL(await r.blob());
	const a = document.createElement('a');
	a.href = url;
	a.download = name;
	document.body.append(a);
	a.click();
	a.remove();
	setTimeout(() => URL.revokeObjectURL(url), 1000);
}
