// A button that opens a dialog, the dialog itself, and a menu path, with other windows on top.
import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { Client, removeTestDirs, testEnv, text } from '../program/fakes.mjs';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { done, helper, sleep, target, until, watcher } from './desk.mjs';

const { env } = testEnv();
const client = new Client(env);
after(async () => { client.kill(); await done(); removeTestDirs(); });
const desk = helper();
await Promise.all([desk.ready, client.init()]);

for (const kind of (process.env.ECU_KINDS ?? 'forms wpf').split(' ')) test(`${kind}: a dialog opens, is read and answered, and a menu path is followed`, async t => {
  const w = await target(desk, kind, `Ecu Dialog ${kind}`, 200, 150);
  await sleep(500);
  assert.ok(await until(async () => (await desk.request('ui.read', { hwnd: w.hwnd, max: 5 })).ok, 25_000, 300), 'the test window answers');
  const watch = watcher(`dialog-${kind}`);
  await watch.ready();
  const call = async (name, args) => {
    const began = performance.now();
    const result = await client.call(name, args);
    const took = Math.round(performance.now() - began);
    await sleep(250);
    const heard = w.heard();
    t.diagnostic(`${kind} ${name} ${JSON.stringify(args)} ${took} ms\n${text(result)}\n  >> ${heard.join(' | ')}`);
    return { text: text(result), data: result.structuredContent, error: result.isError === true, heard, took };
  };
  const window = (await client.call('list_windows')).structuredContent.windows.find(x => x.title === `Ecu Dialog ${kind}`).window;
  w.heard();

  const ask = await call('click', { window, text: 'Ask' });
  // On a busy PC the dialog can come after the answer looked for new windows. Then it is named as what lies over the window.
  const dialog = (ask.data.opened?.[0] ?? ask.data.over)?.window;
  assert.ok(dialog && !ask.error, ask.text);
  assert.equal(ask.heard.filter(e => e.startsWith('ask')).length, 1);
  const read = await call('read_window', { window: dialog });
  assert.match(read.text, /Really\?/);
  const ok = await call('click', { window: dialog, text: 'OK' });
  assert.deepEqual(ok.heard.filter(e => e.startsWith('answer')), ['answer OK'], ok.text);
  assert.match(ok.text, /The window closed/);

  const menu = await call('click', { window, menu: ['File', 'Export'] });
  assert.equal(menu.heard.filter(e => e === 'menu Export').length, 1, menu.text);
  const none = await call('click', { window, menu: ['File', 'Print'] });
  assert.ok(none.error && none.text.startsWith('OPTION_NOT_FOUND'), none.text);

  const steps = await call('run_steps', { window, steps: [{ tool: 'fill', fields: [{ text: 'Note', value: 'By steps' }] }, { tool: 'click', text: 'Save' }, { tool: 'click', text: 'Nowhere' }, { tool: 'click', text: 'Bold' }] });
  assert.deepEqual(steps.heard.filter(e => /^(click|check|text By)/.test(e)), ['text By steps', 'click Save'], steps.text);
  assert.match(steps.text, /Not started: click/);
  const seen = await watch.stop();
  t.diagnostic(readFileSync(join(env.ECU_STATE_DIR, 'server.log'), 'utf8').split('\n').slice(-40).join('\n'));
  t.diagnostic(`${kind} watcher: ${JSON.stringify(seen.filter(l => ['front', 'pointer'].includes(l.kind)))} ${JSON.stringify(seen.at(-1))}`);
  // An app may come forward by itself, and then the window before gets the front back
  assert.ok(!(await desk.ask('test.window', { hwnd: w.hwnd })).front, 'the front went back');
});
