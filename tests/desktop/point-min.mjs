// Clicks at a point of a screenshot, through the tool, on a part of a page that only a picture shows, in a minimized and a covered Edge
// window. Says for each miss what the tool answered.
//   node point-min.mjs [times each]
import { existsSync, readFileSync } from 'node:fs';
import { Client, testEnv, text } from '../program/fakes.mjs';
import { done, ends, helper, page, sleep, target, until } from './desk.mjs';
const out = {}, desk = helper(), front = helper('front'), env = testEnv().env, trace = env.ECU_TRACE = `${env.ECU_STATE_DIR}/trace.txt`, agent = new Client(env); ends.push(() => agent.kill());
await Promise.all([desk.ready, front.ready, agent.init()]);
try {
  const cover = await target(desk, 'forms', 'Ecu Cover', 180, 130), p = await page(desk, { size: [500, 400] }); await until(() => p.got().some((e) => e.got === 'started'), 12_000);
  const [x, y] = p.rect, times = Number(process.argv[2] ?? 20);
  await sleep(500); await front.ask('front.show', { hwnd: cover.hwnd }); await desk.ask('test.over', { hwnd: cover.hwnd, on: true });
  for (const how of (process.argv[3] ?? 'minimized,covered').split(',')) {
    await desk.ask('test.show', { hwnd: p.hwnd, how: how === 'minimized' ? 7 : 4 }); await sleep(900);
    const { window } = (await agent.call('list_windows')).structuredContent.windows.find((w) => w.title === 'Ecu Page');
    const shot = await agent.call('screenshot', { window }), s = out[how] = { shot: text(shot).slice(0, 80), tries: 0, arrived: 0, misses: [] };
    for (let i = 0; i < times; i++) {
      const from = p.got().length, r = await agent.call('click', { window, at: [340 + i % 5 * 20, 260 + i % 4 * 20] });
      const got = await until(() => p.got().slice(from).filter((e) => e.got === 'canvas-Left').length, 600) || 0;
      s.tries++; s.arrived += got === 1; if (got !== 1) s.misses.push(`${got} ${text(r).replace(/\s+/g, ' ').slice(0, 170)}`); else s.said ??= text(r).replace(/\s+/g, ' ').slice(0, 140);
    }
  }
  out.shownAgain = existsSync(trace) ? readFileSync(trace, 'utf8').split('\n').filter((l) => /shown once more/.test(l)).length : 0;
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
