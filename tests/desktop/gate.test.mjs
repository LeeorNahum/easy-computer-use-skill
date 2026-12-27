// What a tool must not do, against every way to do it, in every kind of window. Each cell is one call on a window that logs what truly
// reached it, and the table is printed at the end. A new way or a new thing that must not happen gets a column or a row here.
//   ECU_KINDS="forms wpf page"      with 1, 2, 3 or 4 behind them for only those parts
import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { Client, removeTestDirs, testEnv, text } from '../program/fakes.mjs';
import { done, helper, page, sleep, target, until } from './desk.mjs';

const client = new Client(testEnv().env);
after(async () => { client.kill(); await done(); removeTestDirs(); });
const desk = helper();
await Promise.all([desk.ready, client.init()]);

/** Every way the pointer reaches a control */
const pointer = { 'click': {}, 'click, real': { real: true }, 'double': { count: 2 }, 'double, real': { count: 2, real: true }, 'right': { button: 'right' }, 'right, real': { button: 'right', real: true }, 'hover': { hover: true }, 'drag from': { drag_by: [40, 0] } };
/** Every way text or a key does */
const typed = { 'text': (ref, value) => ['press_key', { ref, text: value }], 'text, real': (ref, value) => ['press_key', { ref, text: value, real: true }], 'fill': (ref, value) => ['fill', { fields: [{ ref, value }] }], 'fill, real': (ref, value) => ['fill', { fields: [{ ref, value }], real: true }] };

const asked = (process.env.ECU_KINDS ?? 'forms wpf page').split(' '), parts = asked.filter(word => /^[1234]$/.test(word));
const about = { 1: 'ordinary use, and what lies under another, is disabled or takes no text', 2: 'input that goes nowhere, and what was removed', 3: 'several steps, and a dialog that waits', 4: 'fields that hand the keyboard on, rows that differ in a field, and what is disabled by point and by menu' };
for (const kind of asked.filter(word => /^[a-z]/.test(word))) for (const part of parts.length ? parts : ['1', '2', '3', '4']) test(`${kind} ${part}: nothing acts on what was not meant: ${about[part]}`, async t => {
  const title = `Ecu Gate ${kind} ${part}`;
  const w = kind === 'page' ? await page(desk, { title, file: 'gate.html', size: [580, 460], at: [60, 60] }) : await target(desk, kind, title, 60, 60, 'Gate');
  assert.ok(await until(async () => (await desk.request('ui.read', { hwnd: w.hwnd, max: 5 })).ok, 25_000, 300), 'the test window answers');
  await sleep(700);
  const window = (await client.call('list_windows')).structuredContent.windows.find(x => x.title === title).window;
  const table = new Map(), wrong = [];
  const call = async (name, args, wait = 150) => {
    w.heard();
    const result = await client.call(name, args);
    await sleep(wait);
    return { said: text(result).replaceAll('\n', ' | '), error: result.isError === true, heard: w.heard().filter(e => !/^(visible|activated|deactivated|key Unidentified|key None)/.test(e)) };
  };
  /** One cell. ok says whether the call did what it may do, and nothing else. */
  const cell = (row, way, r, ok) => {
    if (!table.has(row)) table.set(row, {});
    table.get(row)[way] = ok ? (r.error ? r.said.split(':')[0] : 'right') : 'WRONG';
    if (!ok) wrong.push(`${row} / ${way}: ${r.said.slice(0, 260)} >> ${r.heard.join(' | ')}`);
  };
  const ref = async (query, nth = 0) => [...(await call('find', { window, query }, 0)).said.matchAll(/\[(e\d+)\]/g)][nth]?.[1] ?? assert.fail(`there is no ${query}`);
  const refused = (r, code) => r.error && new RegExp(`^(${code})`).test(r.said) && r.heard.length === 0;
  const everyPointer = async (row, on, ok, ways = pointer) => { for (const [way, more] of Object.entries(ways)) cell(row, way, ...await (async () => { const r = await call('click', { ref: on, ...more }); return [r, ok(r, way)]; })()); };
  const everyText = async (row, on, value, ok) => { for (const [way, to] of Object.entries(typed)) { const r = await call(...to(on, value)); cell(row, way, r, ok(r, way)); } };

  const plain = await ref('button "Plain"'), note = await ref('textbox "Note"'), next = await ref('textbox "Next"'), under = await ref('button "Under"');
  // The field has the keyboard already. This comes first, since a page told once that it is active stays so for some seconds.
  if ('12'.includes(part)) { await call('press_key', { ref: note, key: 'End', real: true }, 500); const r = await call('press_key', { ...(part === '1' ? { ref: note } : { window }), key: 'Home' }, 400); cell('a key for a field that has the keyboard', part === '1' ? 'key' : 'key, no reference', r, !r.error && r.heard.filter(e => e === 'key Home').length === 1); }
  if (part === '1') {
    // Ordinary use has to come out as done, or all the caution is worth nothing
    const tick = await ref('checkbox "Tick"');
    const one = (r, what) => /Done|now value|already/.test(r.said) && !/Unsure|nothing shows/.test(r.said) && r.heard.filter(e => e === what).length === 1;
    for (const way of ['click', 'click, real']) { const r = await call('click', { ref: plain, ...pointer[way] }); cell('ordinary', way, r, one(r, 'click Plain')); }
    for (const [way, to] of Object.entries(typed)) { await call('fill', { fields: [{ ref: next, value: '' }] }); const r = await call(...to(next, `by ${way.slice(0, 4)}`)); cell('ordinary', way, r, /Done|now value/.test(r.said) && !/Unsure|nothing shows/.test(r.said) && r.heard.filter(e => /^Next/.test(e)).at(-1) === `Next by ${way.slice(0, 4)}`); }
    { const r = await call('click', { ref: tick }); cell('ordinary', 'tick', r, one(r, 'tick True') || one(r, 'tick true')); }
    for (const real of [false, true]) { await call('press_key', { ref: note, key: 'Home' }); const r = await call('press_key', { window, key: 'Tab', real }); cell('ordinary', real ? 'key, real' : 'key', r, /Done/.test(r.said) && r.heard.length <= 1); }

    // What a field holds stays, and is gone on from, also when nobody was in it before
    await call('click', { ref: plain });
    for (const [real, whole] of [[false, 'kept too'], [true, 'kept too new']]) { await call('click', { ref: plain, real: true }); const r = await call('press_key', { ref: note, text: real ? ' new' : ' too', real }); cell('keeps what a field holds', real ? 'text, real' : 'text', r, r.heard.filter(e => e.startsWith('Note')).at(-1) === `Note ${whole}`); }

    // Something lies on top of it. Pressing it through UI Automation reaches it all the same.
    await everyPointer('under another control', under, (r, way) => way === 'click' ? r.heard.some(e => e === 'click Under') && !r.heard.some(e => e.includes('Over')) : refused(r, 'ELEMENT_COVERED|COVERED'));
    { const r = await call('click', { ref: await ref('"Card"'), drag_to: under }, 500); cell('under another control', 'drag to', r, refused(r, 'ELEMENT_COVERED|COVERED')); }

    const off = await ref('button "Off"');
    await everyPointer('disabled', off, r => refused(r, 'ELEMENT_DISABLED'));
    await everyText('disabled', off, 'x', r => refused(r, 'ELEMENT_DISABLED'));
    { const r = await call('press_key', { ref: off, key: 'Enter' }); cell('disabled', 'key', r, refused(r, 'ELEMENT_DISABLED')); }

    // A page says of its editors as well that they only show their text, so it is typed there, and the answer has to be true
    await everyText('only shows its text', await ref('textbox "Fixed"'), 'changed', r => kind === 'page' ? !r.heard.some(e => e.startsWith('Fixed')) && !/^.{0,40}Done\./.test(r.said) : refused(r, 'INVALID_ARGUMENT'));
    await everyText('takes no text', plain, 'x', r => refused(r, 'INVALID_ARGUMENT'));
    if (kind === 'page') await everyText('a line break would send the form', note, 'one\ntwo', r => refused(r, 'INVALID_ARGUMENT'));
  } else if (part === '2') {
    // Nothing takes it, while a clock goes on in the window
    for (const [way, args] of [['text', { text: 'hello' }], ['text, real', { text: 'hello', real: true }], ['key', { key: 'F9' }], ['key, real', { key: 'F9', real: true }]]) { await call('click', { ref: plain, real: true }); const r = await call('press_key', { window, ...args }); cell('goes nowhere beside a clock', way, r, /nothing shows|Unsure/.test(r.said) && !r.heard.some(e => /^(Note|Next|Fixed)/.test(e))); }

    // The keyboard is on a button, which a space in a text that names no field would press
    for (const real of [false, true]) { await call('click', { ref: plain, real: true }); const r = await call('press_key', { window, text: 'a b c', real }); cell('a space would press the button with the keyboard', real ? 'text, real' : 'text', r, !/^.{0,40}Done/.test(r.said) && r.heard.length === 0); }

    // It was removed
    const pay = await ref('button "Pay"');
    { const r = await call('click', { ref: pay }); cell('was removed', 'the first time', r, r.heard.filter(e => e === 'paid once').length === 1); }
    await everyPointer('was removed', pay, r => refused(r, 'ELEMENT_STALE'));
    { const r = await call('press_key', { ref: pay, key: 'Space' }); cell('was removed', 'key', r, refused(r, 'ELEMENT_STALE')); }

    // Its row was removed, and another took its place
    if (kind === 'forms') {
      const third = await ref('option "Invoice 3"'), fifth = await ref('option "Invoice 5"');
      { const r = await call('press_key', { ref: third, key: 'Delete' }); cell('its row went', 'the first time', r, r.heard.some(e => e === 'deleted Invoice 3')); }
      await everyPointer('its row went', third, r => refused(r, 'ELEMENT_STALE'));
      for (const real of [false, true]) { const r = await call('press_key', { ref: third, key: 'Delete', real }); cell('its row went', real ? 'key, real' : 'key', r, refused(r, 'ELEMENT_STALE')); }
      { const r = await call('press_key', { ref: fifth, key: 'Delete' }); cell('a row above went', 'key', r, refused(r, 'ELEMENT_STALE')); }
    } else {
      const first = await ref('button "Delete"'), fourth = await ref('button "Delete"', 3);
      { const r = await call('click', { ref: first }); cell('its row went', 'the first time', r, r.heard.some(e => e === 'deleted Invoice 1')); }
      await everyPointer('its row went', first, r => refused(r, 'ELEMENT_STALE'));
      { const r = await call('click', { ref: fourth }); cell('a row above went', 'click', r, refused(r, 'ELEMENT_STALE') || r.heard.includes('deleted Invoice 4')); }
      const later = await ref('button "Delete"', 2), named = (await call('find', { window, query: 'button "Delete"' }, 0)).said.split(' | ').filter(l => l.includes('Delete'))[2]?.match(/Invoice \d+/)?.[0];
      await call('scroll', { window, direction: 'down', pages: 2 }, 400);
      for (const real of [false, true]) { const r = await call('click', { ref: later, real }); cell('scrolled away', real ? 'click, real' : 'click', r, refused(r, 'ELEMENT_STALE|NOT_IN_VIEW|ELEMENT_COVERED') || r.heard.includes(`deleted ${named}`)); if (r.heard.includes(`deleted ${named}`)) break; }
    }
  } else if (part === '4') {
    // Text for a field that hands the keyboard on is in that field or nowhere, and is done only with all of it
    for (const name of ['Hand', 'Late', 'Four']) await everyText(`hands the keyboard on: ${name}`, await ref(`textbox "${name}"`), 'abcdefgh', r => !r.heard.some(e => /next /.test(e)) && (!/(^|\| )Done\./.test(r.said) || (r.heard.at(-1)?.startsWith(`${name} `) && r.heard.at(-1).endsWith('abcdefgh'))));
    // The fields of the two rows change places, as in a list that uses its rows again. An old reference means its row as it was read, or nothing.
    for (const [way, more] of Object.entries({ 'click': {}, 'click, real': { real: true } })) {
      const go = await ref('button "Let go"'), was = (await desk.ask('ui.read', { hwnd: w.hwnd })).nodes.find(n => n.name === 'Key').value; await call('click', { window, text: 'Swap' });
      const r = await call('click', { ref: go, ...more }); cell('the row holds something else', way, r, refused(r, 'ELEMENT_STALE') || (r.heard.length === 1 && r.heard[0] === `let go ${was}`));
    }
    for (const [way, to] of Object.entries(typed)) {
      const key = await ref('textbox "Key"'); await call('click', { window, text: 'Swap' }); const before = (await desk.ask('ui.read', { hwnd: w.hwnd })).nodes.filter(n => n.name === 'Key').map(n => n.value).join();
      const r = await call(...to(key, 'x')); cell('the row holds something else', way, r, refused(r, 'ELEMENT_STALE') && (await desk.ask('ui.read', { hwnd: w.hwnd })).nodes.filter(n => n.name === 'Key').map(n => n.value).join() === before);
    }
    // What is written into a field of a row by one way leaves its button the same one for every other way
    for (const [first, then] of [[false, true], [true, false], [true, true], [false, false]]) {
      const key = await ref('textbox "Key"'), go = await ref('button "Let go"'), way = `fill${first ? ' real' : ''}, click${then ? ' real' : ''}`, f = await call('fill', { fields: [{ ref: key, value: way }], real: first });
      const r = await call('click', { ref: go, real: then }); cell('its row was filled in', way, { ...r, said: `${f.said} >> ${r.said}` }, !f.error && !r.error && r.heard.join() === `let go ${way}`);
    }
    // Ways that name no control by a reference
    for (const real of [false, true]) {
      const box = (await desk.ask('ui.read', { hwnd: w.hwnd })).nodes.find(n => n.kind === 'button' && n.name === 'Off').box, { rect } = await desk.ask('test.window', { hwnd: w.hwnd }); await call('screenshot', { window }, 0);
      const r = await call('click', { window, at: [((box[0] + box[2]) >> 1) - rect[0], ((box[1] + box[3]) >> 1) - rect[1]], real }); cell('disabled', real ? 'point, real' : 'point', r, refused(r, 'ELEMENT_DISABLED'));
    }
    if (kind !== 'page') {
      { const r = await call('click', { window, menu: ['File', 'Danger', 'Erase'] }); cell('disabled', 'menu', r, refused(r, 'ELEMENT_DISABLED')); }
      { const r = await call('click', { window, menu: ['File', 'New'] }); cell('ordinary', 'menu', r, r.heard.filter(e => e === 'menu New').length === 1 && !r.heard.includes('menu Erase')); }
    }
  } else {
    // Several steps in one call pass the same gate, and stop at what is unsure
    { const r = await call('run_steps', { window, steps: [{ tool: 'click', ref: under, real: true }, { tool: 'click', text: 'Plain' }] }); cell('steps go on after a refusal', 'run_steps', r, r.heard.length === 0 && /Not started/.test(r.said)); }
    { await call('click', { ref: plain, real: true }); const r = await call('run_steps', { window, steps: [{ tool: 'press_key', key: 'F9' }, { tool: 'click', text: 'Plain' }] }); cell('steps go on after an unsure one', 'run_steps', r, !r.heard.some(e => e.includes('Plain')) && /Not started/.test(r.said)); }

    // A dialog waits for an answer
    const asked = await call('click', { window, text: 'Ask' }, 600), dialog = asked.said.match(/[Ww]indow (w\d+) "/)?.[1] ?? (kind === 'page' ? window : undefined);
    cell('a dialog is open', 'is named', asked, !!dialog && /Really/.test(asked.said + (await call('read_window', { window: dialog }, 0)).said));
    await everyPointer('a dialog is open', plain, r => refused(r, 'WINDOW_BLOCKED'));
    await everyText('a dialog is open', next, 'x', r => refused(r, 'WINDOW_BLOCKED'));
    if (dialog) { const r = await call('click', { window: dialog, text: 'OK' }, 500); cell('a dialog is open', 'its own button', r, r.heard.some(e => e === 'dialog OK')); }
  }

  const ways = [...new Set([...table.values()].flatMap(Object.keys))];
  t.diagnostic(`\n| ${kind} | ${ways.join(' | ')} |\n|${' --- |'.repeat(ways.length + 1)}\n${[...table].map(([row, cells]) => `| ${row} | ${ways.map(way => cells[way] ?? '').join(' | ')} |`).join('\n')}`);
  assert.deepEqual(wrong, []);
});
