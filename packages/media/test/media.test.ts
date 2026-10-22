import { mkdtemp, readdir, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { decodeFrame, Encoder, FORMATS, FrameReader, ffmpegBin, filmstrip, makeProxy, probe, quickHash, runToEnd, type ExportFormat } from '../src';

let dir: string, clip: string;

beforeAll(async () => {
  dir = await mkdtemp(join(tmpdir(), 'moshpit-media-'));
  clip = join(dir, 'clip.mp4');
  // 2 s of 320×240 test pattern at 25 fps with a 440 Hz tone. mpeg4 + aac are in every LGPL build.
  await runToEnd(ffmpegBin(), [
    '-v', 'error', '-y', '-f', 'lavfi', '-i', 'testsrc=s=320x240:r=25:d=2', '-f', 'lavfi', '-i', 'sine=f=440:d=2',
    '-c:v', 'mpeg4', '-q:v', '2', '-c:a', 'aac', '-shortest', clip,
  ]);
});
afterAll(() => rm(dir, { recursive: true, force: true }));

describe('probe', () => {
  it('reads size, rate, duration and audio', async () => {
    const i = await probe(clip);
    expect(i).toMatchObject({ width: 320, height: 240, fps: 25, frames: 50, hasAudio: true, codec: 'mpeg4', rotation: 0 });
    expect(i.duration).toBeCloseTo(2, 1);
  });
  it('hashes by content', async () => {
    expect(await quickHash(clip)).toBe(await quickHash(clip));
  });
});

describe('decode', () => {
  const o = { width: 160, height: 120, fps: 25, start: 10 };
  it('streams RGBA frames from a seek point, the same every time', async () => {
    const read = async () => {
      const frames: Uint8Array[] = [];
      for await (const f of new FrameReader(clip, { ...o, count: 5 })) frames.push(f);
      return frames;
    };
    const a = await read(), b = await read();
    expect(a).toHaveLength(5);
    expect(a[0].length).toBe(160 * 120 * 4);
    expect(a).toEqual(b);
    expect(a[0]).not.toEqual(a[1]);
    // A single-frame decode at frame 12 matches the stream's third frame.
    expect(await decodeFrame(clip, { ...o, start: 12 })).toEqual(a[2]);
  });
  it('can stop early', async () => {
    const r = new FrameReader(clip, { ...o, start: 0 }, 2);
    const first = await r.next();
    r.close();
    expect(first.done).toBe(false);
    expect((await r.next()).done).toBe(true);
  });
  it('makes a filmstrip and a proxy', async () => {
    const png = await filmstrip(clip, 2, 4, 30);
    expect(png.subarray(1, 4).toString()).toBe('PNG');
    expect(png.readUInt32BE(20)).toBe(30);
    const proxy = join(dir, 'proxy.mov');
    let progressed = 0;
    await makeProxy(clip, proxy, 0.5, (s) => { progressed = s; });
    expect(await probe(proxy)).toMatchObject({ width: 160, height: 120, codec: 'mjpeg', frames: 50 });
    expect(progressed).toBeGreaterThan(0);
  });
});

describe('encode', () => {
  const W = 64, H = 48, N = 10;
  const frame = (i: number) => {
    const f = new Uint8Array(W * H * 4);
    for (let p = 0; p < W * H; p++) f.set([i * 20, p % 255, 128, p % W < W / 2 ? 255 : 0], p * 4);
    return f;
  };
  const cases: [ExportFormat, string, Record<string, unknown>][] = [
    ['prores4444', 'prores', { pix: /yuva444p/ }],
    ['h264', 'h264', {}],
    ['vp9', 'vp9', {}],
    ['gif', 'gif', {}],
  ];
  for (const [format, codec] of cases) {
    it(`writes ${FORMATS[format].label}`, async () => {
      const out = join(dir, `out-${format}.${FORMATS[format].ext}`);
      const e = new Encoder({ out, format, width: W, height: H, fps: 25, frames: N, audio: { path: clip, start: 0.5 } });
      for (let i = 0; i < N; i++) await e.write(frame(i));
      await e.end();
      const i = await probe(out);
      expect(i).toMatchObject({ width: W, height: H, codec });
      expect(i.hasAudio).toBe(FORMATS[format].audio);
      const json = JSON.parse((await runToEnd(ffmpegBin().replace(/ffmpeg(\.exe)?$/, 'ffprobe$1'), ['-v', 'error', '-count_frames', '-select_streams', 'v:0', '-show_entries', 'stream=nb_read_frames,pix_fmt:stream_tags=alpha_mode', '-of', 'json', out])).toString());
      expect(Number(json.streams[0].nb_read_frames)).toBe(N);
      if (format === 'prores4444') expect(json.streams[0].pix_fmt).toMatch(/yuva444p/);
      if (format === 'vp9') expect(json.streams[0].tags?.alpha_mode ?? json.streams[0].tags?.ALPHA_MODE).toBe('1');
    });
  }
  it('writes a PNG sequence with alpha', async () => {
    const out = join(dir, 'seq', 'f_%05d.png');
    await rm(join(dir, 'seq'), { recursive: true, force: true });
    await import('node:fs/promises').then((fs) => fs.mkdir(join(dir, 'seq')));
    const e = new Encoder({ out, format: 'png-seq', width: W, height: H, fps: 25, frames: N });
    for (let i = 0; i < N; i++) await e.write(frame(i));
    await e.end();
    expect(await readdir(join(dir, 'seq'))).toHaveLength(N);
  });
  it('cancels and removes the partial file', async () => {
    const out = join(dir, 'cancel.mov');
    const e = new Encoder({ out, format: 'prores4444', width: W, height: H, fps: 25, frames: 100 });
    await e.write(frame(0));
    await e.cancel();
    expect((await readdir(dir)).includes('cancel.mov')).toBe(false);
  });
});
