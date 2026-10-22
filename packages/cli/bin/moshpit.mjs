#!/usr/bin/env node
// `moshpit`: render Moshpit projects from the command line. It starts the desktop app in command-line mode (a hidden
// window running the app's own engine) and passes its output and exit code through. Set MOSHPIT_EXE to use a
// packaged build; otherwise it runs the repo's built app (run `pnpm build` first).
import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const args = process.argv.slice(2);
const appDir = join(dirname(fileURLToPath(import.meta.url)), '../../../apps/desktop');
let cmd, cmdArgs;
if (process.env.MOSHPIT_EXE) {
  cmd = process.env.MOSHPIT_EXE;
  cmdArgs = ['--cli', ...args];
} else {
  if (!existsSync(join(appDir, 'out/main/index.js'))) {
    process.stderr.write('moshpit: the app is not built. Run `pnpm build` first (or set MOSHPIT_EXE to a packaged build).\n');
    process.exit(2);
  }
  cmd = createRequire(join(appDir, 'package.json'))('electron');
  cmdArgs = [appDir, '--cli', ...args];
}
// The app watches this launcher's pid and exits when it goes (Ctrl+C, killed), so watch mode never lingers.
const child = spawn(cmd, cmdArgs, { stdio: ['ignore', 'inherit', 'inherit'], windowsHide: true, env: { ...process.env, MOSHPIT_CLI_PARENT: String(process.pid) } });
for (const sig of ['SIGINT', 'SIGTERM']) process.on(sig, () => child.kill(sig));
child.on('exit', (code, signal) => process.exit(signal ? 1 : (code ?? 1)));
