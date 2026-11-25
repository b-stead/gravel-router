// Thin typed wrappers over the server API. All coordinates are WGS84 [lon, lat].

export async function getJson<T>(url: string, init?: RequestInit): Promise<T> {
	const r = await fetch(url, init);
	if (!r.ok) {
		let msg = `${r.status} ${r.statusText}`;
		try {
			msg = (await r.json()).error ?? msg;
		} catch {
			/* not JSON */
		}
		throw new Error(msg);
	}
	return r.json();
}

export async function elevationAt(lon: number, lat: number, signal?: AbortSignal): Promise<number | null> {
	const r = await getJson<{ elevation_m: number | null }>(
		`/api/elevation?lon=${lon.toFixed(5)}&lat=${lat.toFixed(5)}`,
		{ signal }
	);
	return r.elevation_m;
}
