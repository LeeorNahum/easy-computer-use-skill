// One whole path through the tools themselves, as an agent would go: open an app, read it, act, look, save, close.
//   node desk-tools.mjs [open|notepad|manage|clipboard|picture ...]
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Client, testEnv, text } from '../program/fakes.mjs';
import { closeTabs, done, folder, helper, sleep, target, watcher } from './desk.mjs';

const only = process.argv.slice(2);
const { env } = testEnv();
const agent = new Client(env);
const say = (...x) => console.log(...x);
let slowest = 0;
const call = async (name, args = {}, quiet) => {
  const began = performance.now(), r = await agent.call(name, args), ms = Math.round(performance.now() - began);
  slowest = Math.max(slowest, ms);
  const said = text(r).replace(/\s+/g, ' ').slice(0, 330);
  if (!quiet && name !== "list_windows") say(`${r.isError ? 'ERROR ' : ''}${name} ${JSON.stringify(args).slice(0, 150)} (${ms} ms): ${said}`);
  return { ...r.structuredContent, isError: r.isError, said, image: r.content.find((c) => c.type === 'image')?.data };
};
const part = async (name, run) => { if (only.length && !only.includes(name)) return; say(`== ${name}`); try { await run(); } catch (error) { say(error.stack); } };
await agent.init();
const desk = helper(); await desk.ready;
const watch = watcher('tools'); await watch.ready();
const opened = [];
try {
  await part('open', async () => {
    for (const name of ['Calculator', 'calculator', 'Bluetooth settings', 'Paint', folder, 'no such app at all']) { const r = await call('open_app', { name }); if (r.window && !r.already) opened.push(r.window); }
    await call('list_windows');
  });
  await part('notepad', async () => {
    const file = join(folder, 'first.txt'), second = join(folder, 'new', 'second.txt');
    writeFileSync(file, 'one\r\ntwo');
    const { window } = await call('open_app', { name: 'C:\\Windows\\System32\\notepad.exe', arguments: [file] });
    if (!window) return;
    opened.push(window);
    await call('read_window', { window });
    await call('press_key', { window, key: 'Control+End' });
    await call('press_key', { window, text: ' three' });
    const asked = await call('click', { window, menu: ['File', 'Save as'] });
    const { windows } = await call('list_windows');
    const dialog = windows.find((w) => /^Save/.test(w.title));
    say('dialog', dialog?.window, asked.isError ? 'not asked' : '');
    await call('file_dialog', { window, paths: [second] });
    await sleep(2500); say(readdirSync(folder, { recursive: true }).join(' | '), JSON.stringify(readFileSync(file, 'utf8')));
    await call('list_windows');
    say('saved:', existsSync(second) && JSON.stringify(readFileSync(second, 'utf8')));
    await call('press_key', { window, text: ' four' });
    await call('click', { window, menu: ['File', 'Save as'] });
    await call('file_dialog', { window, paths: [second] }); // it is there already
    await call('file_dialog', { window, paths: [second], replace: true });
    await sleep(1500); say('replaced:', JSON.stringify(readFileSync(second, 'utf8')));
    await call('click', { window, menu: ['File', 'Open'] });
    await call('file_dialog', { window, paths: [join(folder, 'missing.txt')] });
    await call('file_dialog', { window, paths: [file] });
    await call('click', { window, menu: ['File', 'Open'] });
    await call('file_dialog', { window, cancel: true });
    say('its tabs closed', await closeTabs(agent, window, ['first.txt', 'second.txt']));
  });
  await part('manage', async () => {
    const t = await target(desk, 'forms', 'Ecu Managed', 300, 200);
    const { windows } = await call('list_windows');
    const window = windows.find((w) => w.title === 'Ecu Managed').window;
    for (const args of [{ action: 'move', place: [120, 90], size: [640, 520] }, { action: 'maximize' }, { action: 'restore' }, { action: 'minimize' }, { action: 'restore' }, { action: 'move', display: 1 }, { action: 'front' }, { action: 'close' }]) await call('manage_window', { window, ...args });
    say('window told of', t.got().map((e) => e.got).join(' '));
  });
  await part('clipboard', async () => {
    const before = await call('clipboard', { action: 'read' }, true); // someone's own, so it is not shown
    if (before.files || before.image || before.other) return say('something is on it, so it is left alone');
    await call('clipboard', { action: 'set', text: 'Zoë\n"5%" 🙂' }); await call('clipboard', { action: 'read' });
    const png = join(folder, 'shot.png'); await call('screenshot', { display: 1, path: png });
    await call('clipboard', { action: 'set', picture: png }); await call('clipboard', { action: 'read', picture: join(folder, 'back.png') });
    await call('clipboard', { action: 'set', files: [png] }); await call('clipboard', { action: 'read' });
    await call('clipboard', { action: 'clear' });
    if (before.text) await call('clipboard', { action: 'set', text: before.text }, true);
  });
} finally {
  for (const window of opened) await call('manage_window', { window, action: 'close' });
  const log = await watch.stop();
  say('front:', log.filter((l) => l.kind === 'front').map((l) => `${l.t - log[0].t} ${l.who}`).join(', '), '| pointer', log.filter((l) => l.kind === 'pointer').length, '| slowest', slowest);
  await call('status');
  agent.kill();
}
await done();
process.exit(0);
