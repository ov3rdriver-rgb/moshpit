import { defineConfig } from 'vitest/config';
import { playwright } from '@vitest/browser-playwright';

// The native engine's parity oracle (docs/NATIVE-PLAN.md §6): renders reference PNGs with this engine for the
// Rust port to match. Not part of `pnpm test`; run with `pnpm --filter @moshpit/engine oracle`.
export default defineConfig({
  server: { fs: { allow: ['../..'] } },
  test: {
    include: ['oracle/**/*.oracle.ts'],
    testTimeout: 600_000,
    browser: { enabled: true, headless: true, provider: playwright(), instances: [{ browser: 'chromium' }] },
  },
});
