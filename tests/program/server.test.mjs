import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { Client, VERSION, removeTestDirs, repo, started as running, testEnv, text } from './fakes.mjs';

const sleep = ms => new Promise(r => setTimeout(r, ms));
const started = [];
const serverPid = env => JSON.parse(readFileSync(join(env.ECU_STATE_DIR, 'server.json'), 'utf8')).pid;

function setup(extra) {
  const t = testEnv(extra);
  started.push(t);
  return t;
}

after(async () => {
  for (const thing of running) { try { thing.kill(); } catch {} }
  for (const { env } of started) { try { process.kill(serverPid(env)); } catch {} }
  await sleep(500); // the processes let go of their logs and state
  removeTestDirs();
});

test('initialize and tools/list answer at once, with no server running', async () => {
  const { env } = setup();
  const began = Date.now();
  const client = new Client(env);
  const init = await client.init();
  const list = await client.request('tools/list', {});
  assert.ok(Date.now() - began < 3000, `took ${Date.now() - began} ms`);
  assert.deepEqual([init.result.serverInfo.name, init.result.serverInfo.version], ['easy-computer-use', VERSION]);
  const catalog = JSON.parse(readFileSync(join(repo, 'program', 'text', 'tools.json'), 'utf8'));
  assert.deepEqual(list.result.tools.map(t => t.name), catalog.tools.map(t => t.name));
  for (const tool of list.result.tools) assert.ok(tool.description && tool.inputSchema && tool.annotations, tool.name);
  client.kill();
});

test('list_windows names each window once and keeps its id, also when the server is killed', async () => {
  const { env } = setup();
  const client = new Client(env);
  await client.init();
  const list = async () => {
    const r = await client.call('list_windows');
    assert.ok(!r.isError, text(r));
    return r.structuredContent;
  };
  const first = await list();
  assert.ok(first.displays.length >= 1 && first.displays[0].main);
  assert.equal(new Set(first.windows.map(w => w.window)).size, first.windows.length);
  const before = serverPid(env);
  process.kill(before);
  await sleep(100);
  const second = await list();
  assert.notEqual(serverPid(env), before);
  // Other programs open and close windows meanwhile, so what is in both is compared
  const ids = new Map(first.windows.map(w => [`${w.app} ${w.title}`, w.window]));
  const same = second.windows.filter(w => ids.has(`${w.app} ${w.title}`));
  assert.ok(same.every(w => first.windows.some(f => f.window === w.window)), 'a window kept its id');
  client.kill();
});

test('twenty agents share one server', async () => {
  const { env } = setup();
  const clients = Array.from({ length: 20 }, () => new Client(env));
  await Promise.all(clients.map(c => c.init()));
  const answers = await Promise.all(clients.map(c => c.call('status')));
  assert.equal(new Set(answers.map(a => a.structuredContent.server.pid)).size, 1);
  clients.forEach(c => c.kill());
});

test('an argument a tool does not have is refused by name, and so is a tool there is not', async () => {
  const { env } = setup();
  const client = new Client(env);
  await client.init();
  const wrong = await client.call('list_windows', { nope: 1 });
  assert.ok(wrong.isError && /INVALID_ARGUMENT.*nope/.test(text(wrong)), text(wrong));
  const none = await client.call('no_such_tool');
  assert.ok(none.isError && /UNKNOWN_TOOL.*list_windows/.test(text(none)), text(none));
  client.kill();
});

test('an answer lost with the server is asked for again only when that does nothing twice', async () => {
  const { env } = setup();
  const client = new Client(env);
  await client.init();
  await client.call('status');
  // Each waits long enough for the server to end meanwhile
  const wait = client.call('wait_for', { opens: 'a window nobody will ever open', timeout_s: 3 }), open = client.call('open_app', { name: 'no such app at all' });
  await sleep(150);
  process.kill(serverPid(env));
  const [waited, opened] = await Promise.all([wait, open]);
  assert.ok(!waited.isError, text(waited));
  assert.ok(opened.isError && /^SERVER_RESTARTED/.test(text(opened)), text(opened));
  client.kill();
});

test('a session that never makes a call leaves the server to end by itself, and one that comes back finds a new one', async () => {
  const { env } = setup();
  const client = new Client(env);
  await client.init();
  await client.call('status');
  const pid = serverPid(env);
  client.kill();
  const gone = async () => { try { process.kill(pid, 0); return false; } catch { return true; } };
  for (const end = Date.now() + 20_000; Date.now() < end && !(await gone());) await sleep(200);
  assert.ok(await gone(), 'the server left once nobody was there');
  const again = new Client(env);
  await again.init();
  assert.ok(!(await again.call('status')).isError);
  assert.notEqual(serverPid(env), pid);
  again.kill();
});

test('a helper that takes long to start is not taken for an idle one', async () => {
  // It says that it is ready only after 3 s, and one that nobody has asked for half a second is ended
  const { env, dir } = setup({ ECU_HELPER_IDLE_MS: '500' }), script = join(dir, 'slow-helper.mjs'), launch = join(dir, 'launch.json');
  writeFileSync(script, `import { createInterface } from 'node:readline';
const say = (v) => process.stdout.write(JSON.stringify(v) + '\\n');
setTimeout(() => { say({ type: 'ready', version: 'test', pid: process.pid }); createInterface({ input: process.stdin }).on('line', (line) => { const m = JSON.parse(line); if (m.type === 'exit') process.exit(0); if (m.type === 'request') setTimeout(() => say({ type: 'response', id: m.id, ok: true, ms: 1, result: { text: 'late but there' } }), 300); }).on('close', () => process.exit(0)); }, 3000);`);
  writeFileSync(launch, JSON.stringify({ command: process.execPath, args: [script] }));
  const agent = new Client({ ...env, ECU_HELPER_LAUNCH: launch }); await agent.init();
  const read = await agent.call('clipboard', { action: 'read' });
  assert.ok(!read.isError, text(read)); assert.match(text(read), /late but there/);
  agent.kill();
});
