import tseslint from 'typescript-eslint';

export default tseslint.config(
  { ignores: ['prototype/**', '**/node_modules/**', '**/dist/**', '**/out/**', '**/release/**', 'packages/engine/test/goldens/**', 'apps/desktop/resources/**', 'native/target/**'] },
  ...tseslint.configs.recommended,
  {
    files: ['packages/engine/src/**/*.ts'],
    rules: {
      'no-restricted-properties': ['error', { object: 'Math', property: 'random', message: 'Use ctx.rng; the engine must be deterministic.' }],
      'no-restricted-globals': ['error', 'document', 'window', 'OffscreenCanvas', 'ImageData'],
    },
  },
);
