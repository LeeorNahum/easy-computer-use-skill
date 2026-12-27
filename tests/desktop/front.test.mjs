// The front belongs to the window a person has there, and what was changed for a step goes back however the step ends. Each of these runs
// one of the scripts beside this file, which say what they do, and holds its result against what has to be so.
//   ECU_ONLY="edge same" for those whose name has these words
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { test } from 'node:test';
import { join } from 'node:path';

const run = (script, ...args) => new Promise((resolve) => execFile(process.execPath, [join(import.meta.dirname, `${script}.mjs`), ...args], { timeout: 170_000, windowsHide: true }, (error, said) => {
  // A last line can say that a folder was left behind
  try { resolve(JSON.parse(said.slice(said.search(/[{[]/), Math.max(said.lastIndexOf('}'), said.lastIndexOf(']')) + 1))); } catch { resolve({ error: `${error?.message ?? ''}\n${said}` }); }
}));
const each = (name, script, args, check) => test(name, { skip: process.env.ECU_ONLY && !name.includes(process.env.ECU_ONLY) }, async () => {
  const got = await run(script, ...args);
  assert.ok(!got.error, got.error);
  check(got);
});

for (const kind of ['edge', 'wpf', 'forms']) for (const whose of ['same', 'other']) each(`${kind} ${whose}: the person's window has the front again after every way of acting`, 'fronts', [kind, whose], (got) => {
  assert.equal(got.oneProcess, whose === 'same', 'the second window is of the program the test is about');
  assert.deepEqual(got.rows, []);
});
each('a window somebody chose stays, and one that came by itself goes back', 'chosen', [], (got) => assert.ok(got.cases.length === 6 && got.cases.every((c) => c.right), JSON.stringify(got.cases)));
each('the front goes back after a helper that ended in the middle of real typing', 'front-left', [], (got) => assert.ok(got.length === 4 && got.every((c) => c.right && !c.recordAfter), JSON.stringify(got)));
each('windows left out of sight by a helper that ended go back', 'crash', [], (got) => assert.ok(got.length === 6 && got.every((c) => c.backAfterMs !== null && c.recordGoneMs !== null), JSON.stringify(got)));
each('a dialog a page opens is under the window in front, and can be answered', 'page-dialog', [], (got) => assert.equal(got.wrong, 0, JSON.stringify(got.rows)));
each('a window that is minimized hands the front to the next one', 'minimize', [], (got) => assert.ok([...got.front, ...got.behind].every((r) => r === 'right'), JSON.stringify(got)));
each('real keys reach a minimized window, and it is minimized again', 'named', ['2'], (got) => { for (const [state, all] of Object.entries(got)) assert.ok(all.every((r) => r.arrived === 1 && r.after.minimized), `${state}: ${JSON.stringify(all)}`); });
each('a window that was just opened stays in front once it is brought there', 'open-front', [], (got) => assert.ok(got.rows.length === 6 && got.wrong === 0, JSON.stringify(got.rows)));
each('a window that hid itself hands the front to the one before it', 'odd', ['4'], (got) => { assert.ok(got.flyouts.length === 4 && got.flyouts.every((f) => f.inFront && f.right), JSON.stringify(got.flyouts)); assert.ok(got.oldRecord.nextStillInFront); });
for (const [state, ...more] of [['covered', 'typed'], ['minimized']]) each(`a field of a ${state} window is filled while a second window of its app has the front`, 'fill-again', ['same', state, ...more], (got) => assert.ok(got.rows.length === 12 && got.wrong === 0, JSON.stringify(got.rows)));
each('a person who clicks in their own window keeps it in front', 'clicks', [], (got) => assert.ok(got.rows.length === 12 && got.wrong === 0, JSON.stringify(got.rows)));
each('a dialog is answered while the tip of a button in it shows', 'dialog-tip', [], (got) => assert.ok(got.rows.length === 3 && got.rows.every((r) => r.right && /tooltip/.test(r.has)), JSON.stringify(got.rows)));
// Longer than any of these takes on a busy PC, and far less than the 20 s a call has
for (const [scene, what] of [['left', 'a click has opened by leaving a field'], ['typed', 'real typing has opened by leaving a field'], ['away', "the person's window, which does not answer,"]]) each(`nobody waits while ${scene === 'away' ? what + ' gets the front back' : `a message is open that ${what}`}`, 'waits', [scene], (got) => {
  assert.ok(got.longest < 9000, `the longest call took ${got.longest} ms: ${JSON.stringify(got.calls)}`);
  assert.ok(got.heard.asks.split(' ').filter((one) => one === 'Else').length === 1 && got.heard.beside === 'Save', `heard: ${JSON.stringify(got.heard)}`);
  if (scene !== 'away') assert.ok(got.asked && got.front === 'cover', JSON.stringify(got));
  if (scene === 'left') assert.equal(got.heard.asks, 'Else Save', 'the click that left the field counts once the message is answered');
});
// A WPF app answers no question at all while its message is open, when the message came in the middle of one. So nothing is pressed or typed then.
for (const [scene, what] of [['left', 'a click'], ['typed', 'real typing']]) each(`nobody waits while a message is open that ${what} has opened by leaving a field of WPF`, 'waits', [scene, 'wpf'], (got) => {
  assert.ok(got.longest < 9000, `the longest call took ${got.longest} ms: ${JSON.stringify(got.calls)}`);
  assert.ok(got.asked && got.front === 'cover' && got.heard.asks === 'Else' && got.heard.beside === 'Save' && got.app.includes('answered'), JSON.stringify(got));
  assert.ok(/WINDOW_BLOCKED.*Ecu Asks asks/.test(got.calls.first.said), `the first call says: ${got.calls.first.said}`);
});
