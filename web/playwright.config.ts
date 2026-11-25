import { defineConfig } from '@playwright/test';

const port = Number(process.env.E2E_PORT ?? 8788);

export default defineConfig({
	testDir: 'tests',
	timeout: 60_000,
	fullyParallel: false,
	workers: 1,
	reporter: process.env.CI ? 'github' : 'list',
	use: {
		baseURL: `http://localhost:${port}`,
		viewport: { width: 1280, height: 800 },
		// WebGL in headless Chromium without a GPU
		launchOptions: { args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'] },
		trace: 'retain-on-failure'
	},
	webServer: {
		command: '../scripts/e2e-server.sh',
		url: `http://localhost:${port}/api/health`,
		reuseExistingServer: !process.env.CI,
		timeout: 600_000,
		stdout: 'pipe'
	}
});
