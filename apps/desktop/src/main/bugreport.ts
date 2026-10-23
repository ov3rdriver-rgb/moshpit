// Help → Report a bug: one click saves a screenshot, the current frame, the project, recent errors and versions to a
// timestamped folder under Documents/Moshpit bug reports, then shows it. Nothing is sent anywhere.
import { app, ipcMain, shell, type BrowserWindow } from 'electron';
import { mkdir, writeFile } from 'node:fs/promises';
import { arch, platform, release, totalmem } from 'node:os';
import { join } from 'node:path';

export type BugFile = { name: string; text?: string; bytes?: Uint8Array };

export function registerBugReport(getWin: () => BrowserWindow | null) {
  ipcMain.handle('bug:save', async (_e, files: BugFile[]) => {
    const win = getWin();
    const stamp = new Date().toISOString().replace(/[:.]/g, '-').slice(0, 19);
    const dir = join(process.env.MOSHPIT_BUG_DIR ?? join(app.getPath('documents'), 'Moshpit bug reports'), stamp);
    await mkdir(dir, { recursive: true });
    if (win) await writeFile(join(dir, 'window.png'), (await win.webContents.capturePage()).toPNG());
    const about = {
      app: app.getVersion(), electron: process.versions.electron, chrome: process.versions.chrome, node: process.versions.node,
      os: `${platform()} ${release()} ${arch()}`, memoryGB: Math.round(totalmem() / 1024 ** 3), time: new Date().toISOString(),
    };
    await writeFile(join(dir, 'about.json'), JSON.stringify(about, null, 2));
    for (const f of files) await writeFile(join(dir, f.name.replace(/[^\w.-]+/g, '_')), f.bytes ?? f.text ?? '');
    if (!process.env.MOSHPIT_BUG_DIR) void shell.openPath(dir);
    return dir;
  });
}
