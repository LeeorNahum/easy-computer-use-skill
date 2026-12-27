// The helper's frame, spoken to directly: requests side by side, their deadlines, and what a program that hangs costs.
// The test.* requests are only in a debug build.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { after, test } from 'node:test';
import { program, removeTestDirs, testEnv } from './fakes.mjs';

const helpers = [];
after(() => { for (const h of helpers) h.child.kill(); removeTestDirs(); });

function helper() {
  const child = spawn(program, ['helper'], { env: testEnv().env, stdio: ['pipe', 'pipe', 'inherit'] });
  const h = { child, said: [], waiting: new Map(), next: 1, gone: new Promise(resolve => child.on('exit', resolve)) };
  let buffer = '';
  h.ready = new Promise(resolve => child.stdout.setEncoding('utf8').on('data', chunk => {
    buffer += chunk;
    for (let nl; (nl = buffer.indexOf('\n')) >= 0; buffer = buffer.slice(nl + 1)) {
      const message = JSON.parse(buffer.slice(0, nl));
      h.said.push(message);
      if (message.type === 'ready') resolve(message);
      if (message.type === 'response') h.waiting.get(message.id)?.(message);
    }
  }));
  h.request = (op, params = {}) => {
    const id = `h${h.next++}`, began = Date.now();
    child.stdin.write(`${JSON.stringify({ type: 'request', id, op, params: { timeoutMs: 5000, ...params } })}\n`);
    return new Promise(resolve => h.waiting.set(id, m => resolve({ ...m, took: Date.now() - began })));
  };
  helpers.push(h);
  return h;
}
const retiring = h => h.said.some(m => m.type === 'retiring');

test('requests run side by side, and each keeps its own deadline', async () => {
  const h = helper();
  await h.ready;
  const slow = Array.from({ length: 20 }, () => h.request('test.wait', { ms: 700, timeoutMs: 30_000 }));
  const short = await h.request('test.wait', { ms: 10_000, timeoutMs: 300 });
  assert.equal(short.error.code, 'TIMEOUT');
  assert.ok(!short.error.data?.outcomeUnknown, 'it had begun nothing');
  assert.ok(short.took < 5000, `${short.took} ms, so it waited for its own ten seconds or for the twenty others`);
  const all = await Promise.all(slow);
  assert.ok(all.every(r => r.ok && r.result.left > 15_000), JSON.stringify(all.map(r => r.result ?? r.error)));
  assert.ok(Math.max(...all.map(r => r.took)) < 14_000, 'twenty waits of 700 ms did not wait for one another');
  assert.ok(!retiring(h));
});

test('a step held by the dialog it opened ends when the dialog shows, and wears nothing out', async () => {
  const h = helper();
  await h.ready;
  const held = await Promise.all(Array.from({ length: 6 }, () => h.request('test.held', { acts: true, ms: 4000, seen: 100 })));
  assert.ok(held.every(r => r.ok && r.result.seen && r.took < 2000), JSON.stringify(held));
  const quick = await h.request('test.held', { acts: true, ms: 1, seen: 3000 });
  assert.equal(quick.result.seen, false);
  assert.ok(!retiring(h));
});

test('a step that ran over its own limit does not act later, though the request has time left', async () => {
  const h = helper();
  await h.ready;
  const late = await h.request('test.late', { ms: 900, limit: 200, timeoutMs: 30_000 });
  assert.equal(late.error.code, 'TIMEOUT');
  assert.ok(!late.error.data?.outcomeUnknown, 'nothing had begun');
  await h.request('test.wait', { ms: 2500 });
  assert.ok(!h.said.some(m => m.event === 'acted'), 'and nothing began afterwards');
  const inTime = await h.request('test.late', { ms: 10, limit: 20_000, timeoutMs: 30_000 });
  assert.ok(inTime.ok && h.said.some(m => m.event === 'acted'), 'one within its limit acts');
});

test('an action that never ends is unsure, and the helper asks to be replaced while the others finish', async () => {
  const h = helper();
  await h.ready;
  const other = h.request('test.wait', { ms: 900 });
  const stuck = await h.request('test.bounded', { acts: true, ms: 60_000, limit: 200 });
  assert.equal(stuck.error.code, 'TIMEOUT');
  assert.equal(stuck.error.data.outcomeUnknown, true);
  assert.ok(retiring(h));
  assert.ok((await other).ok, 'what was under way goes on');
});

test('a few stuck reads are borne, and many wear the helper out', async () => {
  const h = helper();
  await h.ready;
  for (let i = 0; i < 3; i++) await h.request('test.bounded', { ms: 60_000, limit: 50 });
  assert.ok(!retiring(h));
  const fourth = await h.request('test.bounded', { ms: 60_000, limit: 50 });
  assert.ok(!fourth.error.data?.outcomeUnknown);
  assert.ok(retiring(h));
});

test('a fault answers its own request only', async () => {
  const h = helper();
  await h.ready;
  const other = h.request('test.wait', { ms: 300 });
  const fault = await h.request('test.fault', { acts: true });
  assert.equal(fault.error.code, 'INTERNAL');
  assert.equal(fault.error.data.outcomeUnknown, true);
  assert.ok((await other).ok);
  assert.equal((await h.request('nonsense')).error.code, 'INVALID_ARGUMENT');
});

test('closing its input ends it at once, also in the middle of a request', async () => {
  const h = helper();
  await h.ready;
  h.request('test.wait', { ms: 60_000, timeoutMs: 60_000 });
  const began = Date.now();
  h.child.stdin.end();
  assert.equal(await h.gone, 0);
  assert.ok(Date.now() - began < 2000);
});
