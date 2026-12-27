// Windows that run as administrator, worked through the tools: classic and WPF, each read, pressed, filled, typed into, clicked with the
// real mouse, pictured, moved and closed. What truly arrived is in the windows' own logs.
import { execFileSync } from 'node:child_process';
import { join } from 'node:path';
import { Client, testEnv, text } from '../program/fakes.mjs';
import { built, done, folder, helper, lines, sleep, target, until, watcher } from './desk.mjs';

const { env } = testEnv(), agent = new Client(env), out = {};
const desk = helper(); await desk.ready; await agent.init();
const watch = watcher('admin'); await watch.ready();
try {
  const cover = await target(desk, 'forms', 'Ecu Cover', 260, 160);
  for (const kind of process.argv.slice(2).length ? process.argv.slice(2) : ['forms', 'wpf']) {
    const title = `Ecu Admin ${kind}`, log = join(folder, `admin-${kind}.jsonl`), said = (out[kind] = []);
    execFileSync('powershell.exe', ['-NoProfile', '-Command', `Start-Process -FilePath '${built('Target')}' -Verb RunAs -ArgumentList '${kind}','"${log}"','"${title}"','300','200'`], { windowsHide: true });
    const win = await until(async () => (await desk.ask('test.find', { title }))[0], 20_000, 200);
    if (!win) { said.push('did not open'); continue; }
    await desk.ask('test.over', { hwnd: cover.hwnd, on: true });
    const { structuredContent: { windows } } = await agent.call('list_windows');
    const { window } = windows.find((w) => w.title === title);
    const step = async (name, args, wanted) => {
      const from = lines(log).length, began = performance.now(), r = await agent.call(name, { window, ...args });
      const came = wanted ? await until(() => lines(log).slice(from).filter((e) => wanted(e)).length, 1200) : '';
      said.push(`${name} ${JSON.stringify(args)} ${Math.round(performance.now() - began)} ms: ${came === '' ? '' : `arrived ${came ?? 0}. `}${text(r).replace(/\s+/g, ' ').slice(0, 170)}`);
      return r;
    };
    await step('read_window', {});
    await step('click', { text: 'Save' }, (e) => e.got === 'click');
    await step('fill', { fields: [{ text: 'Note', value: 'filled' }] }, (e) => e.got === 'text' && e.detail === 'filled');
    await step('click', { text: 'Bold' }, (e) => e.got === 'check');
    const note = /\[(e\d+)\]/.exec(text(await agent.call('find', { window, query: 'Note' })))?.[1];
    await step('press_key', { ref: note, text: ' typed' }, (e) => e.got === 'text' && e.detail.includes('typed'));
    await step('click', { text: 'Row 3', button: 'right' }, (e) => e.got === 'context');
    await step('press_key', { key: 'Escape' });
    await step('click', { text: 'Save', real: true }, (e) => e.got === 'click');
    await step('screenshot', {});
    await step('manage_window', { action: 'move', place: [320, 220] });
    await step('manage_window', { action: 'close' });
    said.push(await until(async () => !(await desk.ask('test.find', { title })).length, 4000) ? 'gone' : 'STILL THERE');
  }
  await sleep(300);
  out.helpers = (await agent.call('status')).structuredContent.helpers.map((h) => [h.for, h.running, h.lastError]);
  out.front = (await watch.stop()).filter((l) => l.kind === 'front').map((l) => l.who);
} catch (error) { out.error = error.stack; }
agent.kill();
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
