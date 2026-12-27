// The table of equal effect: what an app hears and holds after a person's real click or typing, against what it hears and holds after each way
// this program has. A cell is right when both are the same: the same events of the control, and the same values held by the app, right after and
// once the control was left. A control or a way that is missing here gets a line in `cases`.
//   ECU_KINDS="forms wpf page"    with "part=2/3" behind them for the second of three parts, "only=Tick,Grid_tick" for some controls, "front" for a window in front,
//                                  "real" also for our ways with the real mouse and keyboard, "minimized" to have our ways find the window minimized
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { Client, removeTestDirs, testEnv, text } from '../program/fakes.mjs';
import { built, clickAt, done, ends, folder, helper, sleep, target, typeIn, until } from './desk.mjs';

const client = new Client(testEnv().env), desk = helper(), front = helper('front');
after(async () => { client.kill(); await done(); removeTestDirs(); });
await Promise.all([desk.ready, front.ready, client.init()]);
const asked = (process.env.ECU_KINDS ?? 'forms wpf page').split(' '), option = (name) => asked.find((word) => word.startsWith(`${name}=`))?.slice(name.length + 1);
const [nth, of] = (option('part') ?? '1/1').split('/').map(Number), only = option('only')?.split(','), inFront = asked.includes('front'), minimized = asked.includes('minimized');

/** Opens the window with the controls. `order` resets it or asks what it holds, `heard` gives the events since the last time. */
async function open(kind, title) {
  const got = []; let wake = null, close; const take = (line) => { const m = JSON.parse(line); got.push(m); wake?.(m); };
  let child, send;
  if (kind === 'page') {
    const html = readFileSync(join(import.meta.dirname, 'target', 'equal.html'), 'utf8').replace('TITLE', title), waiting = [], orders = [];
    const server = createServer((q, r) => {
      if (q.url === '/order') return orders.length ? r.end(orders.shift()) : waiting.push(r);
      if (q.url !== '/log') { r.setHeader('content-type', 'text/html'); return r.end(/^\/(\?|$)/.test(q.url) ? html : ''); }
      let body = ''; q.on('data', (c) => { body += c; }).on('end', () => { r.end(); take(body); });
    });
    await new Promise((r) => server.listen(0, '127.0.0.1', r));
    child = spawn('C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', [`--user-data-dir=${join(folder, 'edge-equal')}`, '--no-first-run', '--no-default-browser-check', '--disable-sync', '--disable-background-mode', '--disable-features=msEdgeStartupBoost', '--window-position=770,60', '--window-size=1090,760', `--app=http://127.0.0.1:${server.address().port}/`], { stdio: 'ignore' });
    send = (order) => { const r = waiting.shift(); if (r) r.end(order); else orders.push(order); };
    close = async () => { await new Promise((r) => spawn('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true }).on('exit', r)); server.close(); server.closeAllConnections(); };
  } else {
    child = spawn(built('Equal'), [kind, title, '770', '60'], { stdio: ['pipe', 'pipe', 'inherit'] }); let rest = '';
    child.stdout.setEncoding('utf8').on('data', (d) => { rest += d; const lines = rest.split('\n'); rest = lines.pop(); for (const line of lines) if (line.trim()) take(line); });
    send = (order) => child.stdin.write(`${order}\n`); close = () => child.kill();
  }
  ends.push(close);
  assert.ok(await until(() => got.some((m) => m.ready), 25_000, 100), 'the test window is ready');
  const win = await until(async () => (await desk.ask('test.find', { title })).find((w) => w.pid === child.pid), 20_000, 150);
  const order = (what) => new Promise((done, no) => { const late = setTimeout(() => no(new Error(`the window did not answer to ${what}`)), 8000); wake = (m) => { if (what === 'state' ? m.state : m.did === what) { clearTimeout(late); wake = null; done(m.state); } }; send(what); });
  let from = 0; const heard = () => { const fresh = got.slice(from).filter((m) => m.heard); from = got.length; return fresh.map((m) => `${m.control}: ${m.heard}`); };
  return { ...win, order, heard };
}

// ---------- the cases ----------

/** What a person does: a click in the middle of something, letters and digits, or for what opens a window of its own, our real mouse */
const at = (on, side) => ({ at: on, side }), type = (letters) => ({ type: letters }), real = (tool, args) => ({ real: [tool, args] });
/** One call of ours. `on` in it is found first, right before. */
const call = (tool, args) => ({ call: [tool, args] });
const click = (on, more = {}) => call('click', { on, ...more }), fill = (on, value, more = {}) => call('fill', { on, value, ...more }), key = (on, k) => call('press_key', { on, key: k }), words = (on, t) => call('press_key', { on, text: t });
/** Each event once, with how often it came. What is typed changes a field with every letter and what is set only once, so there the number says nothing. */
const counted = (events, typed) => [...new Set(events)].sort().map((e) => { const n = events.filter((other) => other === e).length; return n > 1 && !typed ? `${e}, ${n} times` : e; });
/** Whatever is turned on by a click */
const press = (name, on, more = {}) => ({ name, person: [at(on)], ways: { click: [click(on)], point: [call('click', { point: on })], 'click, real': [click(on, { real: true })], ...more } });
const tick = (name, on = `checkbox "${name}"`, more = {}) => press(name, on, { fill: [fill(on, true)], space: [key(on, 'Space')], ...more });
const twice = (name, on) => ({ name: `${name} twice`, person: [at(on), at(on)], ways: { click: [click(on), click(on)], fill: [fill(on, true), fill(on, false)] } });
const field = (name, value, on = `textbox "${name}"`, more = {}) => ({ name, person: [at(on), type(value)], ways: { fill: [fill(on, value)], text: [words(on, value)], 'fill, real': [fill(on, value, { real: true })], 'text, real': [call('press_key', { on, text: value, real: true })], ...more } });
const many = (name, a, b) => ({ name, person: [at(a), at(b)], ways: { click: [click(a), click(b)], 'click, real': [click(a, { real: true }), click(b, { real: true })], point: [call('click', { point: a }), call('click', { point: b })] } });
const choose = (name, box, item, value) => ({ name, person: [at(box), at(item, 'open list')], ways: { fill: [fill(box, value)], 'click, click': [click(box), click(item)] } });
/** A difference that is known, with its reason, by the way it shows in. It is told in the table and does not fail it. */
const known = (one, some) => ({ ...one, known: some });
const cases = {
  forms: [
    tick('Tick'), tick('Tick native'), tick('Tick three'), tick('Toggle'), twice('Tick', 'checkbox "Tick"'), ...(minimized ? [] : ['Single', 'Extended'].map((name) => ({ name: `${name} double`, person: null, wants: ['choice changed', 'click', 'double click'].map((heard) => `${name}: ${heard}`).join('|'), ways: { click: [call('click', { on: `option "${name[0]}3"`, count: 2 })] } }))), press('Drawn', 'radio "Drawn two"', { fill: [fill('radio "Drawn two"', true)] }), press('Native', 'radio "Native two"', { fill: [fill('radio "Native two"', true)] }), press('Older two', 'radio "Older two"', { fill: [fill('radio "Older two"', true)] }), press('Older app chooses', 'radio "Older app chooses"'), press('Older tick', 'checkbox "Older tick"', { fill: [fill('checkbox "Older tick"', true)] }), press('Older three', 'checkbox "Older three"'), press('Older press', 'button "Older press"'),
    press('Press', 'button "Press"', { space: [key('button "Press"', 'Space')] }), press('Press native', 'button "Press native"'), press('More info', 'link "More info"'),
    known(press('Single', 'option "S2"', { fill: [fill('list "Single"', 'S2')] }), minimized ? { click: 'in a minimized window the row is chosen and the app hears of the choice, without a click', fill: 'as click' } : {}), many('Many', 'option "M1"', 'option "M3"'), known(many('Extended', 'option "E1"', 'option "E3"'), minimized ? { click: 'as Single' } : {}), press('Options', 'checkbox "O2"', { fill: [fill('checkbox "O2"', true)] }),
    choose('Size', 'combobox "Size"', 'option "Medium"', 'Medium'), { name: 'Font', person: [at('combobox "Font"', 'left'), type('courier')], ways: { fill: [fill('combobox "Font"', 'courier')], 'fill, real': [fill('combobox "Font"', 'courier', { real: true })] } }, { name: 'Font, new', person: [at('combobox "Font"', 'left'), type('zebra')], ways: { fill: [fill('combobox "Font"', 'zebra')] } },
    field('Name', 'anna 7'), field('Note', 'two words'), field('Rich', 'two words', 'document "Rich"'), { name: 'Phone', person: [at('textbox "Phone"', 'edge'), type('5551234')], ways: { fill: [fill('textbox "Phone"', '5551234')], 'keys, text': [key('textbox "Phone"', 'Home'), words('textbox "Phone"', '5551234')], 'fill, real': [fill('textbox "Phone"', '5551234', { real: true })] } }, field('Digits', '12a4'), { name: 'Count', person: [at('textbox "Count"', 'text'), type('77')], ways: { fill: [fill('textbox "Count"', '77')], 'fill, real': [fill('textbox "Count"', '77', { real: true })] } },
    { name: 'Day', person: [at('textbox "Day"', 'first'), type('12')], ways: { fill: [fill('textbox "Day"', '2026-12-06')] }, holds: 'Day' }, { name: 'Volume', person: [at('slider "Volume"', 'track')], ways: { fill: [fill('slider "Volume"', 10)] }, events: true },
    press('Tabs', 'tab "Advanced"', { fill: [fill('tablist "Tabs"', 'Advanced')] }), press('Tree', 'treeitem "Tools"'), press('Boxes', 'checkbox "South"'), { name: 'Long', person: null, wants: minimized ? 'Long: choice changed' : 'Long: choice changed|Long: click', ways: { click: [click('option "Row 25"')], 'scroll, click': [call('scroll', { on: 'option "Row 25"' }), click('option "Row 25"')] } }, press('Files', 'option "F2"'), { name: 'Files tick', person: [at('option "F2"', 'box')], ways: { fill: [fill('option "F2"', true)] } },
    known({ name: 'Grid text', person: [at('row "Price Row 0"'), type('12')], ways: { 'click, text': [click('row "Price Row 0"'), call('press_key', { text: '12' })], fill: [fill('row "Price Row 0"', '12')] } }, { fill: 'a cell of such a table takes no value at once, and the refusal says so', 'click, text': 'it takes typed text from the real keyboard only, and the answer says that nothing shows' }), { ...press('Grid tick', 'row "Paid Row 0"', { fill: [fill('row "Paid Row 0"', true)] }), leaves: true },
    { name: 'Refresh', person: [real('click', { menu: ['View', 'Refresh'], real: true })], ways: { menu: [call('click', { menu: ['View', 'Refresh'] })] }, wants: 'Refresh: click' }, { name: 'Wrap', person: null, wants: 'Wrap: click|Wrap: checked changed', ways: { menu: [call('click', { menu: ['View', 'Wrap'] })] } },
    press('Split', 'button "Split"'), press('Bold', 'button "Bold"'),
  ],
  wpf: [
    tick('Tick'), tick('Tick command'), tick('Tick three'), tick('Toggle', 'button "Toggle"'), tick('Toggle command', 'button "Toggle command"'), twice('Tick', 'checkbox "Tick"'), press('Drawn', 'radio "Drawn two"', { fill: [fill('radio "Drawn two"', true)] }), press('Pay', 'radio "Pay two"', { fill: [fill('radio "Pay two"', true)] }),
    press('Press', 'button "Press"', { space: [key('button "Press"', 'Space')] }), press('Press command', 'button "Press command"'), press('More info', 'link "More info"'),
    press('Single', 'option "S2"', { fill: [fill('list "Single"', 'S2')] }), many('Many', 'option "M1"', 'option "M3"'), many('Extended', 'option "E1"', 'option "E3"'), { name: 'Size', person: [real('press_key', { on: 'combobox "Size"', text: 'm', real: true })], ways: { fill: [fill('combobox "Size"', 'Medium')], 'click, click': [click('combobox "Size"'), click('option "Medium"')] } },
    { name: 'Font', person: [at('combobox "Font"', 'left'), type('courier')], ways: { fill: [fill('combobox "Font"', 'courier')], 'fill, real': [fill('combobox "Font"', 'courier', { real: true })] } }, { name: 'Font, new', person: [at('combobox "Font"', 'left'), type('zebra')], ways: { fill: [fill('combobox "Font"', 'zebra')] } }, press('Details', 'button "Details"'),
    field('Name', 'anna 7'), field('Note', 'two words'), field('Rich', 'two words', 'Rich'), field('Bound', 'anna 7'), known(field('Digits', '12a4'), { fill: 'the value is set as a whole, so a field that looks at each letter does not stop one' }), field('Password', 'abc123'), { name: 'Day', person: null, wants: 'Day: date changed', ways: { fill: [fill('textbox#2', '12/6/2026')] } }, { name: 'Volume', person: [at('slider "Volume"', 'far')], ways: { fill: [fill('slider "Volume"', 10)] }, events: true },
    press('Tabs', 'tab "Advanced"', { fill: [fill('tablist "Tabs"', 'Advanced')] }), { name: 'Deep', person: null, wants: 'Deep 18: checked|Deep 18: click', ways: { click: [click('checkbox "Deep 18"')], fill: [fill('checkbox "Deep 18"', true)], 'scroll, click': [call('scroll', { on: 'checkbox "Deep 18"' }), click('checkbox "Deep 18"')] } }, { ...press('Tree', 'treeitem "Tools"'), person: [at('treeitem "Tools"', 'words')] }, press('Files', 'row "Item"#4'), known({ name: 'Grid text', person: [at('"Item: Item, Column Display Index: 1"', 'edge'), at('"Item: Item, Column Display Index: 1"', 'edge'), type('12')], ways: { 'click, text': [click('"Item: Item, Column Display Index: 1"'), call('press_key', { text: '12' })], fill: [fill('"Item: Item, Column Display Index: 1"', '12')] }, leaves: true }, { fill: 'the cell holds the value, and its row is not chosen along with it', ...(minimized ? { 'click, text': 'typed text does not reach the cell of a minimized window, and the answer says that nothing shows' } : {}) }), { ...press('Grid tick', 'checkbox', { fill: [fill('checkbox', true)] }), leaves: true },
    { name: 'Refresh', person: null, wants: 'Refresh: command ran', ways: { menu: [call('click', { menu: ['View', 'Refresh'] })] } }, { name: 'Wrap', person: null, wants: 'Wrap: checked|Wrap: click', ways: { menu: [call('click', { menu: ['View', 'Wrap'] })] } },
  ],
  page: [
    tick('Tick'), press('Drawn', 'radio "Drawn two"', { fill: [fill('radio "Drawn two"', true)] }), tick('Made tick'), tick('Switch', 'Switch'), tick('Made toggle', 'button "Made toggle"'), press('Made radio', 'radio "Made radio"'), twice('Tick', 'checkbox "Tick"'),
    press('Press', 'button "Press"', { space: [key('button "Press"', 'Space')] }), press('Made button', 'button "Made button"'), press('More info', 'link "More info"'), press('Down only', 'button "Down only"'),
    known({ name: 'Size', person: [real('press_key', { on: 'combobox "Size"', text: 'm', real: true })], ways: { fill: [fill('combobox "Size"', 'Medium')] } }, { fill: 'when the page was in front, its open list is not found, and the answer says that the box does not show it' }), known(press('Many', 'option "M2"'), { click: 'the page hears of the choice by "change", without "input"', point: 'as click' }), many('Made list', 'option "L1"', 'option "L3"'),
    field('Name', 'anna 7'), field('Note', 'two words'), known(field('Count', '77', 'Count'), { fill: 'the page does not hear that the field was left, only of its value' }), field('Password', 'abc123'), field('Find', 'word', 'Find'), field('Phone', '5551234'), known(field('Digits', '12a4'), { fill: 'a letter comes without a key press, so a field that stops keys does not stop it', text: 'as fill' }), field('Rich', 'two words'),
    { name: 'Volume', person: [at('slider "Volume"', 'far')], ways: { fill: [fill('slider "Volume"', 10)] }, events: true }, press('Details', 'Details'), { name: 'Grid text', person: [at('textbox "Milk price"'), type('12')], ways: { fill: [fill('textbox "Milk price"', '12')] } }, press('Grid tick', 'checkbox "Milk paid"', { fill: [fill('checkbox "Milk paid"', true)] }),
  ],
};

// ---------- playing them ----------

for (const kind of asked.filter((word) => /^(forms|wpf|page)$/.test(word))) test(`${kind}: an app hears the same from every way as from a person`, async (t) => {
  const title = `Ecu Equal ${kind}`, person = await target(desk, 'forms', 'Ecu Equal Person', 40, 560), app = await open(kind, title), began = Date.now(); await sleep(900);
  const window = (await client.call('list_windows')).structuredContent.windows.find((w) => w.title === title).window, table = [], wrong = [], row = (...cells) => { table.push(cells); console.log(`| ${cells.join(' | ')} |`); };
  /** `on` is a kind and a name, such as checkbox "Tick", or only a name. A # and a number behind it take the second or third of them. */
  const parts = (on) => { const m = /^(?:(\w+) ?)?(?:"([^"]*)")?(?:#(\d+))?$/.exec(on) ?? assert.fail(on); return m[2] === undefined && /^[A-Z]/.test(m[1]) ? { name: m[1], nth: Number(m[3] ?? 1) } : { kind: m[1], name: m[2] ?? '', nth: Number(m[3] ?? 1) }; };
  const ref = async (on) => {
    const { kind: what, name, nth } = parts(on), lines = text(await client.call('find', { window, query: `${what ?? ''} ${name ? `"${name}"` : ''}`.trim() })).split('\n');
    const all = lines.flatMap((l) => { const m = /\[(e\d+)\] (\w+)(?: "([^"]*)")?/.exec(l); return m && (!what || m[2] === what) && (m[3] ?? '') === name ? [m[1]] : []; }); return all[nth - 1] ?? assert.fail(`there is no ${on} in: ${lines.slice(1, 4).join(' / ')}`);
  };
  const box = async (on) => { const { kind: what, name, nth } = parts(on), all = (await desk.ask('ui.read', { hwnd: app.hwnd, max: 3000 })).nodes.filter((n) => n.box && (n.name ?? '') === name && (!what || what === 'clickable' || n.kind === what) && (what || n.can?.length)); return all[nth - 1]?.box ?? assert.fail(`${on} has no place`); };
  const steps = async (all) => {
    const said = [];
    for (const step of all) {
      if (step.at) { const [l, top, r, b] = await box(step.at), x = { edge: l + 4, words: l + 30, box: l + 9, left: l + 12, text: l + 20, first: l + 14, far: r - 12, track: r - 16 }[step.side] ?? (l + r) >> 1; const list = step.side === 'open list' && (await desk.ask('test.find', { title: '' })).find((w) => w.class === 'ComboLBox' && w.visible !== false); await clickAt(list || app, x, step.side === 'track' ? top + 12 : (top + b) >> 1); await sleep(180); }
      else if (step.type) { await typeIn(app, step.type); await sleep(150); }
      else { const [tool, { on, point, value, add, ...args }] = step.call ?? step.real; let send = { ...args }; if (point) { const [l, top, r, b] = await box(point), place = (await client.call('list_windows')).structuredContent.windows.find((w) => w.window === window).place; await client.call('screenshot', { window }); send = { ...send, window, at: [((l + r) >> 1) - place[0], ((top + b) >> 1) - place[1]] }; } else if (tool === 'fill') send = { ...send, fields: [{ ref: await ref(on), value, ...(add ? { add } : {}) }] }; else if (on) send.ref = await ref(on); else send.window = window;
        const answer = await client.call(tool, send); said.push(text(answer).replace(/\s+/g, ' ').replace(/^w\d+ \S+ "[^"]*" /, '').slice(0, 150)); await sleep(120); }
    }
    return said;
  };
  /** Plays some steps from the same beginning and gives what the app heard, what it held then, and what it held once the control was left */
  const play = async (all, byHand, leaves) => {
    await app.order('reset'); await sleep(60); await front.ask('front.show', { hwnd: byHand || inFront ? app.hwnd : person.hwnd }); await sleep(250);
    const small = minimized && !byHand; if (small) { await client.call('manage_window', { window, action: 'minimize' }); await sleep(400); }
    app.heard(); const said = await steps(all); await sleep(200);
    const now = await app.order('state'), events = app.heard(), stays = async () => { if (!small) return; if (!(await desk.ask('test.window', { hwnd: app.hwnd })).minimized) wrong.push('the window did not stay minimized'); await client.call('manage_window', { window, action: 'restore' }); await sleep(300); };
    if (!leaves) { await stays(); return { said, now, events: counted(events, false), left: now }; }
    // The field is left by the app's own button, in a window that is as it was
    if (byHand) await steps([at('button "Else"')]); else await client.call('click', { ref: await ref('button "Else"') }); await sleep(200);
    const left = await app.order('state'); events.push(...app.heard()); await stays();
    return { said, now, events: counted(events, true), left };
  };
  /** A played click can get lost. What a person does to a control, its app hears. */
  const byHand = async (one, leaves) => { let hand; for (let n = 0; n < 3; n++) { hand = await play(one.person, true, leaves); if (hand.events.some((e) => e.startsWith(one.name.split(/[ ,]/)[0]))) break; } return hand; };
  const mine = cases[kind].filter((one) => !only || only.some((name) => one.name === name.replaceAll('_', ' '))).filter((_, n) => n % of === nth - 1);
  for (const one of mine) {
    // What is typed counts for many apps only once the field is left
    const leaves = one.leaves || Object.values(one.ways).flat().some(({ call: [tool, args] }) => (tool === 'fill' && typeof args.value !== 'boolean') || args.text !== undefined);
    let hand; try { hand = one.person ? await byHand(one, leaves) : { events: one.wants.split('|').sort(), now: null, left: null }; } catch (error) { wrong.push(`${one.name}: a person's own way did not play: ${error.message}`); row(one.name, '', 'NOT PLAYED', error.message.slice(0, 300)); continue; }
    if (one.person && !hand.events.length) wrong.push(`${one.name}: the app heard nothing even of a person`);
    for (const [way, calls] of Object.entries(one.ways).filter(([way]) => (asked.includes('real') || !way.includes('real')) && !(minimized && way === 'point'))) {
      let ours; try { for (let n = 0; n < 3; n++) { ours = await play(calls, false, leaves); if (!ours.said.some((said) => /USER_BUSY/.test(said))) break; await sleep(3000); } } catch (error) { row(one.name, way, 'NOT PLAYED', error.message.slice(0, 300)); wrong.push(`${one.name} / ${way}: not played: ${error.message}`); continue; }
      const missing = hand.events.filter((e) => !ours.events.includes(e)), more = ours.events.filter((e) => !hand.events.includes(e)), held = one.events || !hand.left ? [] : Object.keys(hand.left).filter((name) => !one.holds && hand.left[name] !== ours.left[name]).map((name) => `${name} is "${ours.left[name]}" and not "${hand.left[name]}"`);
      const honest = ours.said.some((s) => /unsure|does not show|looks the same as before|nothing shows|does not hold|^[A-Z_]{5,}:|Only \d+ of/i.test(s)), same = !missing.length && !more.length && !held.length;
      row(one.name, way, same ? 'same' : one.known?.[way] ? 'known' : honest ? 'DIFFERS, and says so' : 'DIFFERS, told as done', [...missing.map((e) => `not heard: ${e}`), ...more.map((e) => `heard besides: ${e}`), ...held].join('; ') + (!same && one.known?.[way] ? ` (known: ${one.known[way]})` : ''));
      if (!same && !one.known?.[way]) wrong.push(`${one.name} / ${way}${honest ? ' (and says so)' : ''}: ${table.at(-1)[3]} >> ${ours.said.join(' || ')}`);
    }
  }
  t.diagnostic(`${kind}: ${table.length} ways in ${Math.round((Date.now() - began) / 1000)} s`);
  assert.deepEqual(wrong, []);
});
