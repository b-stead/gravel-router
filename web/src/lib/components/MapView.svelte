<script lang="ts">
	import { Map as MlMap, AttributionControl, NavigationControl, Popup, ScaleControl, setWorkerUrl } from 'maplibre-gl';
	// MapLibre 6 resolves its worker relative to its own module URL, which a bundled build does not
	// preserve; have Vite bundle the worker (and the chunk it shares with the main thread) explicitly.
	import workerUrl from 'maplibre-gl/dist/maplibre-gl-worker.mjs?worker&url';
	import { onMount } from 'svelte';
	import { elevationAt } from '#lib/api.ts';
	import { gridRef, wgs84ToBng } from '#lib/map/bng.ts';
	import { addOverlays, poiLayerId, popupLayers } from '#lib/map/overlays.ts';
	import { PATHS_HIT_LAYER, pathTooltip, type PathProps } from '#lib/map/paths.ts';
	import { mapState, type StyleName } from '#lib/map/state.svelte.ts';
	import { loadStyle } from '#lib/map/style.ts';
	import { builder } from '#lib/route/builder.svelte.ts';
	import { addRouteLayers, attachRouteInteractions, drawCursor, drawImported, drawRoute, WaypointMarkers } from '#lib/route/layer.ts';

	setWorkerUrl(workerUrl);

	let el: HTMLDivElement;

	/** Switch base style; overlays are rebuilt by the `style.load` handler. */
	async function applyStyle(map: MlMap, name: StyleName) {
		mapState.status = `Loading ${name} style…`;
		try {
			const style = await loadStyle(name);
			mapState.baseMapMissing = style.name === 'fallback';
			map.setStyle(style, { diff: false });
		} catch (e) {
			mapState.status = `Could not load the ${name} style: ${(e as Error).message}`;
		}
	}

	function popupContent(props: Record<string, unknown>): HTMLElement {
		const root = document.createElement('div');
		const title = document.createElement('b');
		title.textContent = String(props.name ?? props.name1 ?? 'Feature');
		root.append(title);
		for (const [k, v] of Object.entries(props)) {
			if (k === 'name' || v === '' || v == null) continue;
			const row = document.createElement('div');
			row.textContent = `${k}: ${typeof v === 'number' ? v.toFixed(2) : v}`;
			root.append(row);
		}
		return root;
	}

	onMount(() => {
		const map = new MlMap({
			container: el,
			center: [-3.5, 55.3],
			zoom: 5.3,
			minZoom: 4,
			maxZoom: 18,
			hash: true,
			attributionControl: false
		});
		map.addControl(new NavigationControl({ visualizePitch: true }), 'top-right');
		map.addControl(new ScaleControl({ maxWidth: 160, unit: 'metric' }), 'bottom-right');
		map.addControl(
			new AttributionControl({
				compact: true,
				customAttribution: 'Paths © OpenStreetMap contributors · Relief: OS Terrain 50 · NNRs: NE / NatureScot / NRW (OGL v3)'
			}),
			'bottom-right'
		);

		const markers = new WaypointMarkers(map);
		const detach = attachRouteInteractions(map);
		map.on('style.load', async () => {
			await addOverlays(map);
			if (!map.getLayer('route-line')) addRouteLayers(map);
			drawCursor(map);
			for (const k of Object.keys(mapState.poiConfig)) {
				const id = poiLayerId(k);
				map.on('mouseenter', id, () => (map.getCanvas().style.cursor = 'pointer'));
				map.on('mouseleave', id, () => (map.getCanvas().style.cursor = ''));
			}
			mapState.status = '';
		});

		// feature popups belong to explore mode; in build mode a click places a waypoint
		map.on('click', (e) => {
			if (builder.mode !== 'explore') return;
			const f = map.queryRenderedFeatures(e.point, { layers: popupLayers(map) })[0];
			if (f) new Popup({ maxWidth: '320px' }).setLngLat(e.lngLat).setDOMContent(popupContent(f.properties)).addTo(map);
		});

		// hover tooltip for the paths layer
		const tip = new Popup({ closeButton: false, closeOnClick: false, offset: 12, maxWidth: '300px', className: 'path-popup' });
		let tipFor: unknown = null;
		map.on('mousemove', (e) => {
			if (mapState.tooltipsSuppressed || !map.getLayer(PATHS_HIT_LAYER) || map.getZoom() < 11) {
				tip.remove();
				tipFor = null;
				return;
			}
			const f = map.queryRenderedFeatures(e.point, { layers: [PATHS_HIT_LAYER] })[0];
			if (!f) {
				tip.remove();
				tipFor = null;
				return;
			}
			if (f.id !== tipFor) {
				tipFor = f.id;
				tip.setDOMContent(pathTooltip(f.properties as PathProps));
			}
			tip.setLngLat(e.lngLat).addTo(map);
		});

		let timer: ReturnType<typeof setTimeout> | undefined;
		let pending: AbortController | undefined;
		map.on('mousemove', (ev) => {
			const { lng, lat } = ev.lngLat;
			const [easting, northing] = wgs84ToBng(lng, lat);
			mapState.cursor = { lon: lng, lat, easting, northing, gridRef: gridRef(easting, northing) };
			clearTimeout(timer);
			timer = setTimeout(async () => {
				pending?.abort();
				pending = new AbortController();
				try {
					mapState.elevation = await elevationAt(lng, lat, pending.signal);
				} catch {
					/* aborted or server down: keep the last value */
				}
			}, 250);
		});
		map.on('mouseout', () => {
			tip.remove();
			tipFor = null;
			clearTimeout(timer);
			mapState.cursor = null;
			mapState.elevation = null;
		});
		const zoom = () => (mapState.zoom = map.getZoom());
		map.on('zoom', zoom);
		zoom();

		const ro = new ResizeObserver(() => map.resize());
		ro.observe(el);

		mapState.map = map;
		// handle for the end-to-end tests and for poking at things from the console
		(window as unknown as Record<string, unknown>).__gravel = { map, builder, mapState };
		let current = mapState.style;
		applyStyle(map, current);
		const stop = $effect.root(() => {
			$effect(() => {
				drawRoute(map, builder.route);
				void builder.waypoints;
				void builder.lone;
				void builder.mode;
				markers.sync();
			});
			$effect(() => {
				void builder.hoverDist;
				drawCursor(map);
			});
			$effect(() => {
				void builder.imported;
				drawImported(map);
			});
			$effect(() => {
				// the route stays visible in explore mode but cannot be edited there
				map.getCanvas().classList.toggle('building', builder.mode === 'build' && builder.routingAvailable);
			});
			$effect(() => {
				const next = mapState.style;
				if (next !== current) {
					current = next;
					applyStyle(map, next);
				}
			});
		});

		return () => {
			stop();
			detach();
			markers.destroy();
			clearTimeout(timer);
			ro.disconnect();
			mapState.map = null;
			map.remove();
		};
	});
</script>

<div class="map" bind:this={el}></div>

<style>
	.map {
		position: absolute;
		inset: 0;
		background: #cfe3f0;
	}
	.map :global(canvas.building) {
		cursor: crosshair;
	}
</style>
