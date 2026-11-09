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

## Control API and MCP server

While the app is open it runs a **control API**: WebSocket JSON-RPC 2.0 on `127.0.0.1`. The port and a random token
are in `~/.moshpit/control.json` (connect to `ws://127.0.0.1:<port>/?token=<token>`). Browser pages are refused.

Methods:
- `commands` lists every project command and `run {name, args}` runs one (undoable).
- `state`, `effects` and `recipes` describe the project and the catalogue.
- `setParam {effect, key, value}`, `loadRecipe {recipe, clip?}` and `trigger {action: "reseed" | "toggle", effect?}`.
- `render {frame?, size?, out?}` returns a PNG (base64), or writes it to `out`.
- `seek {frame}`, `play`, `pause`, `undo`, `redo`, `open {path}` and `save {path?}`.

`moshpit-mcp` is an **MCP server** (stdio) over that API. Its tools are every project command (`cmd_effect_add`,
`cmd_clip_split`, …), generated from the command registry, plus `get_state`, `render_frame` (returns the image),
`set_param`, `load_recipe`, `trigger`, `seek`, `undo`, `redo`, `open_project` and `save_project`. Add it to an MCP
client, for example Claude Code:

```bash
claude mcp add moshpit -- node /path/to/moshpit/packages/cli/bin/moshpit-mcp.mjs
```

Then open Moshpit and ask the assistant to work on the project.

The native rebuild has the same server built in: `cli mcp` (native/crates/control/src/mcp.rs), with the same tools,
needing no Node: `claude mcp add moshpit -- <path>/cli.exe mcp`.
