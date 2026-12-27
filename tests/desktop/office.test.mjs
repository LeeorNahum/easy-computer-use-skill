// What a person's own clicks and typing bring about besides the obvious: the focus moves, the app hears of it, and nothing else is pressed.
// Each test holds a fault that an answer once hid behind "Done".
import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { Client, removeTestDirs, testEnv, text } from '../program/fakes.mjs';
import { done, helper, page, sleep, target, until } from './desk.mjs';

const client = new Client(testEnv().env);
after(async () => { client.kill(); await done(); removeTestDirs(); });
const desk = helper();
await Promise.all([desk.ready, client.init()]);

async function ready(t, title, w) {
  assert.ok(await until(async () => (await desk.request('ui.read', { hwnd: w.hwnd, max: 5 })).ok, 25_000, 300), 'the test window answers');
  await sleep(700);
  w.heard();
  const window = (await client.call('list_windows')).structuredContent.windows.find(x => x.title === title).window;
  const call = async (name, args, wait = 400) => {
    const result = await client.call(name, args);
    await sleep(wait);
    const heard = w.heard().filter(e => !/^(visible|activated|deactivated)/.test(e));
    t.diagnostic(`${name} ${JSON.stringify(args)}: ${text(result).replaceAll('\n', ' | ').slice(0, 320)} >> ${heard.join(' | ')}`);
    return { text: text(result), error: result.isError === true, heard };
  };
  const ref = async (query, nth = 0) => [...text(await client.call('find', { window, query })).matchAll(/\[(e\d+)\]/g)][nth]?.[1] ?? assert.fail(`no ${query}`);
  const fill = (name, value, more = {}) => call('fill', { window, fields: [{ text: name, value, ...more }] });
  return { window, call, ref, fill };
}

test('wpf: a saved field, rows, labels, a code and what lies on top', async t => {
  const w = await target(desk, 'wpf', 'Ecu Office wpf', 60, 60, 'Office');
  const { window, call, ref, fill } = await ready(t, 'Ecu Office wpf', w);
  await fill('Street', 'Elm 5');
  assert.ok((await call('click', { window, text: 'Save' })).heard.includes('saved street Elm 5'), 'the app saves what was filled in');
  assert.ok((await fill('Width', '10')).heard.includes('first box 10'), 'a field by its own label');
  assert.ok(!(await fill('Verification code', '493027')).text.includes('493027'), 'a code stays out of the answer');
  await call('click', { window, text: 'Alpha' });
  assert.ok((await call('press_key', { ref: await ref('option "Beta"'), key: 'Delete' })).heard.includes('delete Beta'), 'the key acts on the row it was sent to');
  // Several times without a pause, since a row refuses the keyboard only now and then
  const street = await ref('textbox "Street"');
  for (const row of ['Gamma', 'Alpha', 'Gamma', 'Alpha', 'Gamma']) {
    await call('press_key', { ref: street, key: 'Home' }, 0);
    await call('click', { window, text: row }, 0);
    assert.ok((await call('press_key', { window, key: 'Delete' })).heard.includes(`delete ${row}`), 'a key after a click goes to the row that was clicked');
  }
  const over = await call('click', { ref: await ref('button "Archive"'), count: 2 });
  assert.ok(over.error && over.text.startsWith('ELEMENT_COVERED') && over.text.includes('Erase all'));
  assert.deepEqual(over.heard, []);
});

test('wpf: a dialog of a minimized window stays, and the window behind it takes nothing', async t => {
  const w = await target(desk, 'wpf', 'Ecu Office small', 60, 60, 'Office');
  const { window, call, ref } = await ready(t, 'Ecu Office small', w);
  const ask = await ref('button "Ask"'), save = await ref('button "Save"');
  await call('manage_window', { window, action: 'minimize' }, 600);
  const asked = await call('click', { ref: ask, real: true }, 800);
  const dialog = asked.text.match(/[Ww]indow (w\d+) "/)?.[1];
  assert.ok(dialog && /stays open now/.test(asked.text), asked.text);
  const behind = await call('click', { ref: save });
  assert.ok(behind.error && behind.text.startsWith('WINDOW_BLOCKED'), behind.text);
  assert.deepEqual(behind.heard, []);
  assert.ok((await call('click', { window: dialog, text: 'OK' }, 800)).heard.includes('dialog OK'), 'and its button is pressed');
});

test('classic: a drop-down list, several rows, a list with columns and a box that only shows its text', async t => {
  const w = await target(desk, 'classic', 'Ecu Office classic', 60, 60, 'Office');
  const { window, call, ref, fill } = await ready(t, 'Ecu Office classic', w);
  for (const color of ['Pink', 'Cyan', 'Pink']) assert.ok((await fill('Color', color)).heard.includes(`color ${color}`), `the app hears of ${color}`);
  await fill('Red', true);
  assert.ok((await fill('Blue', true)).heard.includes('tags Red+Blue'), 'both rows are chosen');
  await call('press_key', { ref: await ref('list "Files"'), key: 'Down' });
  await call('click', { window, text: 'Mail two' });
  assert.ok((await call('press_key', { window, key: 'Delete' })).heard.includes('delete mail Mail two'));
  const shown = await call('press_key', { ref: await ref('textbox "Record"'), text: 'typed' });
  assert.ok(shown.error && !shown.heard.some(e => e.startsWith('Record')), shown.text);
  assert.ok((await fill('Save', 'hello')).error, 'a button takes no text');
});

test('page: rows that differ by a time, a form of one line, a field under a button and a row clicked twice', async t => {
  const w = await page(desk, { title: 'Ecu Office page', file: 'office.html', size: [560, 460], at: [60, 60] });
  const { window, call, ref, fill } = await ready(t, 'Ecu Office page', w);
  const first = await ref('button "Delete"');
  assert.deepEqual((await call('click', { ref: first })).heard, ['deleted 7:00 AM']);
  const again = await call('click', { ref: first });
  assert.ok(again.error && again.text.startsWith('ELEMENT_STALE'));
  assert.deepEqual(again.heard, [], 'the next row is still there');
  const lines = await call('press_key', { ref: await ref('textbox "Search"'), text: 'one\ntwo' });
  assert.ok(lines.error, lines.text);
  assert.deepEqual(lines.heard, [], 'the form was not sent');
  assert.deepEqual((await fill('Under', 'x')).heard, ['under x'], 'the button over the field was not pressed');
  assert.ok(!(await fill('Security code', '4711')).text.includes('4711'));
  assert.equal((await call('press_key', { ref: await ref('textbox "City"'), text: 'Rome' })).error, false);
  assert.match((await call('find', { window, query: 'textbox "City"' })).text, /value "Rome"/, 'text sent to a field by its reference arrives');
  assert.ok((await call('click', { window, text: 'Beta' })).heard.includes('selected Beta'));
  assert.ok((await call('click', { window, text: 'Beta' })).heard.includes('selected Beta'), 'a click on a chosen row is a click');
  assert.ok((await fill('Tone', 'High')).heard.includes('tone High'));
  const chat = await fill('Chat', 'hello');
  assert.ok(chat.heard.at(-1) !== 'chat hello' && /Part of the text was sent/.test(chat.text) && !/disabled/.test(chat.text), 'a page that draws the field anew loses the rest of the text, and the answer says so');
});

test('classic: what changes in a document inside its frame is told', async t => {
  const w = await target(desk, 'frame', 'Ecu Office frame', 60, 60, 'Office');
  const { window, call } = await ready(t, 'Ecu Office frame', w);
  const added = await call('click', { window, text: 'Add page' });
  assert.ok(added.heard.includes('click Add page') && /Pages 2/.test(added.text), added.text);
});

test('classic: dates and times are read and filled in', async t => {
  const w = await target(desk, 'dates', 'Ecu Office dates', 60, 60, 'Office');
  const { window, call, fill } = await ready(t, 'Ecu Office dates', w);
  const read = await call('read_window', { window });
  assert.match(read.text, /textbox "Deliver on" \(value "[^"]*2026/, 'a date field is there with its date');
  assert.equal((await fill('Deliver on', '2027-08-21')).heard.at(-1), 'Deliver on 2027-08-21 09:30:00');
  assert.equal((await fill('Pay on', '2027-11-03')).heard.at(-1), 'Pay on 2027-11-03 09:30:00');
  const time = await fill('Time', '14:05');
  assert.equal(time.heard.at(-1), 'Time 2026-12-01 14:05:00');
  assert.match(time.text, /^Done/);
  const wrong = await fill('Deliver on', 'tomorrow');
  assert.ok(wrong.error && wrong.text.startsWith('INVALID_ARGUMENT') && /2026-12-31/.test(wrong.text), 'it says how to write one');
  assert.deepEqual(wrong.heard, []);
});
