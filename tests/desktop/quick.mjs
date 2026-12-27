// How soon the program is ready, how much memory it reserves, and how long calls take. Opens one window of its own.
//   node quick.mjs [rounds]      with ECU_PROGRAM naming the program to measure
import { execFileSync } from 'node:child_process';
import { Client, program, testEnv } from '../program/fakes.mjs';
import { done, target } from './desk.mjs';

const rounds = Number(process.argv[2] ?? 5), out = { program, ready: [], tools: [], firstCall: [], memory: {}, calls: {} };
const memory = (pid) => Number(execFileSync('powershell.exe', ['-NoProfile', '-Command', `(Get-Process -Id ${pid}).PrivateMemorySize64`], { encoding: 'utf8' })) / 1048576;
const env = testEnv().env;
const time = async (run) => { const began = performance.now(); const value = await run(); return [Math.round(performance.now() - began), value]; };
try {
  for (let i = 0; i < rounds; i++) {
    const own = testEnv().env;
    let client;
    const [ready] = await time(async () => { client = new Client(own); await client.init(); });
    const [tools] = await time(() => client.request('tools/list', {}));
    const [first] = await time(() => client.call('list_windows'));
    out.ready.push(ready); out.tools.push(tools); out.firstCall.push(first);
    client.kill();
  }
  const client = new Client(env); await client.init();
  const { structuredContent: { windows: before } } = await client.call('list_windows');
  // The test window is found by its title, so this needs no request that only a debug build has
  const named = async (title) => (await client.call('list_windows')).structuredContent.windows.filter((w) => w.title === title && !before.some((b) => b.window === w.window));
  const t = await target({ ask: (_, { title }) => named(title) }, process.argv[3] ?? 'forms', 'Ecu Quick', 700, 300);
  const { window } = t;
  const ref = async (name) => /\[(e\d+)\]/.exec((await client.call('find', { window, query: name })).content[0].text)?.[1];
  const [firstRead] = await time(() => client.call('read_window', { window }));
  out.calls['read_window, first in an app'] = [firstRead];
  const save = await ref('Save');
  const steps = { list_windows: {}, read_window: { window }, find: { window, query: 'Save' }, click: { window, ref: save }, screenshot: { window }, 'manage_window move': { window, action: 'move', place: [700, 300] } };
  for (const [name, args] of Object.entries(steps)) { out.calls[name] = []; for (let i = 0; i < rounds; i++) { const [ms, r] = await time(() => client.call(name.split(' ')[0], args)); out.calls[name].push(r.isError ? r.content[0].text.slice(0, 80) : ms); } }
  out.pressed = t.got().filter((e) => e.got === 'click').length;
  const status = (await client.call('status')).structuredContent;
  out.memory = { session: memory(client.child.pid), server: memory(status.server.pid), helpers: status.helpers.filter((h) => h.pid).map((h) => [h.for.split(' ')[0], memory(h.pid)]) };
  client.kill();
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
