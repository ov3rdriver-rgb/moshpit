// Preload for the hidden Spout/Syphon window (main/spout.ts): hands the frame channel from main to the page.
import { ipcRenderer } from 'electron';

ipcRenderer.on('spout:port', (e) => (globalThis as unknown as { postMessage(m: string, o: string, t: unknown[]): void }).postMessage('moshpit-spout-port', '*', e.ports));
