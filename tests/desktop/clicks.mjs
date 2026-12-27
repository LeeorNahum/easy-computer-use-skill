// Somebody clicks in their own window while an agent works in a minimized Edge window, at another moment each time. Their window has to
// keep the front, and Edge has to be minimized again.
import { Client, testEnv, text } from '../program/fakes.mjs';
import { clickAt, done, ends, helper, page, sleep, target, watcher } from './desk.mjs';
const out = { rows: [], wrong: 0 }, desk = helper(), front = helper('front'), agent = new Client(testEnv().env); ends.push(() => agent.kill());
await Promise.all([desk.ready, front.ready, agent.init()]);
try {
  const own = await target(desk, 'forms', 'Ecu Own', 760, 430), p = await page(desk, { title: 'Ecu Clicks', at: [820, 480], size: [520, 440] }); await sleep(1500);
  const window = (await agent.call('list_windows')).structuredContent.windows.find((w) => w.title === 'Ecu Clicks').window;
  const ref = /\[(e\d+)\] textbox "Note"/.exec(text(await agent.call('read_window', { window })))?.[1], watch = watcher('clicks'); await watch.ready();
  for (let n = 0; n < 12; n++) {
    await agent.call('manage_window', { window, action: 'minimize' }); await front.ask('front.show', { hwnd: own.hwnd }); await sleep(1700);
    const from = Date.now(), act = agent.call('press_key', { ref, text: 'x' }); await sleep((n % 6) * 150);
    const clicked = await clickAt(own, own.rect[0] + 60, own.rect[1] + 80).then(() => true, () => false), said = text(await act).replace(/\s+/g, ' ').slice(0, 90); await sleep(1200);
    const [mine, edge] = await Promise.all([own, p].map((w) => desk.ask('test.window', { hwnd: w.hwnd }))), right = clicked && mine.front && edge.minimized; if (!right) out.wrong++;
    out.rows.push({ n, right, clicked, own: mine.front, minimized: edge.minimized, said, fronts: watch.now().filter((l) => l.kind === 'front' && l.t >= from).map((l) => `${l.t - from} ${l.who.split('/')[0]}`) });
  }
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
