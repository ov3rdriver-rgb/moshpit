import { app, BrowserWindow, dialog, ipcMain, Menu, session, shell, type MenuItemConstructorOptions } from 'electron';
import { existsSync } from 'node:fs';
import { copyFile, mkdir, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { basename, dirname, join, resolve } from 'node:path';
import type { EmbeddedMedia, MenuCommand, PickedFile } from '../shared/api';
import { AUDIO_EXT, handleMediaScheme, probeAudioFile, registerAudioIpc, registerMediaScheme } from './audio';
import { CLI, runCli } from './cli';
import { startControl } from './control';
import { startOsc } from './osc';
import { registerPerform } from './perform';
import { registerBugReport } from './bugreport';
import { cancelAllExports, ffmpegLicenceDir, initFfmpeg, probeVideo, registerVideoIpc, stopAllStreams, VIDEO_EXT } from './video';

// E2E runs set this to a folder: save dialogs then answer with paths inside it, and open dialogs return
// MOSHPIT_E2E_OPEN (paths separated by '|') or nothing.
const E2E_DIR = process.env.MOSHPIT_E2E_DIR;
const E2E_OPEN = process.env.MOSHPIT_E2E_OPEN?.split('|').filter(Boolean) ?? [];

let win: BrowserWindow | null = null;
let dirty = false;
let pendingOpen: string | null = process.argv.slice(1).find((a) => a.endsWith('.mosh')) ?? null;

const IMAGE_EXT = ['png', 'jpg', 'jpeg', 'webp', 'bmp'];

const send = (cmd: MenuCommand) => win?.webContents.send('menu', cmd);

function openPath(p: string) {
  if (win && !win.webContents.isLoading()) win.webContents.send('open-path', p);
  else pendingOpen = p;
}

function buildMenu() {
  const mac = process.platform === 'darwin';
  const item = (label: string, cmd: MenuCommand, accelerator?: string): MenuItemConstructorOptions => ({
    label,
    accelerator,
    click: () => send(cmd),
  });
  const template: MenuItemConstructorOptions[] = [
    ...(mac ? [{ role: 'appMenu' as const }] : []),
    {
      label: 'File',
      submenu: [
        item('New Project', 'new', 'CmdOrCtrl+N'),
        item('Open Project…', 'open', 'CmdOrCtrl+O'),
        { role: 'recentDocuments', submenu: [{ role: 'clearRecentDocuments' }] },
        { type: 'separator' },
        item('Save', 'save', 'CmdOrCtrl+S'),
        item('Save As…', 'saveAs', 'CmdOrCtrl+Shift+S'),
        { type: 'separator' },
        item('Add Media…', 'addImages', 'CmdOrCtrl+I'),
        item('Export PNG…', 'exportPng', 'CmdOrCtrl+E'),
        { type: 'separator' },
        item('Import Preset…', 'importPreset'),
        item('Export Preset…', 'exportPreset'),
        ...(mac ? [] : [{ type: 'separator' as const }, { role: 'quit' as const }]),
      ],
    },
    {
      label: 'Edit',
      submenu: [
        item('Undo', 'undo', 'CmdOrCtrl+Z'),
        item('Redo', 'redo', mac ? 'Cmd+Shift+Z' : 'Ctrl+Y'),
        { type: 'separator' },
        { role: 'cut' },
        { role: 'copy' },
        { role: 'paste' },
        { role: 'selectAll' },
      ],
    },
    {
      label: 'Image',
      submenu: [item('Reseed', 'reseed'), item('Variations', 'variations'), item('Resample', 'resample')],
    },
    { role: 'viewMenu' },
    { role: 'windowMenu' },
    { role: 'help', submenu: [item('Quick Guide', 'guide'), item('Walkthrough', 'tour'), item('Report a Bug…', 'reportBug'), { type: 'separator' }, { label: 'Third-Party Licences…', click: () => void showLicences() }] },
  ];
  Menu.setApplicationMenu(Menu.buildFromTemplate(template));
}

/** LGPL: say what ffmpeg build ships, under which licence, and where its source is. */
async function showLicences() {
  const dir = ffmpegLicenceDir();
  const build = await readFile(join(dir, 'BUILD.txt'), 'utf8').catch(() => 'Build information missing.');
  const r = await dialog.showMessageBox(win!, {
    type: 'info',
    title: 'Third-party licences',
    message: 'Moshpit runs FFmpeg as a separate program, licensed under the GNU LGPL v3.',
    detail: `${build.split('\n\n')[0]}\n\nFFmpeg is a trademark of Fabrice Bellard. Its source code is available at the link above.\n\nSpout/Syphon output uses texture-bridge (MIT), which includes Spout2 and the Syphon Framework (BSD licences). MediaPipe and its models are Apache-2.0.`,
    buttons: ['OK', 'Open licence text', 'Show build configuration', 'Spout/Syphon notices'],
  });
  if (r.response === 1) void shell.openPath(join(dir, 'LICENSE.txt'));
  if (r.response === 2) void shell.openPath(join(dir, 'BUILD.txt'));
  if (r.response === 3) void shell.openPath(join(app.isPackaged ? join(process.resourcesPath, 'licenses') : join(app.getAppPath(), 'resources/licenses'), 'texture-bridge-THIRD-PARTY-NOTICES.txt'));
}

/**
 * The page's permissions: everything Electron grants by default, plus a note that the installed fonts (the Text
 * generator's list) are allowed without a prompt.
 */
function allowPermissions() {
  const s = session.defaultSession;
  s.setPermissionCheckHandler(() => true);
  s.setPermissionRequestHandler((_wc, _permission, cb) => cb(true));
}

function createWindow() {
  allowPermissions();
  win = new BrowserWindow({
    width: 1440,
    height: 900,
    minWidth: 900,
    minHeight: 600,
    backgroundColor: '#090a0f',
    title: 'Moshpit',
    show: false,
    webPreferences: {
      preload: join(import.meta.dirname, '../preload/index.cjs'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
      // Command-line runs work in a hidden window: tell its page, and don't throttle it.
      ...(CLI ? { additionalArguments: ['--moshpit-cli'], backgroundThrottling: false } : E2E_DIR ? { additionalArguments: ['--moshpit-quiet'] } : {}),
      ...(process.env.MOSHPIT_WORKERS || process.env.MOSHPIT_E2E_RECOVER
        ? { additionalArguments: [...(process.env.MOSHPIT_WORKERS ? [`--moshpit-workers=${process.env.MOSHPIT_WORKERS}`] : []), ...(process.env.MOSHPIT_E2E_RECOVER ? ['--moshpit-recover'] : []), ...(CLI ? ['--moshpit-cli'] : E2E_DIR ? ['--moshpit-quiet'] : [])] }
        : {}),
    },
  });
  if (!CLI) win.once('ready-to-show', () => win?.show());
  registerPerform(win);
  // A reload or crash leaves no one to read the frame streams: stop their ffmpeg processes.
  win.webContents.on('did-start-loading', stopAllStreams);
  win.webContents.on('render-process-gone', stopAllStreams);
  win.webContents.on('did-finish-load', () => {
    if (pendingOpen) {
      win?.webContents.send('open-path', resolve(pendingOpen));
      pendingOpen = null;
    }
  });
  win.on('close', (e) => {
    if (!dirty || E2E_DIR) return;
    const r = dialog.showMessageBoxSync(win!, {
      type: 'question',
      buttons: ['Discard changes', 'Cancel'],
      defaultId: 1,
      cancelId: 1,
      message: 'This project has unsaved changes.',
      detail: 'Close it and lose them?',
    });
    if (r === 1) e.preventDefault();
    // Discarded on purpose: nothing to recover next time.
    else if (existsSync(join(app.getPath('userData'), 'autosave'))) void rm(join(app.getPath('userData'), 'autosave'), { recursive: true, force: true });
  });
  win.on('closed', () => {
    win = null;
  });
  if (process.env.ELECTRON_RENDERER_URL) win.loadURL(process.env.ELECTRON_RENDERER_URL);
  else win.loadFile(join(import.meta.dirname, '../renderer/index.html'));
}

async function readOrNull(p: string) {
  try {
    return new Uint8Array(await readFile(p));
  } catch {
    return null;
  }
}

async function saveDialog(name: string, filters: Electron.FileFilter[]) {
  if (E2E_DIR) return join(E2E_DIR, basename(name));
  const r = await dialog.showSaveDialog(win!, { defaultPath: name, filters });
  return r.canceled || !r.filePath ? null : r.filePath;
}

async function openDialog(filters: Electron.FileFilter[], multi = false) {
  if (E2E_DIR) return E2E_OPEN;
  const r = await dialog.showOpenDialog(win!, {
    filters,
    properties: multi ? ['openFile', 'multiSelections'] : ['openFile'],
  });
  return r.canceled ? [] : r.filePaths;
}

async function readMedia(paths: string[]): Promise<PickedFile[]> {
  return Promise.all(
    paths.map(async (p): Promise<PickedFile> => {
      const name = basename(p), ext = name.split('.').pop()!.toLowerCase();
      // GIFs are animated more often than not, so they come in as video.
      if (VIDEO_EXT.includes(ext)) return { kind: 'video', path: p, name, probe: await probeVideo(p) };
      if (AUDIO_EXT.includes(ext)) return { kind: 'audio', path: p, name, probe: await probeAudioFile(p) };
      return { kind: 'image', path: p, name, bytes: new Uint8Array(await readFile(p)) };
    }),
  );
}

ipcMain.handle('open-media', async (_e, multi: boolean) => {
  const paths = await openDialog(
    [
      { name: 'Images, video and audio', extensions: [...IMAGE_EXT, ...VIDEO_EXT, ...AUDIO_EXT] },
      { name: 'Images', extensions: IMAGE_EXT },
      { name: 'Video', extensions: VIDEO_EXT },
      { name: 'Audio', extensions: AUDIO_EXT },
    ],
    multi,
  );
  return readMedia(paths);
});
ipcMain.handle('read-media', (_e, paths: string[]) => readMedia(paths));
ipcMain.handle('export:pick', (_e, name: string, ext: string) => saveDialog(name, [{ name: ext.toUpperCase(), extensions: [ext] }]));
ipcMain.handle('open-project', async () => {
  const [p] = await openDialog([{ name: 'Moshpit project', extensions: ['mosh'] }]);
  return p ? { path: p, text: await readFile(p, 'utf8') } : null;
});
ipcMain.handle('read-file', (_e, p: string) => readOrNull(p));
ipcMain.handle('read-text', (_e, p: string) => readFile(p, 'utf8'));
ipcMain.handle('pick-project-path', (_e, name: string) =>
  saveDialog(name, [{ name: 'Moshpit project', extensions: ['mosh'] }]),
);
// Autosave: one file per project (by its path, or "untitled") in the profile, listed at launch for recovery.
const autosaveDir = () => join(app.getPath('userData'), 'autosave');
const autosaveFile = (key: string) => join(autosaveDir(), key.replace(/[^\w.-]+/g, '_').slice(-120) + '.json');
ipcMain.handle('autosave-write', async (_e, key: string, text: string) => {
  await mkdir(autosaveDir(), { recursive: true });
  await writeFile(autosaveFile(key), text, 'utf8');
});
ipcMain.handle('autosave-clear', async (_e, key: string | null) => {
  if (!existsSync(autosaveDir())) return;
  const names = key === null ? await readdir(autosaveDir()) : [basename(autosaveFile(key))];
  for (const n of names) await rm(join(autosaveDir(), n), { force: true });
});
ipcMain.handle('autosave-list', async () => {
  if (!existsSync(autosaveDir())) return [];
  const out: { file: string; text: string }[] = [];
  for (const n of await readdir(autosaveDir())) if (n.endsWith('.json')) out.push({ file: join(autosaveDir(), n), text: await readFile(join(autosaveDir(), n), 'utf8') });
  return out;
});

ipcMain.handle('write-project', async (_e, p: string, text: string, embedded: EmbeddedMedia[]) => {
  const dir = dirname(p);
  for (const m of embedded) {
    const target = resolve(dir, m.rel);
    await mkdir(dirname(target), { recursive: true });
    // Embedded files are named by content hash, so an existing file is already right.
    if (existsSync(target)) continue;
    if (m.from) await copyFile(m.from, target);
    else if (m.bytes) await writeFile(target, m.bytes);
  }
  await writeFile(p, text, 'utf8');
  app.addRecentDocument(p);
});
ipcMain.handle('save-png', async (_e, name: string, bytes: Uint8Array) => {
  const p = await saveDialog(name, [{ name: 'PNG image', extensions: ['png'] }]);
  if (p) await writeFile(p, bytes);
  return p;
});
ipcMain.handle('save-preset', async (_e, name: string, text: string) => {
  const p = await saveDialog(name, [{ name: 'Moshpit preset', extensions: ['json'] }]);
  if (p) await writeFile(p, text, 'utf8');
  return p;
});
ipcMain.handle('open-preset', async () => {
  const [p] = await openDialog([{ name: 'Moshpit preset', extensions: ['json'] }]);
  return p ? { name: basename(p), text: await readFile(p, 'utf8') } : null;
});
ipcMain.on('set-title', (_e, title: string, isDirty: boolean) => {
  dirty = isDirty;
  win?.setTitle(title);
  win?.setDocumentEdited(isDirty);
});

// MOSHPIT_DEBUG_PORT opens Chrome DevTools Protocol on that port, so a debugger can attach to a running app.
if (process.env.MOSHPIT_DEBUG_PORT) app.commandLine.appendSwitch('remote-debugging-port', process.env.MOSHPIT_DEBUG_PORT);
// Test runs (E2E_DIR) may run beside a normal instance, with their own profile.
if (E2E_DIR) app.setPath('userData', join(E2E_DIR, 'userData'));
// Command-line runs can work beside an open app: their own profile, no single-instance lock.
else if (CLI) app.setPath('userData', `${app.getPath('userData')}-cli`);
registerMediaScheme();
if (CLI) {
  app.whenReady().then(() => {
    initFfmpeg();
    handleMediaScheme();
    registerVideoIpc();
    registerAudioIpc();
    runCli(() => (createWindow(), win!));
  });
} else if (!E2E_DIR && !app.requestSingleInstanceLock()) app.quit();
else {
  app.on('second-instance', (_e, argv) => {
    const p = argv.slice(1).find((a) => a.endsWith('.mosh'));
    if (p) openPath(resolve(p));
    if (win) {
      if (win.isMinimized()) win.restore();
      win.focus();
    }
  });
  app.on('open-file', (e, p) => {
    e.preventDefault();
    openPath(p);
  });
  app.whenReady().then(() => {
    initFfmpeg();
    handleMediaScheme();
    registerVideoIpc();
    registerAudioIpc();
    buildMenu();
    createWindow();
    // The control API (scripts, MCP). Tests get their own connection file under their folder.
    if (E2E_DIR && !process.env.MOSHPIT_CONTROL_FILE) process.env.MOSHPIT_CONTROL_FILE = join(E2E_DIR, 'control.json');
    startControl(() => win);
    startOsc(() => win);
    registerBugReport(() => win);
    app.on('activate', () => {
      if (!BrowserWindow.getAllWindows().length) createWindow();
    });
  });
  app.on('before-quit', () => {
    stopAllStreams();
    void cancelAllExports();
  });
  app.on('window-all-closed', () => {
    if (process.platform !== 'darwin') app.quit();
  });
}
