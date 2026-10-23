import react from '@vitejs/plugin-react';
import { defineConfig } from 'electron-vite';

export default defineConfig({
  main: {},
  // Sandboxed preloads must be CommonJS.
  // Two preloads: the app window's, and the hidden Spout/Syphon window's.
  preload: { build: { rollupOptions: { input: { index: 'src/preload/index.ts', spout: 'src/preload/spout.ts' }, output: { format: 'cjs', entryFileNames: '[name].cjs' } } } },
  renderer: { plugins: [react()], worker: { format: 'es' } },
});
