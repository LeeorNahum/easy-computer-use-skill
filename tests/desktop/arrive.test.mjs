// A long text in a box that works slowly and in one that does not: "Done" is said only when all of it stands there, and steps stop otherwise.
import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { Client, removeTestDirs, testEnv, text } from '../program/fakes.mjs';
import { done, helper, page, sleep, target, until } from './desk.mjs';

const client = new Client(testEnv().env);
after(async () => { client.kill(); await done(); removeTestDirs(); });
const desk = helper();
await Promise.all([desk.ready, client.init()]);
const long = (n) => Array.from({ length: n }, (_, i) => `${i} bookkeeper llll >> 1100`).join(' ');

async function ready(w, title) {
  assert.ok(await until(async () => (await desk.request('ui.read', { hwnd: w.hwnd, max: 5 })).ok, 25_000, 300), 'the test window answers');
  await sleep(700);
  const window = (await client.call('list_windows')).structuredContent.windows.find((x) => x.title === title).window;
  const holds = async () => (await desk.request('ui.read', { hwnd: w.hwnd, max: 300, timeoutMs: 8000 })).result?.nodes.find((n) => n.kind === 'textbox' && n.name === 'Note')?.value ?? '';
  return { window, holds };
}
for (const [n, kind] of [[11, 'slow'], [40, 'slow'], [110, 'forms']]) test(`a ${kind} box that takes its time, ${long(n).length} letters`, async (t) => {
  const title = `Ecu Arrive ${kind} ${n}`, w = await target(desk, kind, title, 200, 150, kind === 'slow' ? 'Office' : 'Target'), { window, holds } = await ready(w, title), words = long(n);
  w.heard();
  const said = text(await client.call('run_steps', { window, steps: [{ tool: 'press_key', text: words }, { tool: 'click', text: 'Save' }] }));
  const now = await holds(), pressed = w.heard().includes('click Save');
  t.diagnostic(`${now.length} of ${words.length} | ${said.replace(/bookkeeper.*bookkeeper/s, '…').replaceAll('\n', ' | ').slice(0, 420)}`);
  if (/1\. press_key: [^\n]*\n(Done|1)/.test(said) || pressed) assert.equal(now, words, 'done only with all of it');
  else assert.ok(/Only \d+ of \d+ characters|Part of it was sent|did not finish within/.test(said) && /Not started: click/.test(said), said.slice(-300));
});
test('a classic box that holds more than Windows reads at once', async (t) => {
  const title = 'Ecu Arrive long', w = await target(desk, 'forms', title, 200, 150), { window } = await ready(w, title), words = long(200);
  const filled = text(await client.call('fill', { window, fields: [{ text: 'Note', value: words }] })), said = text(await client.call('press_key', { window, text: ' and the end' }));
  t.diagnostic(`${filled.slice(0, 60)} | ${said.slice(0, 120)}`);
  assert.ok(words.length > 5000 && /Done/.test(filled) && /Done/.test(said) && !/Only \d+ of/.test(said));
  await sleep(400);
  assert.ok(w.heard().at(-1).endsWith('and the end'));
});
for (const kind of ['chromium', 'wpf']) test(`${kind}: a box that keeps up is done`, async (t) => {
  const title = `Ecu Arrive ${kind}`, w = kind === 'wpf' ? await target(desk, kind, title, 200, 150) : await page(desk, { title }), { window, holds } = await ready(w, title);
  for (const words of ['hello', long(12), kind === 'wpf' ? 'one\ntwo' : 'two  words']) {
    await client.call('fill', { window, fields: [{ text: 'Note', value: '' }] });
    const said = text(await client.call('press_key', { ref: /\[(e\d+)\]/.exec(text(await client.call('find', { window, query: 'textbox "Note"' })))[1], text: words }));
    t.diagnostic(said.replaceAll('\n', ' | ').slice(0, 200));
    assert.ok(/Done/.test(said) && !/Only \d+ of/.test(said));
    assert.equal((await holds()).replaceAll('\r\n', '\n'), words);
  }
});
