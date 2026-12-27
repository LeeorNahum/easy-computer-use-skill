// What the tools once did wrong, each on a window that logs what reached it. None of it may come back.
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
  await sleep(600);
  w.heard();
  const window = (await client.call('list_windows')).structuredContent.windows.find(x => x.title === title).window;
  const call = async (name, args, wait = 350) => {
    const began = performance.now(), result = await client.call(name, args), took = Math.round(performance.now() - began);
    await sleep(wait);
    const heard = w.heard().filter(e => !e.startsWith('visible'));
    t.diagnostic(`${name} ${JSON.stringify(args)} ${took} ms: ${text(result).replaceAll('\n', ' | ').slice(0, 420)} >> ${heard.join(' | ')}`);
    return { text: text(result), data: result.structuredContent, error: result.isError === true, heard };
  };
  const refs = async (query) => [...(await call('find', { window, query })).text.matchAll(/\[(e\d+)\]/g)].map(m => m[1]);
  return { window, call, refs };
}

test('wpf: an old reference, a hidden control, part of a name and a box that writes its own unit', async t => {
  const w = await target(desk, 'wpf', 'Ecu Traps wpf', 200, 150, 'Traps');
  const { window, call, refs } = await ready(t, 'Ecu Traps wpf', w);
  const [first] = await refs('Delete');
  assert.deepEqual((await call('click', { ref: first })).heard.filter(e => e.startsWith('deleted')), ['deleted Invoice 12']);
  const again = await call('click', { ref: first });
  assert.ok(again.error && again.text.startsWith('ELEMENT_STALE'));
  assert.deepEqual(again.heard, [], 'the second invoice is still there');

  const part = await call('click', { window, text: 'Erase' });
  assert.ok(part.error && part.text.includes('Erase all'), 'it names what comes close');
  assert.deepEqual(part.heard, []);
  const shot = await call('screenshot', { window });
  const point = await call('click', { window, at: [shot.data.width - 110, 70] });
  assert.ok(!point.heard.some(e => e.includes('Erase all')), 'what lies under the message is not pressed');

  const size = await call('fill', { window, fields: [{ text: 'Size', value: '15' }] });
  assert.ok(!/nothing was/i.test(size.text) && size.text.includes('15 pt'), 'the answer tells what the box holds');
});

test('classic: menu words, focus, held keys, added text, a blocked window and a slow box', async t => {
  const w = await target(desk, 'fields', 'Ecu Traps fields', 200, 150, 'Traps');
  const { window, call } = await ready(t, 'Ecu Traps fields', w);
  assert.deepEqual((await call('click', { window, menu: ['File', 'Print...'] })).heard.filter(e => e.startsWith('menu')), ['menu P&rint...']);
  assert.deepEqual((await call('click', { window, menu: ['File', 'Print'] })).heard.filter(e => e.startsWith('menu')), ['menu &Print']);

  await call('fill', { window, fields: [{ text: 'First', value: 'Ada' }] });
  await call('press_key', { window, key: 'Tab' });
  assert.deepEqual((await call('press_key', { window, text: 'Lovelace' })).heard.filter(e => /^(First|Last)/.test(e)).at(-1), 'Last Lovelace');
  // The same from a field that did not have the focus before it was filled
  await call('fill', { window, fields: [{ text: 'First', value: 'Grace' }] });
  await call('press_key', { window, key: 'Tab' });
  await call('press_key', { window, text: '!' });
  // Tab selects what the next field holds, so it may be replaced. It must not land in another field.
  const { nodes } = await desk.ask('ui.read', { hwnd: w.hwnd });
  const value = name => nodes.find(n => n.kind === 'textbox' && n.name === name).value;
  assert.deepEqual([value('First'), value('Last').endsWith('!')], ['Grace', true]);

  const added = await call('fill', { window, fields: [{ text: 'Notes', value: 'more', add: true }] });
  assert.equal(added.heard.filter(e => e.startsWith('Notes')).at(-1), 'Notes   indented\nlast line\nmore');

  const area = (await desk.ask('ui.read', { hwnd: w.hwnd })).nodes.find(n => n.name === 'Area').box;
  const place = (await client.call('list_windows')).structuredContent.windows.find(x => x.window === window).place;
  await call('screenshot', { window });
  const at = [Math.round((area[0] + area[2]) / 2) - place[0], Math.round((area[1] + area[3]) / 2) - place[1]];
  for (const [key, held] of [['control', 'Control'], ['alt', 'Alt'], ['shift', 'Shift']]) assert.deepEqual((await call('click', { window, at, held: [key] })).heard.filter(e => e.startsWith('area')), [`area Left held ${held}`]);

  const ask = await call('click', { window, text: 'Ask' });
  const dialog = ask.data.opened[0].window;
  const blocked = await call('click', { window, text: 'Save' });
  assert.ok(blocked.error && blocked.text.startsWith('WINDOW_BLOCKED') && blocked.text.includes(dialog), blocked.text);
  assert.deepEqual(blocked.heard.filter(e => e.startsWith('click Save')), []);
  await call('click', { window: dialog, text: 'OK' });

  const slow = await call('press_key', { ref: (await call('find', { window, query: 'Filter' })).text.match(/\[(e\d+)\]/)[1], text: 'ab' }, 4500);
  assert.ok(!/try again|nothing was/i.test(slow.text), slow.text);
});

test('classic: a shortcut stays a shortcut while the app is busy', async t => {
  const w = await target(desk, 'busy', 'Ecu Traps busy', 200, 150, 'Traps', ['60']);
  const { window, call } = await ready(t, 'Ecu Traps busy', w);
  // A window that was never in front has no part with the focus, and a key sent to the window itself would be lost
  const first = await call('press_key', { window, key: 'Control+S' }, 600);
  assert.ok(first.error || first.heard.includes('key S, Control'), first.text);
  // Something else than it holds, so that it is filled and has the focus from then on
  await call('fill', { window, fields: [{ text: 'Text', value: 'abcd' }] }, 600);
  const typed = [];
  let arrived = 0;
  const TRIES = 6;
  for (let n = 0; n < TRIES; n++) {
    const { heard } = await call('press_key', { window, key: 'Control+S' }, 250);
    typed.push(...heard.filter(e => e.startsWith('Text')));
    arrived += heard.filter(e => e === 'key S, Control').length;
  }
  t.diagnostic(`arrived ${arrived} of ${TRIES}`);
  assert.deepEqual(typed, [], 'no letter was typed');
  assert.equal(arrived, TRIES);
});

test('chromium: keys on a control, an editable area, a password, steps and the rest of a read', async t => {
  const w = await page(desk, { title: 'Ecu Traps page', file: 'traps.html', size: [560, 460] });
  const { window, call, refs } = await ready(t, 'Ecu Traps page', w);
  const [send] = await refs('button "Send"'), [agree] = await refs('checkbox "Agree"'), [plain] = await refs('textbox "Plain"'), [secret] = await refs('textbox "Password"');
  assert.deepEqual((await call('press_key', { ref: send, key: 'Enter' }, 1500)).heard.filter(e => e.startsWith('send')).length, 1);
  const [more] = await refs('button "More"');
  const menu = await call('press_key', { ref: more, key: 'Enter' }, 800);
  const open = await call('read_window', { window });
  t.diagnostic(`a menu opened by a key is ${open.text.includes('Archive') ? 'still open' : 'closed again'} for the next call`);
  assert.ok(menu.heard.includes('menu opened'), menu.text);
  assert.ok(open.text.includes('Archive'), 'a page that closes its menu when it loses the focus still has it open');
  assert.deepEqual((await call('press_key', { ref: agree, key: 'Space' })).heard.filter(e => e.startsWith('agree')), ['agree true']);

  const filled = await call('fill', { window, fields: [{ ref: plain, value: 'Hello there' }] });
  assert.equal(filled.heard.filter(e => e.startsWith('plain')).at(-1), 'plain Hello there', 'the page heard of it');
  const twice = await call('press_key', { ref: plain, text: ' again' });
  assert.equal(twice.heard.filter(e => e.startsWith('plain')).at(-1), 'plain Hello there again', 'the caret stayed at the end');

  const typed = await call('press_key', { ref: secret, text: 'zebra-crossing' });
  assert.ok(!typed.text.includes('zebra-crossing'), typed.text);

  const steps = await call('run_steps', { window, steps: [{ tool: 'fill', fields: [{ text: 'Amount', value: 'abc' }] }, { tool: 'click', text: 'Send' }] });
  assert.ok(!steps.heard.some(e => e.startsWith('send')) && /Not started: click/.test(steps.text), steps.text);

  const cut = await call('read_window', { window, max_chars: 200 });
  const rest = await call('read_window', { more: cut.text.match(/more: (m\d+)/)[1] });
  assert.ok(!rest.error && rest.text.includes('Password'), rest.text);
});
