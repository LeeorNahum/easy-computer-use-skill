// The tools on a window that is minimized the whole time: what arrives, and that it is minimized again after every step.
//   ECU_KINDS="forms chromium wpf"
import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { Client, removeTestDirs, testEnv, text } from '../program/fakes.mjs';
import { done, helper, page, sleep, target, until, watcher } from './desk.mjs';

const client = new Client(testEnv().env);
after(async () => { client.kill(); await done(); removeTestDirs(); });
const desk = helper();
await Promise.all([desk.ready, client.init()]);

for (const kind of (process.env.ECU_KINDS ?? 'forms chromium wpf').split(' ')) test(`${kind}: every tool on a minimized window`, async t => {
  const title = `Ecu Small ${kind}`;
  const w = kind === 'chromium' ? await page(desk, { title }) : await target(desk, kind, title, 200, 150);
  assert.ok(await until(async () => (await desk.request('ui.read', { hwnd: w.hwnd, max: 5 })).ok, 25_000, 300), 'the test window answers');
  await sleep(700);
  // Windows can go on naming a window as the front one after it was minimized, so both states are tried: ECU_FRONT=1 for that one
  if (process.env.ECU_FRONT) await client.call('manage_window', { window: (await client.call('list_windows')).structuredContent.windows.find(x => x.title === title).window, action: 'front' });
  await desk.ask('test.show', { hwnd: w.hwnd, how: process.env.ECU_FRONT ? 6 : 7 });
  await sleep(900);
  t.diagnostic(`${kind}: ${(await desk.ask('test.window', { hwnd: w.hwnd })).front ? 'still named as the front window' : 'another window is in front'}`);
  const watch = watcher(`small-${kind}`);
  await watch.ready();
  w.heard();
  const window = (await client.call('list_windows')).structuredContent.windows.find(x => x.title === title).window;
  const missed = [], open = [];
  // Which windows had the front since the last step
  let from = 0;
  const fronts = () => { const all = watch.now().filter(l => l.kind === 'front'), fresh = all.slice(from); from = all.length; return fresh.length ? ` front: ${fresh.map(l => `${l.who} ${l.t - fresh[0].t}`).join(', ')}` : ''; };
  const call = async (name, args, wanted, times = 1) => {
    const began = performance.now(), result = await client.call(name, args), took = Math.round(performance.now() - began);
    await sleep(500);
    const heard = w.heard().map(e => e.replaceAll('\r', '')).filter(e => !/^(visible|activated|deactivated)/.test(e));
    const small = (await desk.ask('test.window', { hwnd: w.hwnd })).minimized;
    t.diagnostic(`${kind} ${name} ${JSON.stringify(args)} ${took} ms: ${text(result).replaceAll('\n', ' | ').slice(0, 220)} >> ${heard.join(' | ')}${small ? '' : ' [NOT MINIMIZED]'}${fronts()}`);
    if (!small) { open.push(name); await desk.ask('test.show', { hwnd: w.hwnd, how: 7 }); await sleep(600); }
    // What did not arrive must not be told as done
    if (wanted && heard.filter(wanted).length !== times) missed.push(`${name} ${JSON.stringify(args)}: ${heard.filter(wanted).length} times, answered ${text(result).replaceAll('\n', ' | ').slice(0, 120)}`);
    return { text: text(result), error: result.isError === true, heard };
  };
  const read = await call('read_window', { window });
  const ref = what => read.text.match(new RegExp(`\\[(e\\d+)\\] ${what}`))?.[1] ?? assert.fail(`no ${what} in\n${read.text}`);
  const [note, save, bold] = [ref('textbox "Note"'), ref('button "Save"'), ref('checkbox "Bold"')];
  const last = words => (e, at, all) => e === `text ${words}` && at === all.length - 1;

  await call('fill', { window, fields: [{ ref: note, value: 'Hello' }] }, last('Hello'));
  await call('press_key', { ref: note, text: ' there' }, last('Hello there'));
  await call('press_key', { window, text: '!' }, last('Hello there!'));
  await call('press_key', { window, key: 'F8' }, e => /^key F8$/i.test(e));
  await call('click', { ref: save }, e => e.startsWith('click Save'));
  await call('press_key', { ref: save, key: 'Space' }, e => e.startsWith('click Save'));
  await call('press_key', { ref: bold, key: 'Space' }, e => /^check true$/i.test(e));
  await call('fill', { window, fields: [{ ref: bold, value: false }] }, e => /^check false$/i.test(e));
  await call('click', { window, text: 'Row 3' }, e => e === 'select Row 3');
  assert.ok((await call('scroll', { window, direction: 'bottom' })).heard.some(e => e.startsWith('scroll')) || missed.push('scroll') && false, 'the list scrolled');

  const seen = await watch.stop();
  t.diagnostic(`${kind} front: ${JSON.stringify(seen.filter(l => l.kind === 'front').map(l => l.who))}, ${JSON.stringify(seen.at(-1))}`);
  assert.deepEqual(missed, []);
  assert.deepEqual(open, [], 'minimized again after every step');
});
