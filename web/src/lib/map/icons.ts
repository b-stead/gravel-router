// POI badges drawn to canvas (ported from the poster viewer): a pin, a wave badge and a bike badge.

function canvas(w: number, h: number, scale: number) {
	const c = document.createElement('canvas');
	c.width = w;
	c.height = h;
	const g = c.getContext('2d')!;
	g.scale(scale, scale);
	return { c, g };
}

function badge(g: CanvasRenderingContext2D, colour: string) {
	g.beginPath();
	g.arc(12, 12, 10.5, 0, Math.PI * 2);
	g.fillStyle = colour;
	g.fill();
	g.lineWidth = 1.6;
	g.strokeStyle = '#fff';
	g.stroke();
	g.lineCap = 'round';
	g.lineJoin = 'round';
}

export function pinImage(colour: string, size = 48): ImageData {
	const { c, g } = canvas(size, Math.round(size * 1.4), size / 20);
	g.beginPath();
	g.moveTo(10, 27);
	g.bezierCurveTo(10, 27, 1.5, 15.5, 1.5, 10);
	g.arc(10, 10, 8.5, Math.PI, 0);
	g.bezierCurveTo(18.5, 15.5, 10, 27, 10, 27);
	g.closePath();
	g.fillStyle = colour;
	g.fill();
	g.lineWidth = 1.6;
	g.strokeStyle = '#fff';
	g.stroke();
	g.beginPath();
	g.arc(10, 10, 3.2, 0, Math.PI * 2);
	g.fillStyle = '#fff';
	g.fill();
	return g.getImageData(0, 0, c.width, c.height);
}

export function waveImage(colour: string, size = 48): ImageData {
	const { c, g } = canvas(size, size, size / 24);
	badge(g, colour);
	g.lineWidth = 2.1;
	g.beginPath();
	g.moveTo(4.5, 14.5);
	g.bezierCurveTo(7, 10, 9.5, 10, 12, 14.5);
	g.bezierCurveTo(14.5, 10, 17, 10, 19.5, 14.5);
	g.stroke();
	g.beginPath();
	g.moveTo(4.5, 10);
	g.bezierCurveTo(8, 6, 11, 6, 12.5, 9);
	g.stroke();
	return g.getImageData(0, 0, c.width, c.height);
}

export function bikeImage(colour: string, size = 48): ImageData {
	const { c, g } = canvas(size, size, size / 24);
	badge(g, colour);
	g.lineWidth = 1.5;
	for (const cx of [7.2, 16.8]) {
		g.beginPath();
		g.arc(cx, 14.5, 3.6, 0, Math.PI * 2);
		g.stroke();
	}
	g.beginPath(); // frame
	g.moveTo(7.2, 14.5);
	g.lineTo(10.2, 8.5);
	g.lineTo(15.2, 8.5);
	g.lineTo(16.8, 14.5);
	g.lineTo(12.2, 14.5);
	g.lineTo(10.2, 8.5);
	g.stroke();
	g.beginPath(); // bars
	g.moveTo(14.2, 8.5);
	g.lineTo(13.4, 6.4);
	g.lineTo(15.4, 6.4);
	g.stroke();
	g.beginPath(); // saddle
	g.moveTo(10.2, 8.5);
	g.lineTo(9.2, 6.6);
	g.stroke();
	return g.getImageData(0, 0, c.width, c.height);
}

export function poiImage(symbol: string | undefined, colour: string): ImageData {
	return symbol === 'wave' ? waveImage(colour) : symbol === 'bike' ? bikeImage(colour) : pinImage(colour);
}
