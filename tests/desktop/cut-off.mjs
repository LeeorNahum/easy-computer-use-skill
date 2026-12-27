// Somebody clicks into their own window at the very moment our program presses a button with the real mouse. Whenever the button did not get the
// click, the program has to know that, and when nobody was there, it must not say so. Some of the tries have nobody in them.
// The debug build holds the button down for a while, so that a click can fall into that moment.
//   node cut-off.mjs [forms|wpf] [tries]
import { testEnv } from '../program/fakes.mjs';
import { clickAt, done, helper, sleep, target } from './desk.mjs';
const [kind = 'wpf', tries = '40'] = process.argv.slice(2), out = { kind, rows: [], wrong: 0, cutOff: 0, noticed: 0, needless: 0 }, front = helper('front', testEnv({ ECU_HOLD_PRESS_MS: '350' }).env); await front.ready;
try {
  const own = await target(front, 'forms', 'Ecu Own', 1250, 560), w = await target(front, kind, 'Ecu Cut', 760, 430), save = (await front.ask('ui.read', { hwnd: w.hwnd })).nodes.find((n) => n.name === 'Save').box, at = [(save[0] + save[2]) >> 1, (save[1] + save[3]) >> 1];
  const clicks = () => w.got().filter((e) => e.got === 'click').length; let guess = 60;
  for (let n = 0; n < Number(tries); n++) {
    await front.ask('front.show', { hwnd: own.hwnd }); await sleep(850); const alone = n % 5 === 4, had = clicks(), from = Date.now(); let theirs = null;
    // Starting the program that clicks takes a while, and so does bringing the window forward. The guess follows what the last tries showed.
    const step = front.request('front.input', { hwnd: w.hwnd, steps: [{ click: 'left', at }] }); if (!alone) { await sleep(Math.max(0, guess + (n % 7) * 6)); theirs = await clickAt(own, own.rect[0] + 300, own.rect[1] + 200).then(() => Date.now() - from, () => null); }
    const r = await step, took = Date.now() - from; await sleep(350); const got = clicks() - had, input = (r.ok ? r.result : r.error.data)?.input ?? {}, says = r.ok ? (input.disturbed ? 'disturbed' : 'done') : r.error.code;
    const cut = got === 0, wrong = says === 'done' && got !== 1; if (wrong) out.wrong++; if (cut) out.cutOff++; if (cut && says !== 'done') out.noticed++; if (alone && says !== 'done') out.needless++;
    out.rows.push({ n, alone, got, says, theirs, took, ...(wrong && { wrong }) }); if (theirs !== null && !alone) guess = Math.max(0, Math.min(500, guess + (['NO_FRONT', 'USER_BUSY'].includes(says) ? 25 : says === 'done' ? -30 : 0)));
  }
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out)); await done(); process.exit(0);
