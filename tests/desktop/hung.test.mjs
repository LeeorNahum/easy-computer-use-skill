// An app that stops answering costs only its own calls, and only for as long as they were given.
import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { done, helper, target, until } from './desk.mjs';

after(done);

test('a hung window answers with the reason while another one is read', async t => {
  const [one, other] = [helper(), helper()];
  await Promise.all([one.ready, other.ready]);
  const [stuck, fine] = [await target(one, 'forms', 'Ecu Stuck', 200, 150), await target(one, 'wpf', 'Ecu Fine', 760, 150)];
  const nodes = (await one.ask('ui.read', { hwnd: stuck.hwnd })).nodes;
  const save = nodes.find(n => n.name === 'Save');
  await other.ask('ui.read', { hwnd: fine.hwnd });
  stuck.hang();
  assert.ok(await until(() => stuck.got().some(e => e.got === 'hanging')));
  const failed = async (op, params) => {
    const began = performance.now();
    const { error } = await one.request(op, { hwnd: stuck.hwnd, timeoutMs: 8000, ...params });
    t.diagnostic(`${op}: ${error?.code} ${error?.message}, ${Math.round(performance.now() - began)} ms, ${JSON.stringify(error?.data)}`);
    return { error, took: performance.now() - began };
  };
  const [read, act, meanwhile] = await Promise.all([failed('ui.read'), failed('ui.act', { target: save, do: 'press' }), other.request('ui.read', { hwnd: fine.hwnd })]);
  t.diagnostic(`the other window meanwhile: ${meanwhile.took} ms`);
  assert.equal(read.error.code, 'APP_NOT_RESPONDING');
  assert.equal(act.error.code, 'APP_NOT_RESPONDING');
  assert.ok(!act.error.data?.outcomeUnknown, 'nothing was started');
  assert.ok(read.took < 7500 && act.took < 7500);
  assert.ok(meanwhile.result.complete && meanwhile.took < 3000);
});
