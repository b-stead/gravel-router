// End-to-end smoke tests against the Surrey Hills fixture (see scripts/e2e-server.sh).

import { expect, test, type Page } from '@playwright/test';

// Villages inside the fixture extract.
const SHERE: [number, number] = [-0.464, 51.219];
const PEASLAKE: [number, number] = [-0.4477, 51.1905];
const HOLMBURY: [number, number] = [-0.412, 51.188];

interface Handle {
	map: {
		project(p: [number, number]): { x: number; y: number };
		loaded(): boolean;
		getLayer(id: string): unknown;
		getSource(id: string): unknown;
		querySourceFeatures(id: string): unknown[];
		queryRenderedFeatures(arg?: unknown, opts?: unknown): unknown[];
	};
	builder: {
		waypoints: [number, number][];
		busy: boolean;
		route: { properties: { distance_m: number; legs: unknown[]; breakdown: { by_rideable: Record<string, number> } } } | null;
	};
}
declare global {
	interface Window {
		__gravel: Handle;
	}
}

async function openMap(page: Page) {
	await page.goto('/#12.2/51.2020/-0.4400');
	await page.waitForFunction(() => window.__gravel?.map.loaded() && !!window.__gravel.map.getLayer('route-line'));
}

/** Screen position of a lon/lat, relative to the page. */
async function at(page: Page, p: [number, number]) {
	const box = (await page.locator('.maplibregl-canvas').boundingBox())!;
	const pt = await page.evaluate((p) => window.__gravel.map.project(p), p);
	return { x: box.x + pt.x, y: box.y + pt.y };
}

async function clickMap(page: Page, p: [number, number]) {
	const { x, y } = await at(page, p);
	await page.mouse.click(x, y);
}

/** Wait until the builder holds a finished route with `n` waypoints. */
async function routed(page: Page, n: number) {
	await page.waitForFunction((n) => {
		const b = window.__gravel.builder;
		return b.waypoints.length === n && !b.busy && (b.route?.properties.legs.length ?? 0) === n - 1;
	}, n);
}

const distanceKm = async (page: Page) => parseFloat(await page.locator('.stats b').first().innerText());

test('two clicks make a route with a line on the map and non-zero stats', async ({ page }) => {
	await openMap(page);
	await clickMap(page, SHERE);
	await expect(page.locator('.wp-marker')).toHaveCount(1);
	await clickMap(page, PEASLAKE);
	await routed(page, 2);

	await expect(page.locator('.wp-marker')).toHaveCount(2);
	expect(await distanceKm(page)).toBeGreaterThan(2);
	// the route line is in the map's source and actually drawn
	await page.waitForFunction(() => window.__gravel.map.querySourceFeatures('route').length > 0);
	const drawn = await page.evaluate(() => window.__gravel.map.queryRenderedFeatures(undefined, { layers: ['route-line'] }).length);
	expect(drawn).toBeGreaterThan(0);
	// nothing illegal, and the legal bar says so
	const no = await page.evaluate(() => window.__gravel.builder.route!.properties.breakdown.by_rideable.no);
	expect(no).toBe(0);
	await expect(page.getByText('Legal status')).toBeVisible();
	// the paths layer came from the fixture import
	expect(await page.evaluate(() => !!window.__gravel.map.getLayer('paths-line'))).toBe(true);
});

test('editing: via point by dragging the line, moving and removing waypoints, undo and keyboard', async ({ page }) => {
	await openMap(page);
	await clickMap(page, SHERE);
	await clickMap(page, HOLMBURY);
	await routed(page, 2);
	const direct = await distanceKm(page);

	// pull the middle of the line out to Peaslake: a third waypoint appears between the two
	const mid = await page.evaluate(() => {
		const c = (window.__gravel.builder.route as unknown as { geometry: { coordinates: number[][] } }).geometry.coordinates;
		return c[Math.floor(c.length / 2)].slice(0, 2) as [number, number];
	});
	const from = await at(page, mid);
	const to = await at(page, PEASLAKE);
	await page.mouse.move(from.x, from.y);
	await page.mouse.down();
	await page.mouse.move((from.x + to.x) / 2, (from.y + to.y) / 2, { steps: 5 });
	await page.mouse.move(to.x, to.y, { steps: 5 });
	await page.mouse.up();
	await routed(page, 3);
	await expect(page.locator('.wp-marker')).toHaveCount(3);
	const via = await page.evaluate(() => window.__gravel.builder.waypoints[1]);
	expect(Math.abs(via[0] - PEASLAKE[0])).toBeLessThan(0.003);
	expect(Math.abs(via[1] - PEASLAKE[1])).toBeLessThan(0.003);

	// undo takes it away again, redo brings it back
	await page.getByRole('button', { name: 'Undo' }).click();
	await routed(page, 2);
	expect(await distanceKm(page)).toBeCloseTo(direct, 1);
	await page.getByRole('button', { name: 'Redo' }).click();
	await routed(page, 3);

	// drag the last waypoint somewhere else
	const before = await page.evaluate(() => window.__gravel.builder.waypoints[2]);
	const marker = page.locator('.wp-marker').nth(2);
	const mb = (await marker.boundingBox())!;
	await page.mouse.move(mb.x + mb.width / 2, mb.y + mb.height / 2);
	await page.mouse.down();
	await page.mouse.move(mb.x + 60, mb.y - 80, { steps: 6 });
	await page.mouse.up();
	await routed(page, 3);
	const after = await page.evaluate(() => window.__gravel.builder.waypoints[2]);
	expect(after).not.toEqual(before);

	// clicking a waypoint removes it; Backspace removes the last; R reverses
	await page.locator('.wp-marker').nth(1).click();
	await routed(page, 2);
	const first = await page.evaluate(() => window.__gravel.builder.waypoints[0]);
	await page.keyboard.press('r');
	await page.waitForFunction((f) => {
		const w = window.__gravel.builder.waypoints;
		return w.length === 2 && w[1][0] === f[0] && w[1][1] === f[1] && !window.__gravel.builder.busy;
	}, first);
	await page.keyboard.press('Backspace');
	await expect(page.locator('.wp-marker')).toHaveCount(1);
});

test('a click far from anything rideable is refused without losing the route', async ({ page }) => {
	await openMap(page);
	await clickMap(page, SHERE);
	await clickMap(page, PEASLAKE);
	await routed(page, 2);
	// the fixture ends a few kilometres north of here: nothing to snap to
	await page.evaluate(() => (window.__gravel.map as unknown as { jumpTo(o: unknown): void }).jumpTo({ center: [-0.44, 51.33], zoom: 12 }));
	await clickMap(page, [-0.44, 51.34]);
	await expect(page.getByRole('alert')).toContainText('300 m');
	await expect(page.locator('.wp-marker')).toHaveCount(2);
	expect(await page.evaluate(() => window.__gravel.builder.route !== null)).toBe(true);
});

test('save, reload and export', async ({ page }) => {
	await openMap(page);
	await clickMap(page, SHERE);
	await clickMap(page, PEASLAKE);
	await routed(page, 2);
	const km = await distanceKm(page);

	const name = `Smoke ${Date.now()}`;
	await page.getByLabel('Route name').fill(name);
	await page.getByRole('button', { name: 'Save', exact: true }).click();
	await expect(page.getByRole('button', { name: 'Saved', exact: true })).toBeVisible();
	const row = page.locator('li', { hasText: name });
	await expect(row).toBeVisible();

	// GPX download of the unsaved-route endpoint
	const download = page.waitForEvent('download');
	await page.getByRole('button', { name: 'Download GPX' }).click();
	const file = await (await download).path();
	const gpx = (await import('node:fs')).readFileSync(file, 'utf8');
	expect(gpx).toContain('<gpx version="1.1"');
	expect(gpx).toContain(`<name>${name}</name>`);
	expect((gpx.match(/<trkpt /g) ?? []).length).toBeGreaterThan(10);
	expect((gpx.match(/<rtept /g) ?? []).length).toBe(2);

	// a fresh page load still lists it, and opening it restores the same route
	await page.reload();
	await page.waitForFunction(() => window.__gravel?.map.loaded() && !!window.__gravel.map.getLayer('route-line'));
	await page.locator('li', { hasText: name }).getByTitle('Open this route').click();
	await routed(page, 2);
	expect(await distanceKm(page)).toBeCloseTo(km, 1);
	await expect(page.locator('.wp-marker')).toHaveCount(2);

	// the saved-route GPX endpoint agrees
	const id = await page.evaluate(() => (window.__gravel.builder as unknown as { savedId: number }).savedId);
	const res = await page.request.get(`/api/routes/${id}.gpx`);
	expect(res.ok()).toBe(true);
	expect(await res.text()).toContain('<trkseg>');

	// tidy up
	page.once('dialog', (d) => d.accept());
	await page.locator('li', { hasText: name }).hover();
	await page.locator('li', { hasText: name }).getByTitle('Delete').click();
	await expect(page.locator('li', { hasText: name })).toHaveCount(0);
});

test('explore mode hides the builder and filters the paths layer', async ({ page }) => {
	await openMap(page);
	await clickMap(page, SHERE);
	await clickMap(page, PEASLAKE);
	await routed(page, 2);
	await page.getByRole('tab', { name: 'Explore' }).click();
	await expect(page.getByText('Can I ride it?')).toBeVisible();
	await expect(page.locator('.wp-marker')).toHaveCount(0);

	// clicking the map no longer adds waypoints
	await clickMap(page, HOLMBURY);
	expect(await page.evaluate(() => window.__gravel.builder.waypoints.length)).toBe(2);

	const count = () => page.evaluate(() => window.__gravel.map.queryRenderedFeatures(undefined, { layers: ['paths-line', 'paths-no'] }).length);
	const all = await count();
	await page.getByLabel('Show only unpaved + rideable').check();
	await page.waitForTimeout(500);
	const filtered = await count();
	expect(all).toBeGreaterThan(0);
	expect(filtered).toBeGreaterThan(0);
	expect(filtered).toBeLessThan(all);

	await page.getByRole('tab', { name: 'Build' }).click();
	await expect(page.locator('.wp-marker')).toHaveCount(2);
});
