import { defineConfig } from 'vitest/config';

// ffmpeg wrappers run in Node against the bundled binary (fetch it with `node tools/ffmpeg/fetch.mjs`).
export default defineConfig({ test: { include: ['test/**/*.test.ts'], testTimeout: 60_000 } });
