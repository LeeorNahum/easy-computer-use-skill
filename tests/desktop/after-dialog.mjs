// Text typed into Notepad right after its Save as dialog closed, many times. It has to arrive whole, or be told as unsure. Works in a file
// of its own and closes the tab of that file at the end.
//   node after-dialog.mjs [times]
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Client, testEnv, text } from '../program/fakes.mjs';
import { closeTabs, done, ends, folder, helper, sleep, target } from './desk.mjs';
const out = { tries: 0, whole: 0, wrong: [] }, desk = helper(), front = helper('front'), agent = new Client(testEnv().env); ends.push(() => agent.kill());
await Promise.all([desk.ready, front.ready, agent.init()]);
const say = async (name, args) => { const r = await agent.call(name, args); return { error: r.isError === true, text: text(r).replace(/\s+/g, ' '), state: r.structuredContent?.state, data: r.structuredContent }; };
try {
  const cover = await target(desk, 'forms', 'Ecu Cover', 180, 130); await front.ask('front.show', { hwnd: cover.hwnd });
  const file = join(folder, 'ecu dialog 0.txt'); writeFileSync(file, 'start');
  const opened = await say('open_app', { name: 'C:\\Windows\\System32\\notepad.exe', arguments: [file] }), window = opened.data.window; await sleep(1500);
  let wanted = 'start';
  const holds = async () => { const all = (await desk.ask('ui.read', { hwnd: (await desk.ask('test.find', { title: 'ecu dialog' }).then((l) => l[0]) ?? (await desk.ask('test.find', { title: '*ecu dialog' }))[0]).hwnd })).nodes; return all.find((n) => /Text editor/i.test(n.name ?? ''))?.value; };
  await say('press_key', { window, key: 'Control+End' });
  for (let i = 1; i <= Number(process.argv[2] ?? 8); i++) {
    const menu = await say('click', { window, menu: ['File', 'Save as'] }), saved = await say('file_dialog', { window, paths: [join(folder, `ecu dialog ${i}.txt`)] });
    if (menu.error || saved.error) { out.wrong.push({ i, menu: menu.text.slice(0, 120), saved: saved.text.slice(0, 160) }); await say('file_dialog', { window, cancel: true }); continue; }
    const typed = await say('press_key', { window, text: ` t${i}` }); await sleep(400);
    const now = await holds(); out.tries++;
    if (now === `${wanted} t${i}`) { out.whole++; if (typed.state !== 'done') (out.unsureThoughWhole ??= []).push(typed.text.slice(0, 120)); wanted = now; } else { out.wrong.push({ i, holds: String(now).slice(-30), wanted: `${wanted} t${i}`.slice(-30), state: typed.state, said: typed.text.slice(0, 200) }); wanted = now ?? wanted; await say('press_key', { window, key: 'Control+End' }); }
  }
  out.saved = (await say('press_key', { window, key: 'Control+S' })).state; await sleep(500);
  out.closedTabs = await closeTabs(agent, window, Array.from({ length: 40 }, (_, i) => `ecu dialog ${i}.txt`));
  if ((await agent.call('list_windows')).structuredContent.windows.some((w) => w.window === window)) out.closed = (await say('manage_window', { window, action: 'close' })).text.slice(0, 100);
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
