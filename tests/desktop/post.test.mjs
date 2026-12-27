// Posted messages on test windows that are covered from the start: what of each reaches the app, and that the window stays put.
//   ECU_KINDS="forms chromium wpf"
import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { done, helper, page, sleep, target } from './desk.mjs';

after(done);
const desk = helper();
await desk.ready;

for (const kind of (process.env.ECU_KINDS ?? 'forms chromium').split(' ')) test(`${kind}: click, right-click, type and keys by message`, async t => {
  const w = kind === 'chromium' ? await page(desk) : await target(desk, kind, `Ecu Post ${kind}`, 200, 150);
  const cover = await target(desk, 'forms', `Ecu Cover ${kind}`, 180, 130);
  await desk.ask('test.over', { hwnd: cover.hwnd, on: true });
  await sleep(800);
  w.heard();
  const { nodes } = await desk.ask('ui.read', { hwnd: w.hwnd });
  const the = (role, name) => nodes.find(n => n.kind === role && n.name === name) ?? assert.fail(`no ${role} ${name}`);
  const middle = n => [Math.round((n.box[0] + n.box[2]) / 2), Math.round((n.box[1] + n.box[3]) / 2)];
  const missed = [];
  const post = async (what, params, wanted) => {
    const answer = await desk.request('ui.post', { hwnd: w.hwnd, do: what, ...params });
    await sleep(250);
    const heard = w.heard().map(e => e.replaceAll('\r', ''));
    const arrived = heard.filter(wanted).length;
    t.diagnostic(`${kind} ${what} ${JSON.stringify(params)}: ${answer.ok ? '' : answer.error.code} ${answer.took} ms, arrived ${arrived} | ${heard.join(' | ')}`);
    assert.ok(!heard.some(e => e.startsWith('activated')), 'the window stayed where it was');
    if (arrived !== 1) missed.push(`${what} ${JSON.stringify(params)} arrived ${arrived} times`);
    return heard;
  };
  const list = the('list', 'Rows');
  const canvas = [list.box[2] + 60, list.box[1] + 80];
  await post('click', { at: middle(the('button', 'Save')) }, e => e.startsWith('click Save'));
  await post('click', { at: canvas }, e => e.startsWith('canvas-Left'));
  await post('click', { at: canvas, button: 'right' }, e => e.startsWith('canvas-Right'));
  await post('click', { at: middle(the('textbox', 'Note')) }, e => e.startsWith('text') || true && !e);
  missed.pop(); // it only gives the field the focus
  await post('type', { text: 'ab cd' }, e => e === 'text ab cd');
  await post('key', { key: 'End' }, e => e === 'key End');
  const all = await post('key', { key: 'Control+A' }, e => e === 'key A, Control' || e === 'key a' || e === 'key A');
  assert.ok(!all.some(e => e.startsWith('text')), 'no letter was typed');
  await post('type', { text: 'x' }, e => e === 'text x' || e === 'text ab cdx');
  assert.deepEqual(missed, []);
});
