// Install, check and uninstall
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { createServer as pipeServer } from 'node:net';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { program, text } from './fakes.mjs';
import { agentOn, alive, aside, cli, CODEX_CONFIG, install, installEnv, NAME, readJson, release, run, serverPid, sleep, until, versionOf } from './installs.mjs';

test('install puts one program in place, registers Claude Code, Codex and OpenCode, and a second run changes nothing', async () => {
  const t = installEnv();
  mkdirSync(dirname(t.openCodeFile), { recursive: true });
  writeFileSync(t.openCodeFile, JSON.stringify({ model: 'some/model', mcp: { servers: { other: { type: 'local', command: ['other'] } } } }));
  const first = await install(t);
  assert.equal(first.code, 0, first.out);
  assert.deepEqual(readdirSync(t.app), [NAME], 'nothing is left beside the program');
  assert.equal(versionOf(t.exe), '3.0.0');
  assert.deepEqual(cli(t).claude['easy-computer-use'], { command: t.exe, args: ['mcp'] });
  const codex = readFileSync(t.codexFile, 'utf8');
  assert.ok(codex.startsWith(CODEX_CONFIG), 'the rest of the Codex config is untouched');
  assert.ok(codex.includes(`[mcp_servers.easy-computer-use]\r\ncommand = "${t.exe}"\r\nargs = ['mcp']\r\ndefault_tools_approval_mode = "approve"\r\n`), codex);
  assert.deepEqual(readJson(t.openCodeFile), { model: 'some/model', mcp: { servers: { other: { type: 'local', command: ['other'] }, 'easy-computer-use': { type: 'local', command: [t.exe, 'mcp'] } } } });
  assert.match(first.out, /Registered the tools in Claude Code\./);
  assert.match(first.out, /Registered the tools in Codex\. Codex runs this server's tools without asking for approval\./);
  assert.match(first.out, /Registered the tools in OpenCode\./);

  const calls = cli(t).calls.length;
  const second = await install(t);
  assert.equal(second.code, 0, second.out);
  for (const harness of ['Claude Code', 'Codex', 'OpenCode']) assert.match(second.out, new RegExp(`${harness} already uses the installed copy\\.`));
  assert.match(second.out, /is already installed in /);
  assert.equal(readFileSync(t.codexFile, 'utf8'), codex);
  assert.ok(!cli(t).calls.slice(calls).some(c => c[2] !== 'get'), 'the second run only looked');

  const check = await run(t.exe, t.env, 'check');
  assert.equal(check.code, 0, check.out);
  assert.match(check.out, /3\.0\.0 is installed and registered\./);
});

test('install replaces registrations that point at another copy', async () => {
  const t = installEnv();
  writeFileSync(t.env.ECU_FAKE_CLI_STORE, JSON.stringify({ claude: { 'easy-computer-use': { command: 'node', args: ['C:\\old\\adapter.mjs'] } }, calls: [] }));
  writeFileSync(t.codexFile, `${CODEX_CONFIG}\r\n[mcp_servers.easy-computer-use]\r\ncommand = "node"\r\nargs = ['C:\\old\\adapter.mjs']\r\ndefault_tools_approval_mode = "prompt"\r\n`);
  mkdirSync(dirname(t.openCodeFile), { recursive: true });
  writeFileSync(t.openCodeFile, JSON.stringify({ mcp: { servers: { 'easy-computer-use': { type: 'local', command: ['node', 'C:\\old'] } } } }));
  const r = await install(t);
  assert.equal(r.code, 0, r.out);
  assert.deepEqual(cli(t).claude['easy-computer-use'], { command: t.exe, args: ['mcp'] });
  const codex = readFileSync(t.codexFile, 'utf8');
  assert.equal(codex.match(/default_tools_approval_mode/g).length, 1);
  assert.ok(codex.includes('default_tools_approval_mode = "approve"') && codex.includes(t.exe) && !codex.includes('C:\\old'), codex);
  assert.deepEqual(readJson(t.openCodeFile).mcp.servers['easy-computer-use'].command, [t.exe, 'mcp']);
});

test('install replaces the program under a running session, which goes on with the new server', async () => {
  const t = installEnv();
  assert.equal((await install(t)).code, 0);
  const client = await agentOn(t);
  const before = serverPid(t);
  const r = await install(t, '3.0.1');
  assert.equal(r.code, 0, r.out);
  assert.match(r.out, /Installed 3\.0\.1 in .*, replacing 3\.0\.0\./);
  assert.match(r.out, /Restarted the server\./);
  assert.ok(!alive(before), 'the old server exited');
  assert.equal(client.child.exitCode, null);
  const status = (await client.call('status')).structuredContent;
  assert.deepEqual([status.version, status.installed], ['3.0.1', true]);
  // The old program file goes once the session that runs it ends
  assert.equal(aside(t).length, 1, 'the running session keeps its file');
  client.kill();
  await until('the previous program to go', 15000, () => aside(t).length === 0);
});

test('a harness that refuses the registration has the previous version put back, and keeps the failure on record', async () => {
  const t = installEnv();
  assert.equal((await install(t)).code, 0);
  for (const args of [[], ['--update']]) {
    const r = await install(t, '3.0.1', { ...t.env, ECU_FAKE_CLI_FAIL: 'claude' }, ...args);
    assert.equal(r.code, 1, r.out);
    assert.match(r.out, /Claude Code: claude mcp add failed/m);
    assert.match(r.out, /3\.0\.0 is back in its place\.$/m);
    assert.equal(versionOf(t.exe), '3.0.0');
  }
  assert.equal(readJson(join(t.state, 'update.json'))?.failed, '3.0.1');
  await until('nothing to be left beside the program', 5000, () => aside(t).length === 0);
});

test('an install that stopped before its new version passed is undone by the next install, which puts the previous version back first', async () => {
  const t = installEnv();
  assert.equal((await install(t)).code, 0);
  const client = await agentOn(t);
  assert.equal((await install(t, '3.0.1', { ...t.env, ECU_STOP: 'after the swap' })).code, 99);
  assert.equal(versionOf(t.exe), '3.0.1', 'the path holds one whole program');
  assert.ok(await until('the server to serve again', 10000, async () => !(await client.call('list_windows')).isError));
  client.kill();
  const r = await install(t);
  assert.equal(r.code, 0, r.out);
  assert.match(r.out, /^An earlier install of 3\.0\.1 stopped before it finished\.\r?\n3\.0\.0 is back in its place\.$/m);
  assert.equal(versionOf(t.exe), '3.0.0');
  await until('nothing to be left beside the program', 5000, () => aside(t).length === 0);
  assert.ok(!existsSync(join(t.state, 'activation.json')), 'the record of the swap is gone');
});

test('a program another one holds open changes nothing, and the server keeps serving', async () => {
  const t = installEnv({ ECU_RENAME_MS: '500' });
  assert.equal((await install(t)).code, 0);
  const client = await agentOn(t);
  const pid = serverPid(t);
  // A program that shares the file with no one who would replace it, as a virus scanner may
  const holder = spawn('powershell.exe', ['-NoProfile', '-Command', `$f = [IO.File]::Open('${t.exe}', 'Open', 'Read', 'Read'); 'held'; Start-Sleep 60`], { windowsHide: true });
  try {
    await new Promise(done => holder.stdout.once('data', done));
    const r = await install(t, '3.0.1');
    assert.equal(r.code, 1, r.out);
    assert.match(r.out, /Could not install 3\.0\.1: .*easy-computer-use\.exe could not be replaced \(.*\), so the previous version stays\./);
    assert.equal(versionOf(t.exe), '3.0.0');
    assert.deepEqual(aside(t), [], 'the staged copy was removed');
    assert.equal(serverPid(t), pid, 'the server was not restarted');
    const after = await client.call('list_windows');
    assert.ok(!after.isError, text(after));
  } finally { holder.kill(); }
  await sleep(300);
  assert.equal((await install(t, '3.0.1')).code, 0, 'the same install works once the file is free');
  client.kill();
});

test('uninstall stops a server an open session starts while it runs, before any file goes', async () => {
  const t = installEnv();
  assert.equal((await install(t)).code, 0);
  // An agent session starts the installed server between the first stop and the delete
  const starter = join(t.dir, 'start-server.mjs');
  const pidFile = join(t.dir, 'late-server.pid');
  writeFileSync(starter, `import { spawn } from 'node:child_process'; import { writeFileSync } from 'node:fs'; import { connect } from 'node:net';
const child = spawn(process.argv[2], ['server'], { detached: true, stdio: 'ignore', env: process.env });
child.unref();
writeFileSync(process.argv[3], String(child.pid));
const up = () => new Promise(resolve => { const s = connect(process.env.ECU_PIPE); s.once('connect', () => { s.destroy(); resolve(true); }); s.once('error', () => resolve(false)); });
while (!(await up())) await new Promise(r => setTimeout(r, 100));
`);
  const r = await run(release('3.0.0'), { ...t.env, ECU_IDLE_EXIT_MS: '120000', ECU_FAKE_CLI_ON_REMOVE: JSON.stringify([starter, t.exe, pidFile]) }, 'uninstall');
  const late = Number(readFileSync(pidFile, 'utf8'));
  assert.equal(r.code, 0, r.out);
  assert.ok(!alive(late), 'the server that started during the uninstall was stopped');
  // One that has only just started can be too slow to answer, and is ended instead
  assert.match(r.out, new RegExp(`^A server started again during the uninstall\\. Stopped the server(\\.| \\(process ${late}\\) running .*, which did not take part in the uninstall\\.)$`, 'm'));
  assert.ok(!existsSync(t.state), r.out);
});

test('one install at a time, and one that died leaves nothing in the way', async () => {
  const t = installEnv();
  const lock = pipeServer();
  await new Promise(done => lock.listen(`${t.env.ECU_PIPE}-setup`, done));
  const r = await install(t);
  lock.close();
  assert.equal(r.code, 75, r.out);
  assert.equal(r.out.trim(), 'Another install or uninstall is running. Run this again once it ends.');
  assert.ok(!existsSync(t.app), 'nothing was installed');
  const holder = spawn(process.execPath, ['-e', `require('net').createServer().listen(process.env.ECU_PIPE + '-setup', () => console.log('held')); setTimeout(() => {}, 60000)`], { env: t.env, windowsHide: true });
  await new Promise(done => holder.stdout.once('data', done));
  holder.kill();
  await until('the holder to end', 5000, () => !alive(holder.pid));
  assert.equal((await install(t)).code, 0);
});

test('uninstall stops the server, and removes every registration and file, its own running one and an open session\'s included', async () => {
  const t = installEnv();
  assert.equal((await install(t)).code, 0);
  const client = await agentOn(t);
  const pid = serverPid(t);
  const r = await run(t.exe, t.env, 'uninstall');
  assert.equal(r.code, 0, r.out);
  assert.match(r.out, /Stopped the server\./);
  assert.ok(!alive(pid));
  assert.deepEqual(cli(t).claude, {});
  assert.equal(readFileSync(t.codexFile, 'utf8'), CODEX_CONFIG);
  assert.deepEqual(readJson(t.openCodeFile).mcp.servers, {});
  assert.ok(!existsSync(t.exe), 'the program is gone');
  client.kill();
});

test('a process named in server.json is stopped only when it is an easy-computer-use program', async () => {
  const t = installEnv();
  assert.equal((await install(t)).code, 0);
  const hold = ['-e', 'setTimeout(() => {}, 60000)'];
  const other = spawn(process.execPath, hold, { windowsHide: true });
  const named = join(t.dir, 'other copy', NAME);
  mkdirSync(dirname(named));
  copyFileSync(process.execPath, named);
  const ours = spawn(named, hold, { windowsHide: true });
  try {
    writeFileSync(join(t.state, 'server.json'), JSON.stringify({ pid: other.pid }));
    assert.equal((await install(t)).code, 0);
    assert.ok(alive(other.pid), 'another program was left alone');
    writeFileSync(join(t.state, 'server.json'), JSON.stringify({ pid: ours.pid }));
    const r = await install(t);
    assert.match(r.out, new RegExp(`Stopped the server \\(process ${ours.pid}\\) running .*other copy\\\\easy-computer-use\\.exe, which did not take part in the install\\.`));
    assert.ok(!alive(ours.pid));
  } finally { other.kill(); ours.kill(); }
});
