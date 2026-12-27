// Who has the front while a menu that a right-click opened is there, and after Escape. File Explorer's menu belongs to no window as far as
// Windows says, so a rule that goes by windows can take it for a strange one. The person's window is another folder of the same File
// Explorer or a window of another app.
//   node front-menu.mjs <explorer|forms|wpf|edge> [same|other]
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Client, testEnv, text } from '../program/fakes.mjs';
import { done, ends, explorerPlace, folder, helper, page, putExplorerPlace, sleep, target, until, watcher } from './desk.mjs';
const [kind = 'explorer', whose = 'other'] = process.argv.slice(2);
const out = { kind, whose, rows: [], wrong: 0 }, desk = helper(), front = helper('front'), agent = new Client(testEnv().env); ends.push(() => agent.kill());
await Promise.all([desk.ready, front.ready, agent.init()]);
const short = (said) => said.replace(/^(\S+ \S+) "[^"]*"/, '$1').slice(0, 260);
const list = async () => (await agent.call('list_windows')).structuredContent.windows;
try {
  let a, b, what;
  // A folder in a window of its own, opened at the size it is closed with, so nothing of it stays
  const open = async (name) => {
    const path = join(folder, name); mkdirSync(path); writeFileSync(join(path, 'one.txt'), '1');
    const { window } = (await agent.call('open_app', { name: path })).structuredContent; ends.push(() => agent.call('manage_window', { window, action: 'close' }));
    const win = await until(async () => (await desk.ask('test.find', { title: name }))[0] ?? (await desk.ask('test.find', { title: path }))[0], 8000, 200); if (!win) throw new Error('the folder did not open'); return win;
  };
  if (kind === 'explorer') {
    const kept = explorerPlace(); ends.push(() => putExplorerPlace(kept));
    a = await open('ecu menu a'); if (whose === 'same') b = await open('ecu menu b'); what = 'one.txt';
    await sleep(3200); // a window that was just opened is kept behind for 3 s, and bringing it forward from here is not known to the server
  } else if (kind === 'edge') { a = await page(desk, { title: 'Ecu Menu', at: [140, 90], size: [520, 460] }); what = 'Save'; }
  else { a = await target(desk, kind, 'Ecu Menu', 140, 90); what = 'Row 2'; }
  b ??= await target(desk, 'forms', 'Ecu Menu Person', 220, 150);
  await front.ask('front.show', { hwnd: b.hwnd }); await sleep(1500);
  const known = await list(), window = known.find((w) => w.title === a.title)?.window; if (!window) throw new Error('its window is not in the list');
  const has = async () => { const [x, y] = await Promise.all([b, a].map((w) => desk.ask('test.window', { hwnd: w.hwnd }))); return x.front ? 'home' : y.front ? 'ITS OWN' : 'another'; };
  const watch = watcher('menu'); await watch.ready();
  for (const state of ['covered', 'covered', 'minimized', 'minimized']) {
    if (state === 'minimized') await agent.call('manage_window', { window, action: 'minimize' });
    await front.ask('front.show', { hwnd: b.hwnd }); await sleep(1700);
    const from = Date.now(), ref = new RegExp(`\\[(e\\d+)\\][^\\[]*"${what}`).exec(text(await agent.call('find', { window, query: what })))?.[1], before = await has();
    const said = text(await agent.call('click', { ref, button: 'right' })).replace(/\s+/g, ' '), answered = Date.now(), open = []; for (const wait of [0, 800]) { await sleep(wait); open.push(await has()); }
    const closed = text(await agent.call('press_key', { window, key: 'Escape' })).replace(/\s+/g, ' '), after = []; for (const wait of [0, 500, 900]) { await sleep(wait); after.push(await has()); }
    const took = answered - from, names = (said.match(/menuitem/g) ?? []).length, left = (await desk.ask('test.window', { hwnd: a.hwnd })), right = before === 'home' && after.slice(1).every((x) => x === 'home') && left.minimized === (state === 'minimized');
    if (!right) out.wrong++;
    out.rows.push({ state, right, before, whileOpen: open, afterEscape: after, entriesNamed: names, minimized: left.minimized, tookMs: took, said: short(said), closed: short(closed), fronts: watch.now().filter((l) => l.kind === 'front' && l.t >= from).map((l) => `${l.t - from} ${l.who.replace(/\[.*/, '')}`) });
    if (state === 'minimized') await agent.call('manage_window', { window, action: 'restore' });
  }
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
