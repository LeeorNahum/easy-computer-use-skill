// A read of a covered page shows what the page holds now, not what it held when it was last drawn.
import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { done, helper, page, sleep, target } from './desk.mjs';

after(done);
const desk = helper();
await desk.ready;

test('a covered page is read as it is now', async t => {
  const w = await page(desk, { rows: 20, query: '&clock=1' });
  const cover = await target(desk, 'forms', 'Ecu Cover', 180, 130);
  await desk.ask('test.over', { hwnd: cover.hwnd, on: true });
  await sleep(3000);
  const ages = [], frames = [];
  for (const pause of [0, 300, 1500, 4000, 100, 4000]) {
    await sleep(pause);
    const { nodes } = await desk.ask('ui.read', { hwnd: w.hwnd });
    const word = (name) => nodes.find((n) => n.name?.startsWith(name + ' '))?.name.split(' ')[1];
    ages.push(Date.now() - Number(word('clock')));
    frames.push(Number(word('frame')));
  }
  t.diagnostic(`age of what was read, in ms: ${ages.join(' ')}, frames drawn: ${frames.join(' ')}, page said ${w.seen().join(' ')}`);
  assert.ok(ages.every((age) => age < 1500), ages.join(' '));
});
