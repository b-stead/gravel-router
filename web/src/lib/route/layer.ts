// The route on the map: coloured line, numbered waypoint markers, the snap preview, the
// elevation-hover marker, an imported reference track, and all pointer interaction.

import { Marker, type GeoJSONSource, type Map as MlMap, type MapMouseEvent } from 'maplibre-gl';
import type GeoJSON from 'geojson';
import { getSnap } from '../api';
import { mapState } from '../map/state.svelte';
import { builder } from './builder.svelte';
import { nearestIndex, pointAt } from './geo';
import type { LonLat, RouteFeature } from './types';

export const ROUTE_COLOURS = { allowed: '#ff5a1f', uncertain: '#f5c400', no: '#8a8a8a' } as const;
const HIT = 'route-hit';
const empty = (): GeoJSON.FeatureCollection => ({ type: 'FeatureCollection', features: [] });
const src = (map: MlMap, id: string) => map.getSource(id) as GeoJSONSource | undefined;

/** Sources and layers; called after every style load (setStyle discards them). */
export function addRouteLayers(map: MlMap) {
	for (const id of ['imported', 'route', 'snap', 'cursor']) {
		if (!map.getSource(id)) map.addSource(id, { type: 'geojson', data: empty() });
	}
	const round = { 'line-cap': 'round', 'line-join': 'round' } as const;
	const w = (base: number): ['interpolate', ['linear'], ['zoom'], ...number[]] => ['interpolate', ['linear'], ['zoom'], 6, base * 0.6, 12, base, 16, base * 1.5];
	map.addLayer({ id: 'imported-casing', type: 'line', source: 'imported', layout: round, paint: { 'line-color': '#fff', 'line-width': w(5.5), 'line-opacity': 0.8 } });
	map.addLayer({ id: 'imported-line', type: 'line', source: 'imported', layout: round, paint: { 'line-color': '#1f6feb', 'line-width': w(3), 'line-dasharray': [2, 1.2] } });
	map.addLayer({ id: 'route-casing', type: 'line', source: 'route', layout: round, paint: { 'line-color': '#2b1408', 'line-width': w(6.5), 'line-opacity': 0.85 } });
	map.addLayer({
		id: 'route-line',
		type: 'line',
		source: 'route',
		layout: round,
		paint: { 'line-color': ['match', ['get', 'rideable'], 'uncertain', ROUTE_COLOURS.uncertain, 'no', ROUTE_COLOURS.no, ROUTE_COLOURS.allowed], 'line-width': w(4) }
	});
	map.addLayer({ id: HIT, type: 'line', source: 'route', paint: { 'line-color': '#000', 'line-opacity': 0, 'line-width': 18 } });
	map.addLayer({ id: 'snap-line', type: 'line', source: 'snap', filter: ['==', ['geometry-type'], 'LineString'], paint: { 'line-color': '#2b1408', 'line-width': 1.5, 'line-dasharray': [2, 2] } });
	map.addLayer({
		id: 'snap-point',
		type: 'circle',
		source: 'snap',
		filter: ['==', ['geometry-type'], 'Point'],
		paint: { 'circle-radius': 5, 'circle-color': '#fff', 'circle-stroke-color': ROUTE_COLOURS.allowed, 'circle-stroke-width': 2.5 }
	});
	map.addLayer({ id: 'cursor-point', type: 'circle', source: 'cursor', paint: { 'circle-radius': 6, 'circle-color': '#fff', 'circle-stroke-color': '#2b1408', 'circle-stroke-width': 3 } });
	drawRoute(map, builder.route);
	drawImported(map);
}

/** One feature per attribute run, so the line can be coloured by legal status. */
export function drawRoute(map: MlMap, route: RouteFeature | null) {
	const features: GeoJSON.Feature[] = [];
	if (route) {
		const c = route.geometry.coordinates;
		for (const [start, end, highway, surface_class, rideable, name] of route.properties.segments) {
			if (end > start) {
				features.push({
					type: 'Feature',
					properties: { highway, surface_class, rideable, name },
					geometry: { type: 'LineString', coordinates: c.slice(start, end + 1).map((p) => [p[0], p[1]]) }
				});
			}
		}
	}
	src(map, 'route')?.setData({ type: 'FeatureCollection', features });
}

export function drawImported(map: MlMap) {
	const t = builder.imported;
	src(map, 'imported')?.setData(
		t ? { type: 'Feature', properties: {}, geometry: { type: 'LineString', coordinates: t.coordinates.map((p) => [p[0], p[1]]) } } : empty()
	);
}

/** The marker that follows the elevation chart (or the pointer along the line). */
export function drawCursor(map: MlMap) {
	const r = builder.route;
	const d = builder.hoverDist;
	src(map, 'cursor')?.setData(
		r && d != null ? { type: 'Feature', properties: {}, geometry: { type: 'Point', coordinates: pointAt(r.geometry.coordinates, builder.cum, d) } } : empty()
	);
}

function drawSnap(map: MlMap, from: LonLat | null, to: LonLat | null) {
	const features: GeoJSON.Feature[] = [];
	if (from && to) {
		features.push({ type: 'Feature', properties: {}, geometry: { type: 'LineString', coordinates: [from, to] } });
		features.push({ type: 'Feature', properties: {}, geometry: { type: 'Point', coordinates: to } });
	}
	src(map, 'snap')?.setData({ type: 'FeatureCollection', features });
}

// ---- waypoint markers ---------------------------------------------------------------------------

/** Keeps one draggable, numbered marker per waypoint in step with the builder. */
export class WaypointMarkers {
	#markers: Marker[] = [];
	#dragIndex: number | null = null;

	constructor(private map: MlMap) {}

	/** Where waypoint `i` is drawn: its snapped position once routed, else where it was placed. */
	#position(i: number): LonLat {
		const snapped = builder.route?.properties.waypoints[i];
		if (snapped && builder.route!.properties.waypoints.length === builder.waypoints.length) return [snapped.lon, snapped.lat];
		if (i === 0 && builder.lone && builder.waypoints.length === 1) return [builder.lone.lon, builder.lone.lat];
		return builder.waypoints[i];
	}

	sync() {
		const n = builder.mode === 'build' ? builder.waypoints.length : 0;
		while (this.#markers.length > n) this.#markers.pop()!.remove();
		while (this.#markers.length < n) this.#markers.push(this.#create(this.#markers.length));
		this.#markers.forEach((m, i) => {
			if (i !== this.#dragIndex) m.setLngLat(this.#position(i));
			const el = m.getElement();
			el.classList.toggle('end', i === n - 1 && n > 1);
			el.title = `Waypoint ${i + 1} — drag to move, click to remove`;
		});
	}

	#create(i: number): Marker {
		const el = document.createElement('div');
		el.className = 'wp-marker';
		el.textContent = String(i + 1);
		const marker = new Marker({ element: el, draggable: true, anchor: 'center' }).setLngLat(builder.waypoints[i]).addTo(this.map);
		let moved = false;
		marker.on('dragstart', () => {
			moved = true;
			this.#dragIndex = i;
			mapState.tooltipsSuppressed = true;
			builder.startDrag();
		});
		marker.on('drag', () => {
			const p = marker.getLngLat();
			builder.dragWaypoint(i, [p.lng, p.lat]);
		});
		marker.on('dragend', async () => {
			this.#dragIndex = null;
			mapState.tooltipsSuppressed = false;
			await builder.endDrag(true);
			this.sync();
		});
		// a click that was not the end of a drag removes the waypoint
		el.addEventListener('mousedown', () => (moved = false));
		el.addEventListener('click', (e) => {
			e.stopPropagation();
			if (!moved) builder.removeWaypoint(i);
		});
		return marker;
	}

	cancelDrag() {
		this.#dragIndex = null;
	}

	destroy() {
		this.#markers.forEach((m) => m.remove());
		this.#markers = [];
	}
}

// ---- pointer interaction ------------------------------------------------------------------------

/** Which leg of the route a point on the line belongs to. */
function legAt(route: RouteFeature, p: LonLat): number {
	const idx = nearestIndex(route.geometry.coordinates, p);
	const legs = route.properties.legs;
	const i = legs.findIndex((l) => idx < l.end_idx);
	return i < 0 ? legs.length - 1 : i;
}

const onMarker = (e: MapMouseEvent) => (e.originalEvent.target as HTMLElement | null)?.closest?.('.wp-marker, .maplibregl-popup') != null;

/**
 * Click to add a waypoint, drag the line to add a via point, right-click the line to avoid that
 * section, and preview where the next click would snap. Returns a function that detaches everything.
 */
export function attachRouteInteractions(map: MlMap): () => void {
	const canvas = map.getCanvas();
	let lineDrag: { leg: number; start: { x: number; y: number }; active: boolean } | null = null;
	let swallowClick = false;
	let snapTimer: ReturnType<typeof setTimeout> | undefined;
	let snapAbort: AbortController | undefined;
	const building = () => builder.mode === 'build' && builder.routingAvailable;

	const clearSnap = () => {
		clearTimeout(snapTimer);
		snapAbort?.abort();
		drawSnap(map, null, null);
	};

	const onClick = (e: MapMouseEvent) => {
		if (!building() || onMarker(e)) return;
		if (swallowClick) {
			swallowClick = false;
			return;
		}
		clearSnap();
		builder.addWaypoint([e.lngLat.lng, e.lngLat.lat]);
	};

	// --- pull the line out to make a via point ---
	const onLineDown = (e: MapMouseEvent) => {
		if (!building() || !builder.route || e.originalEvent.button !== 0 || onMarker(e)) return;
		e.preventDefault(); // keep the map from panning
		lineDrag = { leg: legAt(builder.route, [e.lngLat.lng, e.lngLat.lat]), start: e.point, active: false };
	};
	const onMove = (e: MapMouseEvent) => {
		if (lineDrag) {
			if (!lineDrag.active && Math.hypot(e.point.x - lineDrag.start.x, e.point.y - lineDrag.start.y) < 5) return;
			if (!lineDrag.active) {
				lineDrag.active = true;
				mapState.tooltipsSuppressed = true;
				clearSnap();
				builder.startDrag();
				canvas.style.cursor = 'grabbing';
			}
			builder.dragInsert(lineDrag.leg + 1, [e.lngLat.lng, e.lngLat.lat]);
			return;
		}
		if (!building() || builder.dragging) return;

		// over the line: sync the elevation chart and offer the grab cursor
		const overLine = builder.route && map.getLayer(HIT) && map.queryRenderedFeatures(e.point, { layers: [HIT] }).length > 0;
		if (overLine && !onMarker(e)) {
			canvas.style.cursor = 'grab';
			builder.hoverDist = builder.cum[nearestIndex(builder.route!.geometry.coordinates, [e.lngLat.lng, e.lngLat.lat])] ?? null;
			clearSnap();
			return;
		}
		if (canvas.style.cursor === 'grab') {
			canvas.style.cursor = '';
			builder.hoverDist = null;
		}

		// elsewhere: show where a click here would land
		clearTimeout(snapTimer);
		if (map.getZoom() < 11 || onMarker(e)) return drawSnap(map, null, null);
		const p: LonLat = [e.lngLat.lng, e.lngLat.lat];
		snapTimer = setTimeout(async () => {
			snapAbort?.abort();
			snapAbort = new AbortController();
			try {
				const s = await getSnap(p, builder.profile, snapAbort.signal);
				if (building() && !builder.dragging) drawSnap(map, p, [s.lon, s.lat]);
			} catch {
				drawSnap(map, null, null);
			}
		}, 70);
	};
	const onUp = () => {
		if (!lineDrag) return;
		const { active } = lineDrag;
		lineDrag = null;
		canvas.style.cursor = '';
		if (active) {
			mapState.tooltipsSuppressed = false;
			builder.endDrag(true);
		}
		swallowClick = true; // the click that follows mouseup must not add a waypoint
		setTimeout(() => (swallowClick = false), 50);
	};
	const onContext = async (e: MapMouseEvent) => {
		if (!building() || !builder.route) return;
		e.preventDefault();
		try {
			const s = await getSnap([e.lngLat.lng, e.lngLat.lat], builder.profile);
			if (builder.route.properties.edge_ids.includes(s.edge_id)) builder.avoidEdge(s.edge_id);
		} catch {
			/* nothing there to avoid */
		}
	};
	const onLeave = () => {
		clearSnap();
		if (!lineDrag) builder.hoverDist = null;
	};

	map.on('click', onClick);
	map.on('mousedown', HIT, onLineDown);
	map.on('mousemove', onMove);
	map.on('mouseup', onUp);
	map.on('contextmenu', HIT, onContext);
	map.on('mouseout', onLeave);
	window.addEventListener('mouseup', onUp);
	return () => {
		clearSnap();
		map.off('click', onClick);
		map.off('mousedown', HIT, onLineDown);
		map.off('mousemove', onMove);
		map.off('mouseup', onUp);
		map.off('contextmenu', HIT, onContext);
		map.off('mouseout', onLeave);
		window.removeEventListener('mouseup', onUp);
	};
}
