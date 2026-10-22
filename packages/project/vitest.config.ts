import { defineConfig } from 'vitest/config';

// Pure document logic: runs in Node.
export default defineConfig({ test: { include: ['test/**/*.test.ts'] } });
