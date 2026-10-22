# @moshpit/desktop

Electron app: `src/main` (windows, menus, dialogs, file I/O), `src/preload` (the typed `window.moshpit` bridge), `src/renderer` (React + Zustand UI, render worker pool), `src/shared` (the `.mosh` format and path helpers).

- `pnpm dev`, `pnpm build`, `pnpm dist`, `pnpm e2e` (from the repo root).
- Tests: `test/*.test.ts` run in Node, `test/*.browser.test.ts` in Chromium.
