import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

// In dev the Rust server (port 8787) owns the API, tiles and assets; Vite only serves the app.
const backend = process.env.GRAVEL_BACKEND ?? 'http://localhost:8787';
const proxy = Object.fromEntries(
	['/api', '/tiles', '/assets', '/data'].map((p) => [p, { target: backend }])
);

export default defineConfig({
	plugins: [
		sveltekit({
			compilerOptions: {
				runes: ({ filename }) =>
					filename.split(/[/\\]/).includes('node_modules') ? undefined : true
			},
			adapter: adapter({ fallback: 'index.html' })
		})
	],
	worker: { format: 'es' },
	server: { proxy },
	preview: { proxy }
});
