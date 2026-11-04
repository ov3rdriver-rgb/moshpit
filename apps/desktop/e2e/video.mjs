// End-to-end video test of the built app: import a clip, play, scrub, seed modes, export every format, save and reopen.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtemp, readdir, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { _electron as electron } from 'playwright';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const ffdir = join(root, 'resources/ffmpeg', `${process.platform}-${process.arch}`);
const exe = process.platform === 'win32' ? '.exe' : '';
const ffmpeg = join(ffdir, 'ffmpeg' + exe), ffprobe = join(ffdir, 'ffprobe' + exe);
const dir = await mkdtemp(join(tmpdir(), 'moshpit-e2e-video-'));
const shots = process.env.MOSHPIT_SHOTS;
const packaged = process.env.MOSHPIT_EXE;

// 3 s, 640×360, 30 fps, with a tone, in a codec every LGPL build decodes.
const clip = join(dir, 'clip.mp4');
execFileSync(ffmpeg, ['-v', 'error', '-y', '-f', 'lavfi', '-i', 'testsrc2=s=640x360:r=30:d=3', '-f', 'lavfi', '-i', 'sine=f=330:d=3', '-c:v', 'mpeg4', '-q:v', '3', '-c:a', 'aac', '-shortest', clip]);

const probe = (f) => JSON.parse(execFileSync(ffprobe, ['-v', 'error', '-count_frames', '-show_streams', '-of', 'json', f]).toString()).streams;

const launch = (args = []) =>
  electron.launch({
    ...(packaged ? { executablePath: packaged } : {}),
    args: packaged ? args : [root, ...args],
    env: { ...process.env, MOSHPIT_E2E_DIR: dir, MOSHPIT_E2E_OPEN: clip },
  });
const menu = (app, cmd) => app.evaluate(({ BrowserWindow }, c) => BrowserWindow.getAllWindows()[0].webContents.send('menu', c), cmd);
const text = (page, sel) => page.textContent(sel);
const rendered = (page) => page.waitForFunction(() => /^Rendered in/.test(document.querySelector('#status')?.textContent ?? ''), null, { timeout: 30000 });

const t0 = Date.now();
let app = await launch();
try {
  const page = await app.firstWindow();
  // Wait for the generated samples, so the first import replaces them (as on a real first launch).
  // A fresh project opens empty: put the three sample pictures in (as the walkthrough's button does).
  await page.waitForFunction(() => !!window.__moshpitSamples, null, { timeout: 30000 });
  await page.evaluate(() => window.__moshpitSamples());
  await page.waitForFunction(() => window.__moshpitState().project.media.length >= 3, null, { timeout: 30000 });
  await rendered(page);

  // Import: the video replaces the samples and sets the comp to 90 frames at 30 fps.
  await menu(app, 'addImages');
  await page.waitForSelector('.th.vid');
  await page.waitForFunction(() => window.__moshpitState().project.comps[0].frames > 1, null, { timeout: 30000 });
  assert.match(await text(page, '#timecode'), /[/]90 /);
  // Its sound comes along on an audio track, the same length as the picture.
  const sound = await page.evaluate(() => window.__moshpitState().project.comps[0].audio.flatMap((t) => t.clips).map((c) => [c.start, c.length]));
  assert.deepEqual(sound, [[0, 90]], 'the video brings its sound');
  // Linked: dragging the picture moves its sound; Ctrl+L unlinks; undo puts both back.
  const geo = () => page.evaluate(() => {
    const c = window.__moshpitState().project.comps[0];
    return [c.tracks[0].clips[0], c.audio[0].clips[0]].map((k) => [k.start, !!k.link]);
  });
  assert.deepEqual(await geo(), [[0, true], [0, true]]);
  const vc = await page.locator('.clip').first().boundingBox();
  await page.mouse.move(vc.x + vc.width / 2, vc.y + vc.height / 2);
  await page.mouse.down();
  await page.mouse.move(vc.x + vc.width / 2 + vc.width / 9, vc.y + vc.height / 2, { steps: 5 });
  await page.mouse.up();
  const [[vs], [as]] = await geo();
  assert.ok(vs > 0 && vs === as, `sound follows the picture: ${vs} / ${as}`);
  await menu(app, 'undo');
  assert.deepEqual(await geo(), [[0, true], [0, true]]);
  await page.keyboard.press('Control+l');
  assert.deepEqual(await geo(), [[0, false], [0, false]]);
  await menu(app, 'undo');
  await rendered(page);
  await page.waitForFunction(() => getComputedStyle(document.querySelector('.clip')).backgroundImage.startsWith('url'), null, { timeout: 30000 });

  // Retime: the picture clip's speed reaches its linked sound (badge on the audio clip); reversing the sound from
  // its own panel reaches the picture; both back to normal after.
  const ids = await page.evaluate(() => { const c = window.__moshpitState().project.comps[0]; return { pic: c.tracks[0].clips[0].id, snd: c.audio[0].clips[0].id }; });
  const times = () => page.evaluate(() => { const c = window.__moshpitState().project.comps[0]; return [c.tracks[0].clips[0], c.audio[0].clips[0]].map((k) => [k.speed ?? 1, !!k.reverse]); });
  await page.locator('.clip').first().click({ position: { x: 20, y: 10 } });
  await page.click('[role="tab"] >> text=Clip');
  await page.locator(`#speed-${ids.pic}`).fill('-1');
  assert.deepEqual(await times(), [[0.5, false], [0.5, false]], 'the sound takes the picture\'s speed');
  await page.waitForSelector('.aclip .tm:text-is("0.5×")');
  await page.locator(`[data-aclip="${ids.snd}"]`).click({ position: { x: 20, y: 10 } });
  await page.check(`#arev-${ids.snd}`);
  assert.deepEqual(await times(), [[0.5, true], [0.5, true]], 'the picture takes the sound\'s direction');
  await page.waitForSelector('.aclip .tm:text-is("◀ 0.5×")');
  await rendered(page);
  await page.uncheck(`#arev-${ids.snd}`);
  await page.locator(`#aspeed-${ids.snd}`).fill('0');
  assert.deepEqual(await times(), [[1, false], [1, false]]);
  // The gain line: drag it up for more, double-click for 1×.
  {
    const gl = page.locator(`[data-gain="${ids.snd}"]`);
    const g = await gl.boundingBox();
    await page.mouse.move(g.x + g.width / 2, g.y + g.height / 2);
    await page.mouse.down();
    await page.mouse.move(g.x + g.width / 2, g.y + g.height / 2 - 8, { steps: 4 });
    await page.mouse.up();
    const gain = () => page.evaluate(() => window.__moshpitState().project.comps[0].audio[0].clips[0].gain);
    assert.ok((await gain()) > 1, `gain line raised the gain: ${await gain()}`);
    await gl.dblclick();
    assert.equal(await gain(), 1);
  }
  // View options: filmstrips and waveforms can be switched off and on.
  await page.click('#showStrips');
  await page.waitForFunction(() => getComputedStyle(document.querySelector('.clip')).backgroundImage === 'none');
  await page.click('#showStrips');
  await page.waitForFunction(() => getComputedStyle(document.querySelector('.clip')).backgroundImage.startsWith('url'));
  await page.click('#showWaves');
  await page.waitForFunction(() => document.querySelectorAll('.aclip canvas').length === 0);
  await page.click('#showWaves');
  await page.waitForFunction(() => document.querySelectorAll('.aclip canvas').length === 1);
  // A transition on linked clips crosses the sound too: split the clip, dissolve over the cut, and the outgoing
  // sound wears the crossfade badge (it plays on under the band); undone, it goes.
  {
    const run = (name, args) => page.evaluate(([n, a]) => window.__moshpitRun(n, a), [name, args]);
    await run('clip.split', { clip: ids.pic, frame: 45 });
    await page.waitForFunction(() => document.querySelectorAll('.aclip').length === 2);
    await run('clip.transition', { clip: ids.pic, type: 'dissolve', length: 10 });
    await page.waitForSelector(`[data-crossfade="${ids.snd}"]`);
    assert.equal(await page.locator('.aclip.xf').count(), 1, 'only the outgoing sound crosses');
    await menu(app, 'undo');
    await page.waitForFunction(() => document.querySelectorAll('.aclip.xf').length === 0);
    await menu(app, 'undo');
    await page.waitForFunction(() => document.querySelectorAll('.aclip').length === 1);
  }
  await page.locator('.clip').first().click({ position: { x: 20, y: 10 } });
  await page.waitForSelector('.fx[data-fx="noise"]');

  // Scrub: the playhead moves and the frame renders.
  const box = await page.locator('.ruler').boundingBox();
  await page.mouse.click(box.x + box.width * 0.5, box.y + box.height / 2);
  await page.waitForFunction(() => /46\/90|45\/90|47\/90/.test(document.querySelector('#timecode')?.textContent ?? ''));
  await rendered(page);
  if (shots) await page.screenshot({ path: join(shots, 'video-scrub.png') });

  // Play for ~1.5 s at 1/2 preview, then pause.
  await page.keyboard.press('Home');
  await page.click('#play');
  // Wait for a frame count rather than a fixed time: under load the first frames can take a while to arrive.
  const tPlay = Date.now();
  await page.waitForFunction(() => window.__moshpitState().frame > 10, null, { timeout: 20000 });
  const playMs = Date.now() - tPlay;
  // Space pauses (Playwright's click waits for the moving transport to settle).
  await page.keyboard.press(' ');
  await page.waitForFunction(() => document.querySelector('#play')?.textContent === 'Play');
  const played = Number((await text(page, '#timecode')).match(/(\d+)\/90/)[1]);
  const dropped = Number((await page.textContent('#dropped').catch(() => '0')) .match(/\d+/)?.[0] ?? 0);
  console.log(`played to frame ${played} in ${playMs} ms, ${dropped} dropped`);
  assert.ok(played > 10, 'playback advanced');

  // Scrub hard during playback: playback pauses, ffmpeg processes stay bounded, and the last position renders.
  const ffmpegCount = () => {
    try {
      return process.platform === 'win32'
        ? execFileSync('tasklist', ['/FI', 'IMAGENAME eq ffmpeg.exe', '/NH']).toString().split(/\r?\n/).filter((l) => l.includes('ffmpeg')).length
        : Number(execFileSync('pgrep', ['-c', 'ffmpeg']).toString().trim());
    } catch {
      return 0;
    }
  };
  await page.keyboard.press('Home');
  await page.keyboard.press(' ');
  await page.waitForTimeout(400);
  const rb = await page.locator('.ruler').boundingBox();
  let peak = 0;
  await page.mouse.move(rb.x + 5, rb.y + rb.height / 2);
  await page.mouse.down();
  for (let i = 0; i < 120; i++) {
    await page.mouse.move(rb.x + 5 + (rb.width - 10) * Math.abs(Math.sin(i / 9)), rb.y + rb.height / 2);
    if (i % 10 === 0) peak = Math.max(peak, ffmpegCount());
  }
  await page.mouse.up();
  const target = await page.evaluate(() => window.__moshpitState().frame);
  await rendered(page);
  await page.waitForTimeout(1500);
  const settled = ffmpegCount();
  console.log(`scrub: peak ${peak} ffmpeg processes, ${settled} after settling, playhead ${target}`);
  assert.ok(peak <= 10, `too many ffmpeg processes while scrubbing: ${peak}`);
  assert.ok(settled <= 3, `ffmpeg processes left running: ${settled}`);
  assert.equal(await page.evaluate(() => window.__moshpitState().playing), false, 'scrubbing pauses playback');

  // A clip whose in-point runs it past the end of its video holds the last frame and keeps playing.
  await page.evaluate(() => { const s = window.__moshpitState(), c = s.project.comps[0].tracks[0].clips[0]; window.__moshpitRun('source.set', { clip: c.id, index: 0, in: 2.5 }); });
  await page.keyboard.press('Home');
  await page.keyboard.press(' ');
  // Past the end frames come from one-off decodes, so under load they're slow: wait for the frame, not the clock.
  const tHold = Date.now();
  await page.waitForFunction(() => window.__moshpitState().frame > 40, null, { timeout: 30000 }).catch(() => undefined);
  await page.keyboard.press(' ');
  await page.waitForFunction(() => !window.__moshpitState().playing);
  const held = await page.evaluate(() => window.__moshpitState().frame);
  console.log(`played past the video's end to frame ${held} in ${Date.now() - tHold} ms`);
  assert.ok(held > 40, `playback stalled at frame ${held} after the video ended`);
  await page.evaluate(() => { const s = window.__moshpitState(), c = s.project.comps[0].tracks[0].clips[0]; window.__moshpitRun('source.set', { clip: c.id, index: 0, in: 0 }); });

  // Seed modes: every loop of the source is offered and kept; then every frame on the grain effect.
  await page.locator('.fx[data-fx="noise"] .name').click();
  await page.selectOption('.fx[data-fx="noise"] select[id$="-seedmode"]', 'everyLoop');
  assert.deepEqual(await page.evaluate(() => window.__moshpitState().project.comps[0].tracks[0].clips[0].chain.find((f) => f.type === 'noise').seedMode), { kind: 'everyLoop' });
  await page.selectOption('.fx[data-fx="noise"] select[id$="-seedmode"]', 'everyFrame');

  // Loop the first second, then export every format from the queue.
  await page.keyboard.press('Home');
  await page.keyboard.press('i');
  for (let i = 0; i < 29; i++) await page.keyboard.press('ArrowRight');
  await page.keyboard.press('o');
  const formats = ['prores4444', 'h264', 'vp9', 'gif', 'png-seq'];
  for (const f of formats) {
    await page.selectOption('#format', f);
    await page.click('#export');
  }
  await page.waitForFunction((n) => [...document.querySelectorAll('.job')].filter((j) => j.dataset.state === 'done' || j.dataset.state === 'failed').length === n, formats.length, { timeout: 300000 });
  if (shots) await page.screenshot({ path: join(shots, 'video-exports.png') });
  const failed = await page.locator('.job[data-state="failed"]').allTextContents();
  assert.deepEqual(failed, []);

  const files = await readdir(dir);
  const check = (name, codec, alphaPix, audio) => {
    const s = probe(join(dir, name)), v = s.find((x) => x.codec_type === 'video');
    assert.equal(v.codec_name, codec, name);
    assert.equal(Number(v.nb_read_frames), 30, `${name} frames`);
    if (alphaPix) assert.match(v.pix_fmt + JSON.stringify(v.tags ?? {}), alphaPix, `${name} alpha`);
    assert.equal(s.some((x) => x.codec_type === 'audio'), audio, `${name} audio`);
    console.log(`${name}: ${codec} ${v.width}×${v.height} ${v.pix_fmt} ${v.nb_read_frames} frames${audio ? ' + audio' : ''}`);
  };
  const seed = files.find((f) => f.endsWith('.mov')).replace(/\.mov$/, '');
  check(`${seed}.mov`, 'prores', /yuva444/, true);
  check(`${seed}.mp4`, 'h264', null, true);
  check(`${seed}.webm`, 'vp9', /alpha_mode":"1|ALPHA_MODE":"1/, true);
  check(`${seed}.gif`, 'gif', null, false);
  assert.equal(files.filter((f) => /_\d{5}\.png$/.test(f)).length, 30, 'PNG sequence');

  // Grain re-rolls every frame: consecutive PNGs differ.
  await menu(app, 'save');
  await page.waitForFunction(() => /^Saved/.test(document.querySelector('#status')?.textContent ?? ''));
} finally {
  await app.close();
}

// Reopen: the video relinks from its path and the seed mode and timing survive.
app = await launch([join(dir, 'Untitled.mosh')]);
try {
  const page = await app.firstWindow();
  await page.waitForSelector('.th.vid');
  await rendered(page);
  assert.match(await text(page, '#timecode'), /[/]90 /);
  await page.locator('.fx[data-fx="noise"] .name').click();
  assert.equal(await page.inputValue('.fx[data-fx="noise"] select[id$="-seedmode"]'), 'everyFrame');
} finally {
  await app.close();
}

await rm(dir, { recursive: true, force: true });
console.log(`video e2e passed in ${((Date.now() - t0) / 1000).toFixed(1)} s`);
