// Reference audio analysis for the native port (native/crates/audio): a synthetic 12 s beat analysed by
// `analyze` and `peaks`, written with its raw samples so the Rust test analyses exactly the same PCM.
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'vitest';
import { analyze, peaks } from '../src/audio';

const OUT = join(__dirname, '../../../native/crates/audio/tests/oracle');

/** A kick on every beat at 124 BPM, hats on the off-beats, and an A minor pad. */
function beat(rate: number, seconds: number) {
  const n = Math.round(rate * seconds), out = new Float32Array(n), bpm = 124, beat = 60 / bpm;
  let seed = 12345;
  const noise = () => ((seed = (seed * 1103515245 + 12345) >>> 0) / 4294967296) * 2 - 1;
  for (let i = 0; i < n; i++) {
    const t = i / rate, inBeat = t % beat, inHalf = (t + beat / 2) % beat;
    const kick = inBeat < 0.15 ? Math.sin(2 * Math.PI * (55 + 80 * Math.exp(-inBeat * 30)) * inBeat) * Math.exp(-inBeat * 18) : 0;
    const hat = inHalf < 0.04 ? noise() * Math.exp(-inHalf * 90) * 0.4 : 0;
    const pad = (Math.sin(2 * Math.PI * 220 * t) + Math.sin(2 * Math.PI * 261.63 * t) + Math.sin(2 * Math.PI * 329.63 * t)) * 0.08;
    out[i] = kick * 0.8 + hat + pad;
  }
  return out;
}

test('audio analysis oracle', () => {
  const rate = 22050, pcm = beat(rate, 12);
  mkdirSync(OUT, { recursive: true });
  writeFileSync(join(OUT, 'beat.f32'), Buffer.from(pcm.buffer));
  writeFileSync(join(OUT, 'beat.json'), JSON.stringify({ rate, analysis: analyze(pcm, rate), peaks: peaks(pcm, rate, 100) }));
});
