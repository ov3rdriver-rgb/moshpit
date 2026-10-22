import { defineConfig } from 'vitest/config';
import { playwright } from '@vitest/browser-playwright';

// The engine draws through OffscreenCanvas, so tests run in real Chromium.
export default defineConfig({
  test: {
    include: ['test/**/*.test.ts'],
    testTimeout: 60_000,
    browser: { enabled: true, headless: true, provider: playwright(), instances: [{ browser: 'chromium' }] },
  },
});
