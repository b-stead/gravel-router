// WGS84 -> British National Grid for the coordinate readout: Helmert datum shift + OS Transverse
// Mercator series, mirroring crates/dem/src/bng.rs. Good to a few metres.

const WGS84 = { a: 6378137.0, b: 6356752.314245 };
const AIRY = { a: 6377563.396, b: 6356256.909 };
const F0 = 0.9996012717;
const LAT0 = (49 * Math.PI) / 180;
const LON0 = (-2 * Math.PI) / 180;
const E0 = 400000;
const N0 = -100000;
const SEC = Math.PI / 648000;
const [TX, TY, TZ, S] = [-446.448, 125.157, -542.06, 1 + 20.4894e-6];
const [RX, RY, RZ] = [-0.1502 * SEC, -0.247 * SEC, -0.8421 * SEC];

export function wgs84ToBng(lon: number, lat: number): [number, number] {
	let phi = (lat * Math.PI) / 180;
	let lam = (lon * Math.PI) / 180;

	// geodetic -> cartesian on WGS84
	let e2 = 1 - (WGS84.b * WGS84.b) / (WGS84.a * WGS84.a);
	let nu = WGS84.a / Math.sqrt(1 - e2 * Math.sin(phi) ** 2);
	const x = nu * Math.cos(phi) * Math.cos(lam);
	const y = nu * Math.cos(phi) * Math.sin(lam);
	const z = (1 - e2) * nu * Math.sin(phi);

	// Helmert to OSGB36
	const x2 = TX + S * x - RZ * y + RY * z;
	const y2 = TY + RZ * x + S * y - RX * z;
	const z2 = TZ - RY * x + RX * y + S * z;

	// cartesian -> geodetic on Airy 1830
	e2 = 1 - (AIRY.b * AIRY.b) / (AIRY.a * AIRY.a);
	lam = Math.atan2(y2, x2);
	const r = Math.hypot(x2, y2);
	phi = Math.atan(z2 / (r * (1 - e2)));
	for (let i = 0; i < 8; i++) {
		nu = AIRY.a / Math.sqrt(1 - e2 * Math.sin(phi) ** 2);
		phi = Math.atan((z2 + e2 * nu * Math.sin(phi)) / r);
	}

	// Transverse Mercator
	const sin = Math.sin(phi);
	const cos = Math.cos(phi);
	const t2 = Math.tan(phi) ** 2;
	const t4 = t2 * t2;
	nu = (AIRY.a * F0) / Math.sqrt(1 - e2 * sin * sin);
	const rho = (AIRY.a * F0 * (1 - e2)) / (1 - e2 * sin * sin) ** 1.5;
	const eta2 = nu / rho - 1;
	const n = (AIRY.a - AIRY.b) / (AIRY.a + AIRY.b);
	const [n2, n3] = [n * n, n * n * n];
	const [d, s] = [phi - LAT0, phi + LAT0];
	const M =
		AIRY.b *
		F0 *
		((1 + n + 1.25 * n2 + 1.25 * n3) * d -
			(3 * n + 3 * n2 + 2.625 * n3) * Math.sin(d) * Math.cos(s) +
			(1.875 * n2 + 1.875 * n3) * Math.sin(2 * d) * Math.cos(2 * s) -
			(35 / 24) * n3 * Math.sin(3 * d) * Math.cos(3 * s));
	const I = M + N0;
	const II = (nu / 2) * sin * cos;
	const III = (nu / 24) * sin * cos ** 3 * (5 - t2 + 9 * eta2);
	const IIIA = (nu / 720) * sin * cos ** 5 * (61 - 58 * t2 + t4);
	const IV = nu * cos;
	const V = (nu / 6) * cos ** 3 * (nu / rho - t2);
	const VI = (nu / 120) * cos ** 5 * (5 - 18 * t2 + t4 + 14 * eta2 - 58 * t2 * eta2);
	const dl = lam - LON0;
	return [E0 + IV * dl + V * dl ** 3 + VI * dl ** 5, I + II * dl ** 2 + III * dl ** 4 + IIIA * dl ** 6];
}

/** Two-letter OS grid reference at 10 m precision, e.g. "NN 1667 7128"; empty outside the grid. */
export function gridRef(e: number, n: number): string {
	if (e < 0 || n < 0 || e >= 700000 || n >= 1300000) return '';
	const L = 'ABCDEFGHJKLMNOPQRSTUVWXYZ';
	const e100 = Math.floor(e / 100000);
	const n100 = Math.floor(n / 100000);
	const l1 = 19 - n100 - ((19 - n100) % 5) + Math.floor((e100 + 10) / 5);
	const l2 = (((19 - n100) * 5) % 25) + (e100 % 5);
	const pad = (v: number) => String(Math.floor((v % 100000) / 10)).padStart(4, '0');
	return `${L[l1]}${L[l2]} ${pad(e)} ${pad(n)}`;
}
