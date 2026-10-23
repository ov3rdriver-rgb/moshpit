// Performance mode in main: the output window (a borderless fullscreen window on a chosen display, opened by the
// page so it can draw straight into it) and the display list. Test runs can ask for Chromium's fake camera and
// microphone (MOSHPIT_FAKE_MEDIA), so live input works without hardware.
import { app, BrowserWindow, ipcMain, screen } from 'electron';
import { registerSpout } from './spout';

if (process.env.MOSHPIT_FAKE_MEDIA) {
  app.commandLine.appendSwitch('use-fake-device-for-media-stream');
  app.commandLine.appendSwitch('use-fake-ui-for-media-stream');
}

export const OUTPUT_NAME = 'moshpit-output';

let display: number | null = null, registered = false;

export function registerPerform(win: BrowserWindow) {
  if (!registered) {
    registered = true;
    ipcMain.handle('perform:display', (_e, id: number | null) => (display = id));
    ipcMain.handle('perform:displays', () =>
      screen.getAllDisplays().map((d, i) => ({ id: d.id, label: `${i + 1}: ${d.size.width}×${d.size.height}${d.id === screen.getPrimaryDisplay().id ? ' (main)' : ''}`, primary: d.id === screen.getPrimaryDisplay().id })),
    );
  }
  // Only the output window may open, and only from the app's page; everything else is refused.
  registerSpout();
  win.webContents.setWindowOpenHandler(({ frameName }) =>
    frameName === OUTPUT_NAME
      ? { action: 'allow', overrideBrowserWindowOptions: { frame: false, backgroundColor: '#000000', autoHideMenuBar: true, title: 'Moshpit output', fullscreenable: true } }
      : { action: 'deny' },
  );
  win.webContents.on('did-create-window', (child) => {
    const d = screen.getAllDisplays().find((x) => x.id === display) ?? screen.getAllDisplays().find((x) => x.id !== screen.getPrimaryDisplay().id) ?? screen.getPrimaryDisplay();
    child.setBounds(d.bounds);
    // Fullscreen on a second display; a window (easier to get back from) on the main one, unless chosen.
    if (d.id !== screen.getPrimaryDisplay().id || display !== null) child.setFullScreen(true);
    child.removeMenu();
  });
}
