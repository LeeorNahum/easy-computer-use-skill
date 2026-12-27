// The Open dialog that a click on a page opens while its window is covered or minimized. It must not stay over all windows or take the
// front, it is in the list, and it can be answered.
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Client, testEnv, text } from '../program/fakes.mjs';
import { done, ends, folder, helper, page, sleep, target, until } from './desk.mjs';
const out = { rows: [], wrong: 0 }, desk = helper(), front = helper('front'), agent = new Client(testEnv().env); ends.push(() => agent.kill());
await Promise.all([desk.ready, front.ready, agent.init()]);
try {
  const cover = await target(desk, 'forms', 'Ecu Cover', 160, 100), p = await page(desk, { title: 'Ecu Dialog', at: [140, 80], size: [520, 500], query: '&file=1' });
  await until(() => p.got().some((e) => e.got === 'started'), 12_000); await sleep(800); await front.ask('front.show', { hwnd: cover.hwnd });
  const list = async () => (await agent.call('list_windows')).structuredContent.windows, window = (await list()).find((w) => w.title === 'Ecu Dialog').window, file = join(folder, 'attach me.txt'); writeFileSync(file, 'x');
  for (const how of ['covered', 'covered', 'minimized', 'minimized']) {
    if (how === 'minimized') await agent.call('manage_window', { window, action: 'minimize' });
    await front.ask('front.show', { hwnd: cover.hwnd }); await sleep(1700);
    const attach = /\[(e\d+)\] button "Attach/.exec(text(await agent.call('find', { window, query: 'Attach' })))?.[1], said = text(await agent.call('click', { ref: attach })).replace(/\s+/g, ' ');
    const dialog = await until(async () => (await list()).find((w) => w.title === 'Open' && w.over === window), 6000, 150), hwnd = dialog && (await desk.ask('test.find', { title: 'Open' })).find((w) => w.class === '#32770')?.hwnd;
    const looks = []; for (const wait of [0, 1500]) { await sleep(wait); const d = hwnd ? await desk.ask('test.window', { hwnd }) : {}; looks.push({ onTop: !!(d.look & 8), front: d.front, coverInFront: (await desk.ask('test.window', { hwnd: cover.hwnd })).front }); }
    const from = p.got().length, answered = dialog ? text(await agent.call('file_dialog', { window: dialog.window, paths: [file] })).replace(/\s+/g, ' ').slice(0, 600) : 'no dialog';
    const arrived = !!await until(() => p.got().slice(from).some((e) => e.got === 'file' && e.detail === 'attach me.txt'), 3000);
    const right = !!dialog && arrived && looks.every((l) => !l.onTop && !l.front && l.coverInFront); if (!right) out.wrong++;
    out.rows.push({ how, right, named: /window w\d+ "Open"/i.test(said), arrived, looks, answered: answered.replaceAll(folder, '...').slice(0, 400), said: said.slice(0, 220) });
    if (how === 'minimized') await agent.call('manage_window', { window, action: 'restore' });
    await agent.call('press_key', { window, key: 'Escape' });
  }
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
