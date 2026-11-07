import { defineConfig } from 'vitest/config';

// The native port's reference analysis (pnpm --filter @moshpit/media oracle).
export default defineConfig({ test: { include: ['test/**/*.oracle.ts'], testTimeout: 60_000 } });
