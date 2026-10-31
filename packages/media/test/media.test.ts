import { mkdtemp, readdir, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { analyze, codecMosh, decodeMono, decodeFrame, Encoder, FORMATS, FrameReader, ffmpegBin, filmstrip, makePlaybackCopy, makeProxy, peaks, probe, probeAudio, quickHash, runToEnd, type ExportFormat } from '../src';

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
      const e = new Encoder({ out, format, width: W, height: H, fps: 25, frames: N, audio: [{ path: clip, start: 0.5, at: 0, duration: 1.5, gain: 1 }] });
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

describe('audio', () => {
  let click: string;
  beforeAll(async () => {
    // 12 s of a 128 BPM click: a short 1 kHz burst on every beat, with a quiet low hum underneath.
    click = join(dir, 'click.wav');
    await runToEnd(ffmpegBin(), [
      '-v', 'error', '-y', '-f', 'lavfi', '-i',
      "aevalsrc='0.8*sin(2*PI*1000*t)*lt(mod(t,60/128),0.03)+0.05*sin(2*PI*55*t)':s=44100:d=12", click,
    ]);
  });

  it('probes and decodes', async () => {
    expect(await probeAudio(click)).toMatchObject({ sampleRate: 44100, channels: 1 });
    expect((await probeAudio(click)).duration).toBeCloseTo(12, 1);
    await expect(probeAudio(join(dir, 'out-gif.gif'))).rejects.toThrow(/no audio/);
    const pcm = await decodeMono(click, 22050);
    expect(pcm.length).toBeCloseTo(12 * 22050, -2);
  });

  it('finds the tempo, onsets and peaks of a click track', async () => {
    const pcm = await decodeMono(click, 22050);
    const a = analyze(pcm, 22050);
    expect(a.tempo.bpm).toBeGreaterThan(127);
    expect(a.tempo.bpm).toBeLessThan(129);
    expect(a.tempo.confidence).toBeGreaterThan(0.3);
    // A beat every 0.46875 s; the first lands at 0.
    expect(Math.min(a.tempo.offset, 60 / 128 - a.tempo.offset)).toBeLessThan(0.03);
    expect(a.onsets.length).toBeGreaterThan(22);
    expect(a.onsets.length).toBeLessThan(28);
    expect(a.rms).toHaveLength(a.rate * 12);
    expect(a.bands).toHaveLength(8);
    expect(Math.max(...a.rms)).toBe(255);
    const pk = peaks(pcm, 22050, 100);
    expect(pk.length).toBeCloseTo(1200, -1);
  });

  it('names the key of a chord', async () => {
    const chord = async (name: string, hz: number[]) => {
      const f = join(dir, `${name}.wav`);
      await runToEnd(ffmpegBin(), ['-v', 'error', '-y', '-f', 'lavfi', '-i', `aevalsrc='${hz.map((h) => `0.2*sin(2*PI*${h}*t)`).join('+')}':s=22050:d=3`, f]);
      return analyze(await decodeMono(f, 22050), 22050).key!;
    };
    // C E G (two octaves) is C major; A C E with the leading note G♯ is A minor.
    const cmaj = await chord('cmaj', [261.63, 329.63, 392, 523.25, 659.25, 783.99]);
    expect(cmaj.name).toBe('C major');
    expect(cmaj.confidence).toBeGreaterThan(0.05);
    expect((await chord('amin', [220, 261.63, 329.63, 415.3, 440, 523.25, 659.25, 830.61])).name).toBe('A minor');
    expect(analyze(await decodeMono(click, 22050), 22050).key).toBeTruthy();
  });

  it('makes a FLAC playback copy and mixes stems into an export', async () => {
    const flac = join(dir, 'click.flac');
    await makePlaybackCopy(click, flac);
    expect(await probeAudio(flac)).toMatchObject({ sampleRate: 48000, channels: 2, codec: 'flac' });
    const W = 64, H = 48, N = 50, out = join(dir, "mix.mp4");
    const e = new Encoder({
      out, format: 'h264', width: W, height: H, fps: 25, frames: N,
      audio: [
        { path: click, start: 0, at: 0.5, duration: 1, gain: 1 },
        { path: clip, start: 0, at: 0, duration: 2, gain: 0.5 },
      ],
    });
    for (let i = 0; i < N; i++) await e.write(new Uint8Array(W * H * 4).fill(i * 4));
    await e.end();
    const i = await probe(out);
    expect(i.hasAudio).toBe(true);
    const a = await probeAudio(out);
    expect(a.duration).toBeGreaterThan(1.9);
    expect(a.duration).toBeLessThan(2.15);
  });

  it('retimes and reverses pieces tape-style', async () => {
    // One second of the click at half speed lasts two seconds and then stops; a reversed piece still decodes and sounds.
    const W = 64, H = 48, N = 75, out = join(dir, 'retime.mp4');
    const e = new Encoder({
      out, format: 'h264', width: W, height: H, fps: 25, frames: N,
      audio: [{ path: click, start: 0, at: 0, duration: 1, gain: 1, speed: 0.5 }],
    });
    for (let i = 0; i < N; i++) await e.write(new Uint8Array(W * H * 4).fill(i * 4));
    await e.end();
    const pcm = await decodeMono(out, 22050);
    const rms = (from: number, to: number) => {
      let s = 0, n = 0;
      for (let i = Math.floor(from * 22050); i < Math.min(pcm.length, Math.floor(to * 22050)); i++, n++) s += pcm[i] * pcm[i];
      return Math.sqrt(s / Math.max(1, n));
    };
    expect(rms(1.2, 1.9)).toBeGreaterThan(0.02);
    expect(rms(2.3, 3)).toBeLessThan(0.005);
    const rev = join(dir, 'reverse.mp4');
    const e2 = new Encoder({ out: rev, format: 'h264', width: W, height: H, fps: 25, frames: 25, audio: [{ path: click, start: 0, at: 0, duration: 1, gain: 1, reverse: true, speed: 2 }] });
    for (let i = 0; i < 25; i++) await e2.write(new Uint8Array(W * H * 4).fill(i * 4));
    await e2.end();
    const r = await decodeMono(rev, 22050);
    expect(r.length).toBeCloseTo(22050, -3);
    let s = 0;
    for (let i = 0; i < 11025; i++) s += r[i] * r[i];
    expect(Math.sqrt(s / 11025)).toBeGreaterThan(0.02);
  });
});

describe('codec mosh', () => {
  it('splices B onto A with the keyframe dropped, the same every time', async () => {
    const b = join(dir, 'b.mp4');
    await runToEnd(ffmpegBin(), ['-v', 'error', '-y', '-f', 'lavfi', '-i', 'mandelbrot=s=320x240:r=25', '-t', '1', '-c:v', 'mpeg4', '-q:v', '2', b]);
    const o = { pieces: [{ path: clip, in: 0, duration: 1 }, { path: b, in: 0, duration: 1 }], width: 160, height: 120, fps: 25, quality: 4 };
    const out1 = join(dir, 'm1.mov'), out2 = join(dir, 'm2.mov');
    await codecMosh(o, out1);
    await codecMosh(o, out2);
    const info = await probe(out1);
    expect(info).toMatchObject({ width: 160, height: 120 });
    expect(info.frames).toBeGreaterThanOrEqual(48);
    const at = (f: string) => decodeFrame(f, { width: 160, height: 120, fps: 25, start: 37 });
    const [m, again] = await Promise.all([at(out1), at(out2)]);
    expect(Buffer.from(m).equals(Buffer.from(again))).toBe(true);
    // Half a second into B, the moshed frame is not B's own picture.
    const clean = await decodeFrame(b, { width: 160, height: 120, fps: 25, start: 12 });
    const diff = m.reduce((s, v, i) => s + Math.abs(v - clean[i]), 0) / m.length;
    expect(diff).toBeGreaterThan(10);
  });
});
