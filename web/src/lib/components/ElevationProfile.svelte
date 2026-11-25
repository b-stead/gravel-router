<script lang="ts">
	import { builder } from '#lib/route/builder.svelte.ts';
	import { SURFACE_COLOURS, SURFACE_LABELS } from '#lib/route/colours.ts';
	import { fmtKm } from '#lib/route/geo.ts';
	import type { SurfaceClass } from '#lib/route/types.ts';

	const H = 132;
	const PAD = { l: 34, r: 6, t: 8, b: 18 };
	let width = $state(316);

	const samples = $derived(builder.samples);
	const total = $derived(samples.length ? samples[samples.length - 1].d_m : 0);
	/** Route distances come from the route geometry, chart distances from the DEM walk; they differ by a hair. */
	const scale = $derived(total > 0 && builder.cum.length ? total / builder.cum[builder.cum.length - 1] : 1);

	const range = $derived.by(() => {
		let lo = Infinity;
		let hi = -Infinity;
		for (const s of samples) {
			lo = Math.min(lo, s.elev_m);
			hi = Math.max(hi, s.elev_m);
		}
		if (!isFinite(lo)) return { lo: 0, hi: 100 };
		// never exaggerate flat routes: show at least 60 m of relief
		const pad = Math.max(0, 60 - (hi - lo)) / 2;
		return { lo: Math.floor((lo - pad) / 10) * 10, hi: Math.ceil((hi + pad) / 10) * 10 };
	});

	const x = (d: number) => PAD.l + (total > 0 ? d / total : 0) * (width - PAD.l - PAD.r);
	const y = (z: number) => PAD.t + (1 - (z - range.lo) / (range.hi - range.lo || 1)) * (H - PAD.t - PAD.b);

	function elevAt(d: number): number {
		let lo = 0;
		let hi = samples.length - 1;
		if (hi < 0) return 0;
		while (hi - lo > 1) {
			const mid = (lo + hi) >> 1;
			if (samples[mid].d_m <= d) lo = mid;
			else hi = mid;
		}
		const span = samples[hi].d_m - samples[lo].d_m;
		const t = span > 0 ? Math.min(1, Math.max(0, (d - samples[lo].d_m) / span)) : 0;
		return samples[lo].elev_m + (samples[hi].elev_m - samples[lo].elev_m) * t;
	}

	const line = $derived(samples.map((s, i) => `${i ? 'L' : 'M'}${x(s.d_m).toFixed(1)},${y(s.elev_m).toFixed(1)}`).join(''));

	/** Runs of one surface class along the route, in chart distance. */
	const runs = $derived.by(() => {
		const out: { from: number; to: number; cls: SurfaceClass }[] = [];
		const r = builder.route;
		if (!r || !samples.length) return out;
		for (const [start, end, , cls] of r.properties.segments) {
			const from = (builder.cum[start] ?? 0) * scale;
			const to = (builder.cum[end] ?? 0) * scale;
			const last = out[out.length - 1];
			if (last && last.cls === cls) last.to = to;
			else out.push({ from, to, cls });
		}
		return out;
	});

	/** Filled area under the curve for one run. */
	function area(from: number, to: number): string {
		const base = (H - PAD.b).toFixed(1);
		let d = `M${x(from).toFixed(1)},${base}L${x(from).toFixed(1)},${y(elevAt(from)).toFixed(1)}`;
		for (const s of samples) {
			if (s.d_m > from && s.d_m < to) d += `L${x(s.d_m).toFixed(1)},${y(s.elev_m).toFixed(1)}`;
		}
		return `${d}L${x(to).toFixed(1)},${y(elevAt(to)).toFixed(1)}L${x(to).toFixed(1)},${base}Z`;
	}

	const xTicks = $derived.by(() => {
		const km = total / 1000;
		const step = [1, 2, 5, 10, 20, 25, 50, 100, 200, 500].find((s) => km / s <= 6) ?? 1000;
		const ticks: number[] = [];
		for (let t = 0; t <= km + 1e-9; t += step) ticks.push(t);
		return ticks;
	});

	const hover = $derived.by(() => {
		if (builder.hoverDist == null || !samples.length) return null;
		const d = Math.min(total, Math.max(0, builder.hoverDist * scale));
		const z = elevAt(d);
		const run = runs.find((r) => d >= r.from && d <= r.to);
		// gradient over the surrounding 100 m
		const grade = ((elevAt(Math.min(total, d + 50)) - elevAt(Math.max(0, d - 50))) / 100) * 100;
		return { d, z, x: x(d), y: y(z), cls: run?.cls, grade };
	});

	function move(e: MouseEvent) {
		const box = (e.currentTarget as SVGElement).getBoundingClientRect();
		const t = (e.clientX - box.left - PAD.l) / (box.width - PAD.l - PAD.r);
		builder.hoverDist = (Math.min(1, Math.max(0, t)) * total) / scale;
	}
</script>

<section bind:clientWidth={width}>
	<h4>
		Elevation
		{#if hover}
			<span class="readout">
				{fmtKm(hover.d)} · {Math.round(hover.z)} m · {Math.round(hover.grade) > 0 ? '+' : ''}{Math.round(hover.grade)}%{hover.cls ? ` · ${SURFACE_LABELS[hover.cls].toLowerCase()}` : ''}
			</span>
		{/if}
	</h4>
	{#if samples.length > 1}
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<svg {width} height={H} role="img" aria-label="Elevation profile" onmousemove={move} onmouseleave={() => (builder.hoverDist = null)}>
			{#each [range.lo, (range.lo + range.hi) / 2, range.hi] as z (z)}
				<line class="grid" x1={PAD.l} x2={width - PAD.r} y1={y(z)} y2={y(z)} />
				<text class="tick" x={PAD.l - 4} y={y(z) + 3} text-anchor="end">{Math.round(z)}</text>
			{/each}
			{#each runs as r, i (i)}
				<path d={area(r.from, r.to)} fill={SURFACE_COLOURS[r.cls]} opacity="0.75" />
			{/each}
			<path class="line" d={line} />
			{#each xTicks as t (t)}
				<text class="tick" x={x(t * 1000)} y={H - 5} text-anchor={t === 0 ? 'start' : 'middle'}>{t}{t === xTicks[xTicks.length - 1] ? ' km' : ''}</text>
			{/each}
			{#if hover}
				<line class="cursor" x1={hover.x} x2={hover.x} y1={PAD.t} y2={H - PAD.b} />
				<circle class="dot" cx={hover.x} cy={hover.y} r="3.5" />
			{/if}
		</svg>
	{:else}
		<p class="empty">{builder.route ? 'No elevation data for this route.' : ''}</p>
	{/if}
</section>

<style>
	h4 {
		margin: 0 0 2px;
		font-size: 11px;
		text-transform: uppercase;
		letter-spacing: 0.05em;
		color: var(--fg-muted);
		display: flex;
		justify-content: space-between;
		gap: 8px;
	}
	.readout {
		text-transform: none;
		letter-spacing: 0;
		color: var(--fg);
		font-variant-numeric: tabular-nums;
		white-space: nowrap;
	}
	svg {
		display: block;
		cursor: crosshair;
	}
	.grid {
		stroke: var(--border);
		stroke-width: 1;
	}
	.tick {
		font-size: 9.5px;
		fill: var(--fg-muted);
		font-variant-numeric: tabular-nums;
	}
	.line {
		fill: none;
		stroke: var(--fg);
		stroke-width: 1.4;
		stroke-linejoin: round;
	}
	.cursor {
		stroke: var(--accent);
		stroke-width: 1;
	}
	.dot {
		fill: #fff;
		stroke: var(--accent);
		stroke-width: 2;
	}
	.empty {
		margin: 0;
		color: var(--fg-muted);
		font-size: 12px;
	}
</style>
