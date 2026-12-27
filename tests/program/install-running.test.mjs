// Installing while a server, a call or another program is in the way, and the command line
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { Client, program, text } from './fakes.mjs';
import { agentOn, alive, aside, install, installEnv, run, serverPid, sleep, until, versionOf, waiting } from './installs.mjs';

test('install takes over the pipe from a server of another copy, and the installed server replaces it', async () => {
  const t = installEnv();
  // The installed copy already holds this very program, so only the server on the pipe is wrong
  assert.equal((await install(t)).code, 0);
  const probe = new Client(t.env);
  await probe.init();
  await until('the other server', 15000, async () => (await probe.call('status')).structuredContent?.installed === false);
  const otherPid = serverPid(t);
  probe.kill();
  const r = await install(t);
  assert.equal(r.code, 0, r.out);
  assert.match(r.out, /is already installed in /);
  assert.match(r.out, /Restarted the server\./);
  assert.ok(!alive(otherPid), 'the other server stopped');
  const client = await agentOn(t);
  assert.equal((await client.call('status')).structuredContent.installed, true);
  client.kill();
});

test('something on the pipe that is not easy-computer-use is never stopped, and install says how to free the pipe', async () => {
  const t = installEnv();
  assert.equal((await install(t)).code, 0);
  const stranger = spawn(process.execPath, ['-e', `require('net').createServer(s => s.destroy()).listen(process.env.ECU_PIPE); setTimeout(() => {}, 60000)`], { env: t.env, windowsHide: true });
  try {
    await sleep(500);
    writeFileSync(join(t.state, 'server.json'), JSON.stringify({ pid: stranger.pid }));
    const r = await install(t, '3.0.2');
    assert.equal(r.code, 1, r.out);
    assert.match(r.out, /^Nothing was changed: A program that is not an easy-computer-use server answers on \\\\\.\\pipe\\[^ ]+\. Close the program that holds it, then run the install again\.$/m);
    assert.ok(alive(stranger.pid));
    assert.equal(versionOf(t.exe), '3.0.0');
  } finally { stranger.kill(); }
});

test('install waits for running calls, and when they keep running it changes nothing and never cuts them off', async () => {
  const t = installEnv({ ECU_DRAIN_MS: '1500' });
  assert.equal((await install(t)).code, 0);
  const client = await agentOn(t);
  const pid = serverPid(t);
  const long = waiting(client, 25);
  await sleep(300);
  const r = await install(t, '3.0.1');
  assert.equal(r.code, 75, r.out);
  assert.match(r.out, /Nothing was changed: Desktop calls were still running\. Run the install again once they finish\./);
  assert.equal(versionOf(t.exe), '3.0.0');
  assert.deepEqual(aside(t), []);
  const waited = await long;
  assert.doesNotMatch(text(waited), /SERVER_RESTARTED|SERVER_PAUSED/);
  assert.equal(serverPid(t), pid);
  assert.ok(!(await client.call('list_windows')).isError, 'the server serves again');
  client.kill();
});

test('while install waits for a running call, new calls are refused at once and the running one finishes before the swap', async () => {
  const t = installEnv();
  assert.equal((await install(t)).code, 0);
  const client = await agentOn(t);
  const other = new Client(t.env, t.exe);
  await other.init();
  const long = waiting(client, 25);
  await sleep(300);
  const installing = install(t, '3.0.1');
  const refused = await until('a call to be refused', 15000, async () => {
    const r = await other.call('list_windows');
    return r.isError && r;
  });
  assert.match(text(refused), /^SERVER_PAUSED: The server paused new calls while Easy Computer Use is installed, updated or removed, so this call did not run\. Try it again in a minute\./);
  assert.equal(versionOf(t.exe), '3.0.0', 'nothing is swapped while the call runs');
  const waited = await long;
  assert.doesNotMatch(text(waited), /SERVER_RESTARTED|SERVER_PAUSED/);
  const r = await installing;
  assert.equal(r.code, 0, r.out);
  assert.equal(versionOf(t.exe), '3.0.1');
  const log = readFileSync(join(t.state, 'server.log'), 'utf8');
  assert.match(log, /pausing new calls for an install[\s\S]*list_windows refused during maintenance[\s\S]*stopping for an install/);
  client.kill(); other.kill();
});

// ---------- the command line ----------

test('the program explains its commands, and names an unknown argument before pointing to the help', async () => {
  const help = await run(program, process.env, '--help');
  assert.equal(help.code, 0);
  for (const command of ['install', 'check', 'uninstall', 'call', 'mcp']) assert.match(help.out, new RegExp(`^  ${command}\\b.* {2,}\\S`, 'm'));
  const wrong = await run(program, process.env, 'instal');
  assert.equal(wrong.code, 2);
  assert.equal(wrong.out.trim(), 'Unknown argument: instal. Run easy-computer-use --help for the commands.');
  const flag = await run(program, process.env, 'check', '--update');
  assert.equal(flag.code, 2);
  assert.match(flag.out, /^Unknown argument: --update\./);
});

test('call makes one tool call through the installed copy, as the agent its shell belongs to', async () => {
  const t = installEnv();
  const missing = await run(program, t.env, 'call', 'status');
  assert.equal(missing.code, 1);
  assert.match(missing.out, /is not installed in/);
  assert.equal((await install(t)).code, 0);
  const listed = await run(t.exe, t.env, 'call', 'list_windows');
  assert.equal(listed.code, 0, listed.out);
  const wrong = await run(t.exe, t.env, 'call', 'list_windows', 'nope=1');
  assert.equal(wrong.code, 2);
  assert.match(wrong.out, /list_windows has no argument named nope/);
  assert.match((await run(t.exe, t.env, 'call')).out, /^status: /m);
});
