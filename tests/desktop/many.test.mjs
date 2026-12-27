// Several agents at work at the same time, each in a window of its own, and references that outlive the helper that gave them.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { Client, removeTestDirs, testEnv, text } from '../program/fakes.mjs';
import { done, helper, page, sleep, target, until } from './desk.mjs';

const { env } = testEnv();
const AGENTS = 4, ROUNDS = 4;
const clients = Array.from({ length: AGENTS }, () => new Client(env));
after(async () => { for (const client of clients) client.kill(); await done(); removeTestDirs(); });
const desk = helper();
await Promise.all([desk.ready, ...clients.map(client => client.init())]);

test('several agents work side by side and each one reaches only its own window', async t => {
  const windows = [];
  for (let n = 0; n < AGENTS; n++) {
    const title = `Ecu Many ${n}`, at = [120 + 60 * n, 90 + 50 * n];
    windows.push(n === AGENTS - 1 ? await page(desk, { title, at }) : await target(desk, n === 1 ? 'wpf' : 'forms', title, ...at));
  }
  for (const w of windows) assert.ok(await until(async () => (await desk.request('ui.read', { hwnd: w.hwnd, max: 5 })).ok, 25_000, 300), 'the test window answers');
  await sleep(700);
  const listed = (await clients[0].call('list_windows')).structuredContent.windows;
  for (const w of windows) w.heard();
  const began = performance.now();
  const wrong = [];
  await Promise.all(windows.map(async (w, n) => {
    const window = listed.find(x => x.title === `Ecu Many ${n}`).window;
    for (let round = 1; round <= ROUNDS; round++) {
      const result = await clients[n].call('run_steps', { window, steps: [{ tool: 'fill', fields: [{ text: 'Note', value: `Agent ${n} round ${round}` }] }, { tool: 'click', text: 'Save' }] });
      t.diagnostic(`agent ${n} round ${round}: ${text(result).replaceAll('\n', ' | ').slice(0, 400)}`);
      if (result.isError) wrong.push(`agent ${n}: ${text(result).slice(0, 300)}`);
    }
  }));
  const took = Math.round(performance.now() - began);
  await sleep(600);
  t.diagnostic(`${AGENTS} agents, ${AGENTS * ROUNDS * 2} actions in ${took} ms`);
  windows.forEach((w, n) => {
    const heard = w.heard();
    const saved = heard.filter(e => e.startsWith('click Save')).length, texts = heard.filter(e => /^text Agent \d+ round \d+$/.test(e));
    t.diagnostic(`agent ${n}: ${saved} clicks, ${texts.length} whole texts`);
    if (saved !== ROUNDS) wrong.push(`window ${n} heard ${saved} clicks`);
    for (let round = 1; round <= ROUNDS; round++) if (!texts.includes(`text Agent ${n} round ${round}`)) wrong.push(`window ${n} never held the text of round ${round}`);
    if (texts.some(e => !e.startsWith(`text Agent ${n} `))) wrong.push(`window ${n} got the text of another agent`);
  });
  assert.deepEqual(wrong, []);
});

test('a reference still names its control after its helper ended', async t => {
  const title = 'Ecu Many again', w = await target(desk, 'forms', title, 260, 160);
  assert.ok(await until(async () => (await desk.request('ui.read', { hwnd: w.hwnd, max: 5 })).ok, 25_000, 300));
  await sleep(500);
  const [client] = clients;
  const window = (await client.call('list_windows')).structuredContent.windows.find(x => x.title === title).window;
  const read = text(await client.call('read_window', { window }));
  const [, save] = read.match(/\[(e\d+)\] button "Save"/), [, row] = read.match(/\[(e\d+)\] option "Row 2"/);
  const log = () => readFileSync(join(env.ECU_STATE_DIR, 'server.log'), 'utf8');
  const pid = Number(log().match(new RegExp(`helper ready (\\d+) for app ${w.child.pid}\\b`))?.[1]);
  assert.ok(pid, 'the log names the helper of this app');
  process.kill(pid);
  assert.ok(await until(() => log().includes(`helper ${pid} for app ${w.child.pid}: `), 10_000), 'the server knows that it ended');
  w.heard();
  for (const [ref, wanted] of [[save, 'click Save'], [row, 'select Row 2']]) {
    const answer = await client.call('click', { ref });
    await sleep(400);
    const heard = w.heard();
    t.diagnostic(`${ref}: ${text(answer).replaceAll('\n', ' | ').slice(0, 250)} >> ${heard.join(' | ')}`);
    assert.equal(heard.filter(e => e === wanted).length, 1, text(answer));
  }
});
