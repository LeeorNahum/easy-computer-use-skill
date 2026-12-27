// Opens a real app in a window of its own, covers it, sends tool calls to it as an agent would and prints each answer. A watcher
// records the front window, the pointer and injected input meanwhile.
//   node tests/desktop/app.mjs <t3code|terminal|calculator|notepad|paint|explorer|settings> <file with a JSON list of [tool, arguments]>
// In the arguments, "$w" stands for the window and "$new" for the last one an action opened. No other window can be named, since those
// belong to somebody. {"ref": "button \"Start\""} takes the reference that was last given to that control.
import { spawn } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Client, testEnv, text } from '../program/fakes.mjs';
import { terminal } from './apps.mjs';
import { done, ends, explorer, folder, helper, sleep, t3code, target, until, watcher } from './desk.mjs';

const [app, file] = process.argv.slice(2);
const client = new Client(testEnv().env);
ends.push(() => client.kill());
const desk = helper();
await Promise.all([desk.ready, client.init()]);

/** Starts a program and finds the window that was not there before */
async function started(command, args, title) {
  const before = new Set((await desk.ask('test.find', { title: '' })).map((w) => w.hwnd));
  spawn(command, args, { stdio: 'ignore', detached: true }).unref();
  const win = await until(async () => (await desk.ask('test.find', { title: '' })).find((w) => !before.has(w.hwnd) && title.test(w.title)), 20_000, 300);
  if (!win) throw new Error(`${command} opened no window`);
  ends.push(async () => { await desk.request('test.close', { hwnd: win.hwnd }); await sleep(600); });
  return win;
}
const note = join(folder, 'note.txt');
const apps = {
  t3code: () => t3code(desk),
  terminal: () => terminal(desk),
  calculator: () => started('calc.exe', [], /^(Calculator|Rechner)/),
  notepad: () => { writeFileSync(note, 'first line\r\nsecond line\r\n'); return started('notepad.exe', [note], /note/i); },
  paint: () => started('mspaint.exe', [], /Paint/),
  explorer: async () => ({ hwnd: await explorer(desk, 'C:\\Windows') }),
  settings: () => started('explorer.exe', ['ms-settings:about'], /Settings/),
};

try {
  const watch = watcher('app');
  await watch.ready();
  const win = await apps[app]();
  await sleep(app === 't3code' ? 5000 : 1500);
  const place = win.rect ?? [100, 100];
  const cover = await target(desk, 'forms', 'Ecu Cover', place[0] + 10, place[1] + 10);
  await desk.ask('test.over', { hwnd: cover.hwnd, on: true });
  // An app that opened in front is not to stay there, since an agent mostly works behind what a person has in front
  if ((await desk.ask('test.window', { hwnd: win.hwnd })).front) {
    const front = helper('front'); await front.ready;
    await front.request('front.show', { hwnd: cover.hwnd });
  }
  await sleep(500);
  const began = Date.now();
  const listed = (await client.call('list_windows')).structuredContent.windows;
  const handles = await desk.ask('test.window', { hwnd: win.hwnd });
  const window = listed.find((w) => w.title === handles.title)?.window;
  console.log(`window ${window} "${handles.title}" class ${handles.class}`);
  let said = '', opened;
  const refOf = (control) => said.match(new RegExp(`(?<=\\[)e\\d+(?=\\] ${control.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')})`, 'g'))?.at(-1);
  const filled = (key, value) => {
    if (Array.isArray(value)) return value.map((one) => filled('', one));
    if (value && typeof value === 'object') return Object.fromEntries(Object.entries(value).map(([key, v]) => [key, filled(key, v)]));
    if (key === 'ref') return refOf(value) ?? value;
    if (key !== 'window') return value;
    const named = { $w: window, $new: opened }[value];
    if (!named) throw new Error(`the test may not touch ${value}`);
    return named;
  };
  for (const [tool, args] of JSON.parse(readFileSync(file, 'utf8'))) {
    const sent = filled('', args), from = performance.now();
    const result = await client.call(tool, sent);
    const answer = text(result);
    said += `\n${answer}`;
    opened = answer.match(/Opened window (w\d+)/)?.[1] ?? opened;
    console.log(`\n=== ${tool} ${JSON.stringify(sent)} ${Math.round(performance.now() - from)} ms${result.isError ? ' ERROR' : ''}\n${answer.slice(0, 6000)}`);
    await sleep(200);
  }
  const seen = (await watch.stop()).filter((l) => l.t >= began);
  console.log(`\nwatcher: front ${JSON.stringify(seen.filter((l) => l.kind === 'front').map((l) => l.who))}, pointer moves ${seen.filter((l) => l.kind === 'pointer').length}, end ${JSON.stringify(seen.at(-1))}`);
} catch (error) { console.log(error.stack); }
await done();
process.exit(0);
