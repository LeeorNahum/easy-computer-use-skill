// Every action through UI Automation on test windows that log what reached them. Each answer is held against that log.
import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { done, helper, page, sleep, target } from './desk.mjs';

after(done);
const desk = helper();
await desk.ready;
const ask = desk.ask;
const kinds = (process.env.ECU_KINDS ?? 'forms wpf').split(' ');

for (const kind of kinds) test(`${kind}: read, set, press, tick, select and scroll`, async t => {
  const w = kind === 'chromium' ? await page(desk) : await target(desk, kind, `Ecu Act ${kind}`, 200, 150);
  if (kind === 'chromium') { // covered from the start
    const cover = await target(desk, 'forms', 'Ecu Cover', 180, 130);
    await ask('test.over', { hwnd: cover.hwnd, on: true });
  }
  await sleep(800);
  w.heard();
  const read = async () => (await ask('ui.read', { hwnd: w.hwnd })).nodes;
  const nodes = await read();
  const the = (role, name) => nodes.find(n => n.kind === role && n.name === name) ?? assert.fail(`no ${role} ${name}`);
  const act = async (target, what, value) => {
    const answer = await ask('ui.act', { hwnd: w.hwnd, target, do: what, value });
    await sleep(150);
    const heard = w.heard();
    t.diagnostic(`${kind} ${what} ${target.kind} ${target.name}: ${JSON.stringify(answer)} | ${heard.join(' | ')}`);
    return { ...answer, heard };
  };

  const words = kind === 'chromium' ? 'One line' : 'Two\nlines'; // its field has one line
  const text = await act(the('textbox', 'Note'), 'set', words);
  assert.equal(text.state, 'done');
  assert.equal(text.asAsked, true);
  assert.ok(text.heard.some(e => e.replace('\r', '') === `text ${words}`), 'the app was told of the text');

  const press = await act(the('button', 'Save'), 'press');
  assert.deepEqual([press.state, press.heard.filter(e => e.startsWith('click Save')).length], ['done', 1]);

  const tick = await act(the('checkbox', 'Bold'), 'toggle', true);
  assert.deepEqual([tick.state, tick.now.state.includes('checked'), tick.heard.some(e => /^check true$/i.test(e))], ['done', true, true]);
  const again = await act(the('checkbox', 'Bold'), 'toggle', true);
  assert.deepEqual([again.already, again.heard.filter(e => e.startsWith('check'))], [true, []]);

  const row = await act(the('option', 'Row 3'), 'select');
  assert.equal(row.now.state.includes('selected'), true);
  assert.equal(row.heard.filter(e => e === 'select Row 3').length, 1, 'the app was told of the row once');

  const scroll = await act(the('list', 'Rows'), 'scroll', [0, 2]);
  assert.equal(scroll.state, 'done');
  assert.ok(scroll.heard.some(e => e.startsWith('scroll')), 'the list moved');
});
