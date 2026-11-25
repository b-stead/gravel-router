<script lang="ts">
	import { fmtKm } from '#lib/route/geo.ts';

	interface Item {
		key: string;
		label: string;
		metres: number;
		colour: string;
	}
	let { title, items }: { title: string; items: Item[] } = $props();

	const total = $derived(items.reduce((s, i) => s + i.metres, 0));
	const pct = (m: number) => (total > 0 ? (m / total) * 100 : 0);
</script>

<section>
	<h4>{title}</h4>
	<div class="bar" role="img" aria-label={items.map((i) => `${i.label} ${pct(i.metres).toFixed(0)}%`).join(', ')}>
		{#each items.filter((i) => i.metres > 0) as i (i.key)}
			<span style:width="{pct(i.metres)}%" style:background={i.colour} title="{i.label}: {fmtKm(i.metres)}"></span>
		{/each}
	</div>
	<ul>
		{#each items as i (i.key)}
			<li class:zero={i.metres <= 0}>
				<i style:background={i.colour}></i>
				<span class="label">{i.label}</span>
				<span class="num">{fmtKm(i.metres)}</span>
				<span class="num pct">{pct(i.metres).toFixed(0)}%</span>
			</li>
		{/each}
	</ul>
</section>

<style>
	h4 {
		margin: 0 0 4px;
		font-size: 11px;
		text-transform: uppercase;
		letter-spacing: 0.05em;
		color: var(--fg-muted);
	}
	.bar {
		display: flex;
		height: 10px;
		border-radius: 5px;
		overflow: hidden;
		background: var(--bg-sunken);
		gap: 1px;
	}
	ul {
		list-style: none;
		margin: 5px 0 0;
		padding: 0;
		display: grid;
		gap: 1px;
	}
	li {
		display: grid;
		grid-template-columns: 10px 1fr auto 34px;
		align-items: center;
		gap: 6px;
		font-size: 12px;
	}
	li.zero {
		color: var(--fg-muted);
	}
	i {
		width: 9px;
		height: 9px;
		border-radius: 2px;
	}
	.num {
		font-variant-numeric: tabular-nums;
		text-align: right;
	}
	.pct {
		color: var(--fg-muted);
	}
</style>
