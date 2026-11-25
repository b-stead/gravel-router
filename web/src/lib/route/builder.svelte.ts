// The route being built: waypoints, the routed result, undo history and saved routes.
// Components and the map layer read from this; nothing else talks to the routing API.

import * as api from '../api';
import { ApiError } from '../api';
import { cumulative } from './geo';
import type { ElevationSample, ImportedTrack, LonLat, ProfileInfo, RouteFeature, RouteSummary, SnapResult } from './types';

interface Snapshot {
	waypoints: LonLat[];
	avoid: number[];
	profile: string;
}

const SPEED_KEY = 'gravel-router.speed-kmh';
const MAX_HISTORY = 200;

function storedSpeed(): number {
	const v = typeof localStorage === 'undefined' ? NaN : Number(localStorage.getItem(SPEED_KEY));
	return v >= 3 && v <= 60 ? v : 18;
}

class Builder {
	mode = $state<'build' | 'explore'>('build');

	waypoints = $state.raw<LonLat[]>([]);
	/** Graph edges the route must not use (right-click a section to add one). */
	avoid = $state.raw<number[]>([]);
	profile = $state('gravel');
	profiles = $state.raw<ProfileInfo[]>([]);
	/** False when the server has no routing graph yet. */
	routingAvailable = $state(true);

	route = $state.raw<RouteFeature | null>(null);
	/** Where a lone first waypoint snapped to. */
	lone = $state.raw<SnapResult | null>(null);
	samples = $state.raw<ElevationSample[]>([]);
	busy = $state(false);
	error = $state<string | null>(null);

	/** Distance along the route under the pointer (elevation chart or map), for the synced marker. */
	hoverDist = $state<number | null>(null);
	speedKmh = $state(storedSpeed());

	name = $state('');
	savedId = $state<number | null>(null);
	dirty = $state(false);
	saved = $state.raw<RouteSummary[]>([]);
	imported = $state.raw<ImportedTrack | null>(null);
	/** Set when an edited profile or legal.toml failed to parse; the server keeps using the last good set. */
	profileError = $state<string | null>(null);

	#past = $state.raw<Snapshot[]>([]);
	#future = $state.raw<Snapshot[]>([]);
	#seq = 0;
	#abort: AbortController | null = null;
	#dragBase: Snapshot | null = null;
	#dragInserted = false;
	#previewRunning = false;
	#previewQueued = false;

	canUndo = $derived(this.#past.length > 0);
	canRedo = $derived(this.#future.length > 0);
	dragging = $state(false);

	/** Cumulative distance to each route vertex (for hover sync and the elevation chart). */
	cum = $derived(this.route ? cumulative(this.route.geometry.coordinates) : []);

	// ---- start-up ---------------------------------------------------------------------------------

	async init() {
		try {
			this.profiles = await api.getProfiles();
			if (!this.profiles.some((p) => p.id === this.profile) && this.profiles[0]) this.profile = this.profiles[0].id;
		} catch (e) {
			this.routingAvailable = false;
			this.error = e instanceof ApiError && e.status === 503 ? 'Routing is not available yet: run osm-import, then restart the server.' : (e as Error).message;
		}
		await this.refreshSaved();
		this.#watchProfiles();
	}

	/** Profiles and legal rules are hot-reloaded by the server: pick up changes and re-route. */
	#watchProfiles() {
		let generation: number | null = null;
		setInterval(async () => {
			if (document.hidden) return;
			try {
				const h = await api.getJson<{ profile_error: string | null; profiles_generation: number | null }>('/api/health');
				this.profileError = h.profile_error;
				if (generation !== null && h.profiles_generation !== generation) {
					this.profiles = await api.getProfiles();
					if (!this.profiles.some((p) => p.id === this.profile) && this.profiles[0]) this.profile = this.profiles[0].id;
					if (!this.dragging && this.waypoints.length >= 2) await this.#reroute(false);
				}
				generation = h.profiles_generation;
			} catch {
				/* server restarting */
			}
		}, 2000);
	}

	// ---- history ----------------------------------------------------------------------------------

	#snapshot(): Snapshot {
		return { waypoints: this.waypoints, avoid: this.avoid, profile: this.profile };
	}

	#apply(s: Snapshot) {
		this.waypoints = s.waypoints;
		this.avoid = s.avoid;
		this.profile = s.profile;
	}

	/** Apply an edit, re-route, and roll back if the result cannot be routed. */
	async #commit(next: Partial<Snapshot>, base: Snapshot = this.#snapshot()): Promise<boolean> {
		this.#apply({ ...base, ...this.#snapshot(), ...next });
		const ok = await this.#reroute(false);
		if (!ok) {
			this.#apply(base);
			await this.#reroute(false, true);
			return false;
		}
		this.#past = [...this.#past.slice(-MAX_HISTORY + 1), base];
		this.#future = [];
		this.dirty = true;
		return true;
	}

	async undo() {
		const prev = this.#past.at(-1);
		if (!prev) return;
		this.#future = [...this.#future, this.#snapshot()];
		this.#past = this.#past.slice(0, -1);
		this.#apply(prev);
		this.dirty = true;
		await this.#reroute(false);
	}

	async redo() {
		const next = this.#future.at(-1);
		if (!next) return;
		this.#past = [...this.#past, this.#snapshot()];
		this.#future = this.#future.slice(0, -1);
		this.#apply(next);
		this.dirty = true;
		await this.#reroute(false);
	}

	// ---- edits ------------------------------------------------------------------------------------

	addWaypoint(p: LonLat) {
		return this.#commit({ waypoints: [...this.waypoints, p] });
	}
	removeWaypoint(i: number) {
		return this.#commit({ waypoints: this.waypoints.filter((_, j) => j !== i) });
	}
	removeLast() {
		if (this.waypoints.length) return this.removeWaypoint(this.waypoints.length - 1);
	}
	reverse() {
		if (this.waypoints.length >= 2) return this.#commit({ waypoints: [...this.waypoints].reverse() });
	}
	/** Close the loop by returning to the first waypoint. */
	backToStart() {
		if (this.waypoints.length >= 2) return this.addWaypoint(this.waypoints[0]);
	}
	setProfile(id: string) {
		if (id !== this.profile) return this.#commit({ profile: id });
	}
	avoidEdge(edge: number) {
		if (!this.avoid.includes(edge)) return this.#commit({ avoid: [...this.avoid, edge] });
	}
	clearAvoid() {
		if (this.avoid.length) return this.#commit({ avoid: [] });
	}
	clear() {
		if (!this.waypoints.length) return;
		this.name = '';
		this.savedId = null;
		return this.#commit({ waypoints: [], avoid: [] });
	}

	// ---- dragging (waypoint move, or pulling the line out to add a via point) ----------------------

	startDrag() {
		this.#dragBase = this.#snapshot();
		this.#dragInserted = false;
		this.dragging = true;
	}

	dragWaypoint(i: number, p: LonLat) {
		if (!this.#dragBase) return;
		this.waypoints = this.waypoints.map((w, j) => (j === i ? p : w));
		this.#preview();
	}

	/** Insert (first call) or move (later calls) a via point at position `i`. */
	dragInsert(i: number, p: LonLat) {
		if (!this.#dragBase) return;
		const next = [...this.waypoints];
		if (this.#dragInserted) next[i] = p;
		else next.splice(i, 0, p);
		this.#dragInserted = true;
		this.waypoints = next;
		this.#preview();
	}

	async endDrag(commit: boolean) {
		const base = this.#dragBase;
		this.#dragBase = null;
		this.dragging = false;
		if (!base) return;
		if (!commit || this.waypoints === base.waypoints) {
			this.#apply(base);
			await this.#reroute(false, true);
		} else {
			await this.#commit({}, base);
		}
	}

	/** Route while dragging: one request in flight at a time, always finishing with the latest position. */
	async #preview() {
		if (this.#previewRunning) {
			this.#previewQueued = true;
			return;
		}
		this.#previewRunning = true;
		do {
			this.#previewQueued = false;
			await this.#reroute(true);
		} while (this.#previewQueued && this.#dragBase);
		this.#previewRunning = false;
	}

	// ---- routing ----------------------------------------------------------------------------------

	/**
	 * Fetch the route for the current waypoints. Returns false when it cannot be routed.
	 * `preview` skips the elevation profile and leaves the last good route in place on failure;
	 * `quiet` keeps an existing error message (used when rolling back).
	 */
	async #reroute(preview: boolean, quiet = false): Promise<boolean> {
		const seq = ++this.#seq;
		this.#abort?.abort();
		const abort = (this.#abort = new AbortController());
		const stale = () => seq !== this.#seq;
		if (!quiet) this.error = null;

		if (this.waypoints.length < 2) {
			this.route = null;
			this.samples = [];
			this.hoverDist = null;
			this.lone = null;
			this.busy = false;
			if (this.waypoints.length === 1) {
				try {
					const snap = await api.getSnap(this.waypoints[0], this.profile, abort.signal);
					if (!stale()) this.lone = snap;
				} catch (e) {
					if (stale() || abort.signal.aborted) return true;
					if (!quiet) this.error = e instanceof ApiError && e.code === 'no_snap' ? 'Nothing rideable within 300 m of that point.' : (e as Error).message;
					return false;
				}
			}
			return true;
		}

		this.busy = true;
		try {
			const route = await api.postRoute(this.waypoints, this.profile, this.avoid, abort.signal);
			if (stale()) return true;
			this.route = route;
			this.lone = null;
			if (!preview) {
				this.hoverDist = null;
				this.#loadSamples(route, seq);
			}
			return true;
		} catch (e) {
			if (stale() || abort.signal.aborted) return true;
			if (!preview && !quiet) this.error = describe(e);
			return false;
		} finally {
			if (!stale()) this.busy = false;
		}
	}

	async #loadSamples(route: RouteFeature, seq: number) {
		try {
			const r = await api.postElevationLine(route.geometry.coordinates);
			if (seq === this.#seq) this.samples = r.samples;
		} catch {
			if (seq === this.#seq) this.samples = [];
		}
	}

	// ---- saved routes -----------------------------------------------------------------------------

	async refreshSaved() {
		try {
			this.saved = await api.listRoutes();
		} catch {
			this.saved = [];
		}
	}

	#payload(name: string) {
		const r = this.route!;
		return { name, profile: this.profile, waypoints: this.waypoints, geometry: r.geometry, stats: r.properties };
	}

	defaultName(): string {
		const km = this.route ? Math.round(this.route.properties.distance_m / 1000) : 0;
		return `${this.profiles.find((p) => p.id === this.profile)?.name ?? 'Route'} ${km} km`;
	}

	async save(): Promise<boolean> {
		if (!this.route) return false;
		const name = this.name.trim() || this.defaultName();
		try {
			const saved = this.savedId == null ? await api.createRoute(this.#payload(name)) : await api.updateRoute(this.savedId, this.#payload(name));
			this.savedId = saved.id;
			this.name = saved.name;
			this.dirty = false;
			await this.refreshSaved();
			return true;
		} catch (e) {
			this.error = `Could not save: ${(e as Error).message}`;
			return false;
		}
	}

	/** Open a saved route exactly as it was saved; it is only re-routed once edited. */
	async load(id: number): Promise<RouteFeature | null> {
		try {
			const r = await api.getRoute(id);
			this.#seq++;
			this.#abort?.abort();
			this.#past = [];
			this.#future = [];
			this.error = null;
			this.busy = false;
			this.waypoints = r.waypoints ?? [];
			this.avoid = [];
			if (this.profiles.some((p) => p.id === r.profile)) this.profile = r.profile;
			this.name = r.name;
			this.savedId = r.id;
			this.dirty = false;
			this.lone = null;
			this.hoverDist = null;
			if (r.geometry?.coordinates?.length && r.stats?.segments) {
				this.route = { type: 'Feature', geometry: r.geometry, properties: r.stats as RouteFeature['properties'] };
				this.#loadSamples(this.route, this.#seq);
			} else {
				await this.#reroute(false);
			}
			return this.route;
		} catch (e) {
			this.error = `Could not open that route: ${(e as Error).message}`;
			return null;
		}
	}

	async rename(id: number, name: string) {
		if (!name.trim()) return;
		await api.updateRoute(id, { name: name.trim() });
		if (id === this.savedId) this.name = name.trim();
		await this.refreshSaved();
	}

	async duplicate(id: number) {
		const r = await api.getRoute(id);
		await api.createRoute({ name: `${r.name} (copy)`, profile: r.profile, waypoints: r.waypoints, geometry: r.geometry, stats: r.stats });
		await this.refreshSaved();
	}

	async remove(id: number) {
		await api.deleteRoute(id);
		if (id === this.savedId) this.savedId = null;
		await this.refreshSaved();
	}

	// ---- export / import --------------------------------------------------------------------------

	async exportGpx() {
		if (!this.route) return;
		try {
			await api.downloadGpx(this.#payload(this.name.trim() || this.defaultName()));
		} catch (e) {
			this.error = `GPX export failed: ${(e as Error).message}`;
		}
	}

	async copyGeoJson(): Promise<boolean> {
		if (!this.route) return false;
		const feature = { ...this.route, properties: { name: this.name.trim() || this.defaultName(), ...this.route.properties } };
		try {
			await navigator.clipboard.writeText(JSON.stringify(feature));
			return true;
		} catch {
			this.error = 'The browser would not allow copying to the clipboard.';
			return false;
		}
	}

	async setImported(track: ImportedTrack | null) {
		this.imported = track;
		if (!track) return;
		try {
			const r = await api.postElevationLine(track.coordinates);
			if (this.imported === track) this.imported = { ...track, ascent_m: r.ascent_m };
		} catch {
			/* no DEM: distance only */
		}
	}

	setSpeed(v: number) {
		if (!(v >= 3 && v <= 60)) return;
		this.speedKmh = v;
		localStorage.setItem(SPEED_KEY, String(v));
	}
}

function describe(e: unknown): string {
	if (e instanceof ApiError) {
		if (e.code === 'no_snap') return `Nothing this profile can ride within 300 m of waypoint ${e.waypoint}.`;
		if (e.code === 'no_route') return `No legal route from waypoint ${e.waypoint} to the next one with this profile.`;
		if (e.status === 503) return 'Routing is not available yet: run osm-import, then restart the server.';
	}
	return e instanceof Error ? e.message : String(e);
}

export const builder = new Builder();
