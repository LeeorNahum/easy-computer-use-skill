// A window that was just opened stays behind for some seconds. When the agent brings it forward on purpose in that time, or points at
// something in it, it stays in front.
import { Client, testEnv } from '../program/fakes.mjs';
import { done, ends, helper, sleep, target } from './desk.mjs';
const out = { rows: [], wrong: 0 }, desk = helper(), front = helper('front'), agent = new Client(testEnv().env); ends.push(() => agent.kill());
await Promise.all([desk.ready, front.ready, agent.init()]);
try {
  const cover = await target(desk, 'forms', 'Ecu Cover', 260, 160);
  for (const wait of [0, 0, 600, 600, 1500, 1500]) {
    await front.ask('front.show', { hwnd: cover.hwnd }); await sleep(900);
    const opened = (await agent.call('open_app', { name: 'Calculator', new_window: true })).structuredContent, behind = (await desk.ask('test.window', { hwnd: cover.hwnd })).front;
    await sleep(wait);
    const said = (await agent.call('manage_window', { window: opened.window, action: 'front' })).structuredContent.front, after = [];
    const calc = (await desk.ask('test.find', { title: 'Calculator' })).find((w) => w.class === 'ApplicationFrameWindow');
    for (const ms of [0, 100, 400, 1500, 2000]) { await sleep(ms); after.push((await desk.ask('test.window', { hwnd: calc.hwnd })).front); }
    const right = behind && said && after.every(Boolean); if (!right) out.wrong++;
    out.rows.push({ wait, right, behind, said, after });
    await agent.call('manage_window', { window: opened.window, action: 'close' }); await sleep(500);
  }
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
