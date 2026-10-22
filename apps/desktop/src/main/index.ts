import { app, BrowserWindow, dialog, ipcMain, Menu, type MenuItemConstructorOptions } from 'electron';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { basename, dirname, join, resolve } from 'node:path';
import type { EmbeddedMedia, MenuCommand } from '../shared/api';

// E2E runs set this to a folder: save dialogs then answer with paths inside it, and open dialogs return nothing.
const E2E_DIR = process.env.MOSHPIT_E2E_DIR;

let win: BrowserWindow | null = null;
let dirty = false;
let pendingOpen: string | null = process.argv.slice(1).find((a) => a.endsWith('.mosh')) ?? null;

const IMAGE_EXT = ['png', 'jpg', 'jpeg', 'webp', 'gif', 'bmp'];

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
        item('Add Images…', 'addImages', 'CmdOrCtrl+I'),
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
  ];
  Menu.setApplicationMenu(Menu.buildFromTemplate(template));
}

function createWindow() {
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
    },
  });
  win.once('ready-to-show', () => win?.show());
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
  if (E2E_DIR) return [];
  const r = await dialog.showOpenDialog(win!, {
    filters,
    properties: multi ? ['openFile', 'multiSelections'] : ['openFile'],
  });
  return r.canceled ? [] : r.filePaths;
}

ipcMain.handle('open-images', async (_e, multi: boolean) => {
  const paths = await openDialog([{ name: 'Images', extensions: IMAGE_EXT }], multi);
  return Promise.all(
    paths.map(async (p) => ({ path: p, name: basename(p), bytes: new Uint8Array(await readFile(p)) })),
  );
});
ipcMain.handle('open-project', async () => {
  const [p] = await openDialog([{ name: 'Moshpit project', extensions: ['mosh'] }]);
  return p ? { path: p, text: await readFile(p, 'utf8') } : null;
});
ipcMain.handle('read-file', (_e, p: string) => readOrNull(p));
ipcMain.handle('read-text', (_e, p: string) => readFile(p, 'utf8'));
ipcMain.handle('pick-project-path', (_e, name: string) =>
  saveDialog(name, [{ name: 'Moshpit project', extensions: ['mosh'] }]),
);
ipcMain.handle('write-project', async (_e, p: string, text: string, embedded: EmbeddedMedia[]) => {
  const dir = dirname(p);
  for (const m of embedded) {
    const target = resolve(dir, m.rel);
    await mkdir(dirname(target), { recursive: true });
    // Embedded files are named by content hash, so an existing file is already right.
    if (!(await readOrNull(target))) await writeFile(target, m.bytes);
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

if (!app.requestSingleInstanceLock()) app.quit();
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
    buildMenu();
    createWindow();
    app.on('activate', () => {
      if (!BrowserWindow.getAllWindows().length) createWindow();
    });
  });
  app.on('window-all-closed', () => {
    if (process.platform !== 'darwin') app.quit();
  });
}
