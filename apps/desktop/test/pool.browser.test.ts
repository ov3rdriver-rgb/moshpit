import { newProject } from '@moshpit/project';
import { afterAll, describe, expect, it } from 'vitest';
import { RenderPool, StaleRender } from '../src/renderer/render/pool';
import type { RenderRequest } from '../src/renderer/render/protocol';

async function testImage(w: number, h: number) {
  const c = new OffscreenCanvas(w, h),
    x = c.getContext('2d')!;
  const g = x.createLinearGradient(0, 0, w, h);
  g.addColorStop(0, '#f0a');
  g.addColorStop(1, '#0af');
  x.fillStyle = g;
  x.fillRect(0, 0, w, h);
  x.fillStyle = '#fff';
  x.fillRect(w / 4, h / 4, w / 2, h / 2);
  return new Uint8Array(await (await c.convertToBlob({ type: 'image/png' })).arrayBuffer());
}

const pool = new RenderPool(3);
afterAll(() => pool.dispose());

const project = newProject([
  { id: 'a', name: 'a', hash: 'a', width: 400, height: 300, origin: 'file' },
  { id: 'b', name: 'b', hash: 'b', width: 300, height: 400, origin: 'file' },
]);
const req = (over: Partial<RenderRequest> = {}, seed = 4417): RenderRequest => ({
  timeline: { ...project, comps: project.comps.map((c) => ({ ...c, longSide: 256, seed })) },
  comp: project.mainComp, frame: 0, longSide: 256, sourceCap: 2048, images: ['a', 'b'], analyses: [], videos: {},
  flatten: true, png: false,
  ...over,
});

describe('render pool', () => {
  it('renders in workers, deterministically', async () => {
    pool.addMedia('a', await testImage(400, 300));
    pool.addMedia('b', await testImage(300, 400));
    const [x, y] = await Promise.all([pool.render(req()), pool.render(req())]);
    expect([x.width, x.height]).toEqual([256, 192]);
    expect(new Uint8Array(x.data)).toEqual(new Uint8Array(y.data));
  });

  it('keeps only the newest pending preview', async () => {
    const jobs = Array.from({ length: 8 }, (_, i) =>
      pool.render(req({}, i), 'preview'),
    );
    const results = await Promise.allSettled(jobs);
    expect(results.at(-1)!.status).toBe('fulfilled');
    expect(
      results
        .filter((r) => r.status === 'rejected')
        .every((r) => (r as PromiseRejectedResult).reason instanceof StaleRender),
    ).toBe(true);
    expect(results.some((r) => r.status === 'rejected')).toBe(true);
  });

  it('encodes PNG exports with alpha at large sizes', async () => {
    const o = await pool.render(req({ longSide: 4096, png: true, sourceCap: 4096 }));
    const b = new Uint8Array(o.data),
      dv = new DataView(o.data);
    expect(String.fromCharCode(b[1], b[2], b[3])).toBe('PNG');
    expect(dv.getUint32(16)).toBe(4096);
    expect(b[25]).toBe(6);
  });

  it('does not block the calling thread', async () => {
    let worst = 0,
      last = performance.now(),
      done = false;
    const tick = () => {
      const n = performance.now();
      worst = Math.max(worst, n - last);
      last = n;
      if (!done) setTimeout(tick, 4);
    };
    tick();
    await pool.render(req({ longSide: 2048 }));
    done = true;
    expect(worst).toBeLessThan(50);
  });

  it('reports unknown media as an error', async () => {
    await expect(pool.render(req({ images: ['missing'] }))).rejects.toThrow(/not loaded/);
  });
});
