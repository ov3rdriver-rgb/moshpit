# Changelog

## Prototype (2026-10-22)
Single-file browser prototype in prototype/moshpit.html. This is the reference behaviour for M0 parity.

## M0: Engine port and parity harness (2026-10-22)
- pnpm monorepo (TypeScript 5.9 strict, Vitest 5 browser mode, ESLint, Prettier). `packages/engine` holds all 15 prototype effects and all 6 base-mix modes behind `defineEffect` and typed param schemas (`num`/`enumP`/`bool`/`color`/`text`/`source`, with `animatable` and `visibleWhen`).
- `pnpm goldens` drives the prototype in headless Chromium and writes 44 goldens: every effect alone, every base-mix mode, 18 extra mode cases and all 6 recipes, at seed 4417 and 512px. It also writes the prototype's param schemas.
- Golden parity: 42 of 44 cases are pixel-exact. Face swap and face ghost are within 0.02 mean delta (canvas resampling), and every case has SSIM of 0.999 or better. The engine's schemas match the prototype's (keys, kinds, defaults, ranges, options). Total: 67 tests passing.
- v1 presets and recipes import into the engine's `Still` model, with legacy seed keys so they render the same as in the prototype.
- Bench (`pnpm bench`, this laptop): the default chain at 1024px takes about 158 ms against the 120 ms budget. About 25 ms of every render is source fitting and canvas readback, which the per-stage cache (M5) removes. The gap is left open until M5, as the roadmap plans.
