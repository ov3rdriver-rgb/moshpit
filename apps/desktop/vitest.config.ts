import { playwright } from '@vitest/browser-playwright';
import { defineConfig } from 'vitest/config';

// State and file-format tests run in Node; the worker pool needs real Chromium (workers + OffscreenCanvas).
export default defineConfig({
  test: {
    projects: [
      {
        test: {
          name: 'node',
          include: ['test/**/*.test.ts'],
          exclude: ['test/**/*.browser.test.ts'],
          environment: 'node',
        },
      },
      {
        // Pre-bundled, so Vite doesn't discover it mid-run and reload (which kills the render workers).
        optimizeDeps: { include: ['@moshpit/engine > @mediapipe/tasks-vision'] },
        test: {
          name: 'browser',
          include: ['test/**/*.browser.test.ts'],
          testTimeout: 60_000,
          browser: {
            enabled: true,
            headless: true,
            provider: playwright(),
            instances: [{ browser: 'chromium' }],
          },
        },
      },
    ],
  },
});
