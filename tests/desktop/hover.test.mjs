// Pointing without clicking: a menu that is there only under the pointer opens, is told, and one of its entries is clicked once, in two
// calls and in one run_steps. The front and the pointer go back afterward, also when no next call comes, and at once for a person.
//   ECU_KINDS="forms wpf chromium"
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { Client, removeTestDirs, testEnv, text } from '../program/fakes.mjs';
import { done, helper, page, sleep, target, until, watcher } from './desk.mjs';

const { env } = testEnv();
const client = new Client(env);
after(async () => { client.kill(); await done(); removeTestDirs(); });
const desk = helper(), front = helper('front');
await Promise.all([desk.ready, front.ready, client.init()]);
const home = await target(desk, 'forms', 'Ecu Hover Home', 700, 420);
await front.ask('front.show', { hwnd: home.hwnd });
// The pointer goes back to where it rests, and a menu there would stay open for a good reason
const resting = watcher('resting');
await resting.ready();
const rests = (await resting.stop()).find(l => l.kind === 'start'), free = rests.x < 660 && rests.y < 560 ? [760, 40] : [120, 120];
const isFront = async (w) => (await desk.ask('test.window', { hwnd: w.hwnd })).front;

for (const kind of (process.env.ECU_KINDS ?? 'forms wpf chromium').split(' ')) test(`${kind}: a menu under the pointer is used and everything goes back`, async t => {
  const title = `Ecu Hover ${kind}`;
  const w = kind === 'chromium' ? await page(desk, { title, file: 'hover.html', size: [460, 340], at: free }) : await target(desk, kind, title, ...free, 'Hover');
  assert.ok(await until(async () => (await desk.request('ui.read', { hwnd: w.hwnd, max: 5 })).ok, 25_000, 300), 'the test window answers');
  await sleep(700);
  if (!await isFront(home)) await front.ask('front.show', { hwnd: home.hwnd });
  const watch = watcher(`hover-${kind}`);
  await watch.ready();
  w.heard();
  const window = (await client.call('list_windows')).structuredContent.windows.find(x => x.title === title).window;
  const call = async (name, args) => {
    const began = performance.now(), result = await client.call(name, args), took = Math.round(performance.now() - began);
    await sleep(300);
    const heard = w.heard();
    t.diagnostic(`${name} ${JSON.stringify(args)} ${took} ms: ${text(result).replaceAll('\n', ' | ').slice(0, 420)} >> ${heard.join(' | ')}`);
    return { text: text(result), error: result.isError === true, entries: heard.filter(e => /^(entry|click)/.test(e.trim())).map(e => e.trim()) };
  };
  const more = { tool: 'click', text: 'More', hover: true };

  const pointed = await call('click', { window, text: 'More', hover: true });
  assert.deepEqual(pointed.entries, [], 'pointing clicks nothing');
  const entry = pointed.text.match(/\[(e\d+)\] \w+ "Copy link"/)?.[1];
  assert.ok(entry && /The pointer stays there/.test(pointed.text), pointed.text);
  assert.ok(await isFront(w), 'the window stays in front');
  assert.deepEqual((await call('click', { ref: entry })).entries, ['entry Copy link']);
  assert.ok(await until(() => isFront(home), 2000), 'the front goes back after the action');

  const both = await call('run_steps', { window, steps: [more, { tool: 'click', text: 'Archive' }] });
  assert.deepEqual(both.entries, ['entry Archive']);
  assert.match(both.text.split('2. click')[0], /"Copy link"/, 'the menu had closed, and is told of again');
  assert.deepEqual((await call('run_steps', { window, steps: [more, { tool: 'click', text: 'Archive', real: true }] })).entries, ['entry Archive'], 'with the real mouse as well');
  assert.ok(await until(() => isFront(home), 2000));

  // A look at the window keeps the pointer there
  await call('click', { window, text: 'More', hover: true });
  await sleep(6000);
  await call('read_window', { window });
  await sleep(6000);
  assert.ok(await isFront(w), 'twelve seconds with a look in between');
  assert.ok(await until(() => isFront(home), 9000), 'nobody goes on, and the front goes back');

  // A person ends it at once. This helper points itself, since only it can be told that somebody touched the keyboard.
  const [l, top] = (await desk.ask('test.window', { hwnd: w.hwnd })).rect;
  await sleep(800);
  assert.ok((await front.ask('front.input', { hwnd: w.hwnd, steps: [{ point: [l + 80, top + 90] }], keep: true })).input.pointing);
  await sleep(300);
  assert.ok(await isFront(w));
  const touched = Date.now();
  await front.ask('front.touch');
  assert.ok(await until(() => isFront(home), 2000, 20), 'and to a person at once');
  t.diagnostic(`given back ${Date.now() - touched} ms after a person's touch`);

  const seen = await watch.stop(), start = seen.find(l => l.kind === 'start'), pointer = seen.filter(l => l.kind === 'pointer');
  t.diagnostic(`fronts ${seen.filter(l => l.kind === 'front').length}, pointer moves ${pointer.length}, ${JSON.stringify(seen.at(-1))}`);
  // The last pointing ended with a person, whose pointer stays where it is
  assert.ok(pointer.slice(0, -1).some(l => l.x === start.x && l.y === start.y), 'the pointer went back');
  assert.ok(!w.heard().some(e => /^(entry|click)/.test(e.trim())));
});

test('forms: a tip that shows under the pointer is told', async t => {
  const w = await target(desk, 'forms', 'Ecu Hover tip', ...free, 'Hover');
  await until(async () => (await desk.request('ui.read', { hwnd: w.hwnd, max: 5 })).ok, 25_000, 300);
  const window = (await client.call('list_windows')).structuredContent.windows.find(x => x.title === 'Ecu Hover tip').window;
  await sleep(1000);
  if (!await isFront(home)) await front.ask('front.show', { hwnd: home.hwnd });
  const said = text(await client.call('click', { window, text: 'Hint', hover: true }));
  t.diagnostic(said);
  assert.match(said, /Saves a copy/);
  assert.ok(await isFront(w));

  // Another agent needs the front meanwhile
  home.heard();
  const other = (await client.call('list_windows')).structuredContent.windows.find(x => x.title === 'Ecu Hover Home').window;
  t.diagnostic(text(await client.call('click', { window: other, text: 'Save', real: true })));
  await sleep(300);
  assert.equal(home.heard().filter(e => e.startsWith('click Save')).length, 1, 'its click arrives once');
  assert.ok(await isFront(home) && !await isFront(w));

  // The helper that holds the pointer ends
  await client.call('click', { window, text: 'Hint', hover: true });
  assert.ok(await isFront(w));
  const pid = Number([...readFileSync(join(env.ECU_STATE_DIR, 'server.log'), 'utf8').matchAll(/helper ready (\d+) for front/g)].at(-1)?.[1]);
  assert.ok(pid, 'the log names the helper');
  process.kill(pid);
  const ended = Date.now();
  assert.ok(await until(() => isFront(home), 25_000), 'the front goes back all the same');
  t.diagnostic(`given back ${Date.now() - ended} ms after the helper ended`);
});
