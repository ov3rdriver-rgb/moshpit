# moshpit (command line)

Renders Moshpit projects without opening the editor. It runs the desktop app in command-line mode: a hidden window
with the same engine, render workers and ffmpeg encoders, so output matches the app.

```
moshpit render <project.mosh> -o <out> [--comp <name>] [--range <in>-<out>] [--size <px>] [--frame <n>] [--watch]
moshpit variations <project.mosh> -n <count> -o <dir> [--comp <name>] [--size <px>] [--frame <n>]
moshpit batch --recipe "<name>" --in <dir> -o <dir> [--variations <n>] [--size <px>]
```

- `render`: `-o` picks the format by extension: `.png` (one frame, `--frame`), `.mp4` (H.264), `.mov` (ProRes 4444),
  `.webm` (VP9), `.gif`, or `name_%05d.png` (a PNG sequence). `--range` is in frames, end exclusive. `--watch`
  re-renders whenever the project or its media change.
- `variations`: N PNGs of one frame with different seeds (spread from the comp's seed, so a run repeats).
- `batch`: every image in a folder through a recipe, N seeds each.

From the repo: `pnpm build` once, then `pnpm moshpit …`. With a packaged app, set `MOSHPIT_EXE` to its executable.
