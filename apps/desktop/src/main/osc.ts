// OSC input: a UDP listener (port 9000, or MOSHPIT_OSC_PORT) whose messages go to the window, where mappings and
// triggers use them (renderer/live.ts). Uses the `osc` package's message reader (MIT) with Node's own UDP socket.
import { ipcMain, type BrowserWindow } from 'electron';
import { createSocket } from 'node:dgram';
import { createRequire } from 'node:module';

const osc = createRequire(import.meta.url)('osc/src/osc.js') as { readPacket(data: Uint8Array, o: { metadata: boolean }): Packet };
type Message = { address: string; args: unknown[] };
type Packet = Message | { packets: Packet[] };

/** Every message in a packet (bundles flattened). */
const messages = (p: Packet): Message[] => ('packets' in p ? p.packets.flatMap(messages) : [p]);

export function startOsc(getWin: () => BrowserWindow | null) {
  const port = Number(process.env.MOSHPIT_OSC_PORT ?? 9000);
  let status = { port, listening: false, error: '' };
  const sock = createSocket('udp4');
  sock.on('message', (data) => {
    let packet: Packet;
    try {
      packet = osc.readPacket(new Uint8Array(data), { metadata: false });
    } catch {
      return;
    }
    for (const m of messages(packet)) getWin()?.webContents.send('osc:message', m.address, m.args.filter((a) => typeof a === 'number' || typeof a === 'string' || typeof a === 'boolean'));
  });
  sock.on('listening', () => (status = { port, listening: true, error: '' }));
  sock.on('error', (e) => {
    status = { port, listening: false, error: e.message };
    sock.close();
  });
  sock.bind(port);
  ipcMain.handle('osc:status', () => status);
}
