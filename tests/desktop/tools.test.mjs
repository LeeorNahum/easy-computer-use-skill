// The tools as an agent uses them, through the server, on test windows that are covered from the start.
//   ECU_KINDS="forms chromium wpf"
import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { Client, removeTestDirs, testEnv, text } from '../program/fakes.mjs';
import { done, helper, page, sleep, target, until } from './desk.mjs';

const { env } = testEnv();
const client = new Client(env);
after(async () => { client.kill(); await done(); removeTestDirs(); });
const desk = helper();
await Promise.all([desk.ready, client.init()]);

for (const kind of (process.env.ECU_KINDS ?? 'forms chromium').split(' ')) test(`${kind}: read, find, fill, click, keys, scroll and wait`, async t => {
  const w = kind === 'chromium' ? await page(desk, { title: 'Ecu Tools page' }) : await target(desk, kind, `Ecu Tools ${kind}`, 200, 150);
  const cover = await target(desk, 'forms', `Ecu Over ${kind}`, 180, 130);
  await desk.ask('test.over', { hwnd: cover.hwnd, on: true });
  await sleep(1000);
  const slow = performance.now();
  assert.ok(await until(async () => (await desk.request('ui.read', { hwnd: w.hwnd, max: 5 })).ok, 20_000, 300), 'the test window answers');
  t.diagnostic(`${kind} answered ${Math.round(performance.now() - slow)} ms after it was asked`);
  w.heard();
  const call = async (name, args) => {
    const began = performance.now();
    const result = await client.call(name, args);
    const took = Math.round(performance.now() - began);
    await sleep(150);
    const heard = w.heard().map(e => e.replaceAll('\r', '')).filter(e => !e.startsWith('visible'));
    t.diagnostic(`${kind} ${name} ${JSON.stringify(args)} ${took} ms\n${text(result)}\n  >> ${heard.join(' | ')}`);
    return { text: text(result), error: result.isError === true, heard };
  };
  const listed = await client.call('list_windows');
  const window = listed.structuredContent.windows.find(x => x.title.startsWith(`Ecu Tools ${kind === 'chromium' ? 'page' : kind}`))?.window;
  assert.ok(window, text(listed));

  const read = await call('read_window', { window });
  const ref = (what) => read.text.match(new RegExp(`\\[(e\\d+)\\] ${what}`))?.[1] ?? assert.fail(`no ${what} in\n${read.text}`);
  assert.match(read.text, kind === 'wpf' ? /list "Rows" \(only the rows near its place, scroll for others\)/ : /and 170 more rows/);

  const found = await call('find', { window, query: 'save button' });
  assert.match(found.text.split('\n')[1], new RegExp(`\\[${ref('button "Save"')}\\] button "Save"`), 'the same control keeps its reference');

  const filled = await call('fill', { window, fields: [{ ref: ref('textbox "Note"'), value: 'Hello there' }, { text: 'Bold', value: true }] });
  assert.ok(filled.heard.includes('text Hello there') && filled.heard.some(e => /^check true$/i.test(e)), filled.text);

  const click = await call('click', { ref: ref('button "Save"') });
  assert.equal(click.heard.filter(e => e.startsWith('click Save')).length, 1);
  const words = await call('click', { window, text: 'Row 4' });
  assert.equal(words.heard.filter(e => e === 'select Row 4').length, 1);

  const scrolled = await call('scroll', { ref: ref('list "Rows"'), direction: 'down', pages: 2 });
  assert.ok(scrolled.heard.some(e => e.startsWith('scroll')), scrolled.text);

  const typed = await call('press_key', { ref: ref('textbox "Note"'), text: '!' });
  assert.ok(typed.heard.some(e => e.startsWith('text') && e.includes('!')), typed.text);
  assert.equal((await call('press_key', { window, key: 'End' })).heard.filter(e => /^key End$/i.test(e)).length, 1);

  assert.match((await call('wait_for', { window, text: 'Row 1', timeout_s: 5 })).text, /It happened/);
  const waiting = await call('wait_for', { window, text: 'no such words', timeout_s: 1 });
  assert.match(waiting.text, /watch: v\d+/);
  assert.match((await call('wait_for', { opens: 'Ecu Tools', timeout_s: 5 })).text, /It is open/);
  const absent = await call('wait_for', { opens: 'no such window at all', timeout_s: 1 });
  assert.match(absent.text, /^Not yet/);
  assert.match((await call('wait_for', { watch: absent.text.match(/v\d+/)[0], timeout_s: 1 })).text, /^Not yet/);
  const stale = await call('click', { ref: 'e99999' });
  assert.ok(stale.error && stale.text.startsWith('REF_NOT_FOUND'));
});
