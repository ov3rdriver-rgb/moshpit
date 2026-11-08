import { defineConfig } from 'vitest/config';

// The native command layer's references (pnpm --filter @moshpit/project oracle): the project tests and the extra
// scenarios, with every command recorded (oracle/trace.setup.ts).
export default defineConfig({
  test: { include: ['test/**/*.test.ts', 'oracle/**/*.oracle.ts'], setupFiles: ['oracle/trace.setup.ts'], isolate: true },
});
