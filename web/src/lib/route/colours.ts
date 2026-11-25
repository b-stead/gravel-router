import type { Rideable, SurfaceClass } from './types';

export const SURFACE_COLOURS: Record<SurfaceClass, string> = {
	paved: '#6b7280',
	gravel: '#c9893a',
	unpaved: '#7a5a3a',
	unknown: '#c4c8c2'
};
export const SURFACE_LABELS: Record<SurfaceClass, string> = {
	paved: 'Paved',
	gravel: 'Gravel',
	unpaved: 'Unpaved',
	unknown: 'Unknown surface'
};
export const SURFACE_ORDER: SurfaceClass[] = ['gravel', 'unpaved', 'unknown', 'paved'];

export const LEGAL_LABELS: Record<Rideable, string> = {
	allowed: 'Allowed',
	uncertain: 'Uncertain status',
	no: 'Not rideable'
};
export const LEGAL_ORDER: Rideable[] = ['allowed', 'uncertain', 'no'];
