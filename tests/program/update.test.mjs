// The automatic update, against a local stand-in for GitHub
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { join } from 'node:path';
import { test } from 'node:test';
import { Client, program } from './fakes.mjs';
import { agentOn, httpServers, install, installEnv, readJson, release, run, serverPid, sleep, system, until, versionOf, waiting } from './installs.mjs';



const ASSET = `easy-computer-use-windows-${process.arch}.exe`;
// A local stand-in for GitHub: the latest release, this system's program in it, and its checksums
async function fakeGitHub(t, { version, holds = version, sum }) {
  const bytes = readFileSync(release(holds));
  const hits = [];
  const server = createServer((req, res) => {
    hits.push(req.url);
    const base = `http://127.0.0.1:${server.address().port}`;
    if (req.url === '/latest') res.end(JSON.stringify({ tag_name: `v${version}`, assets: [ASSET, 'SHA256SUMS'].map(name => ({ name, browser_download_url: `${base}/${name}` })) }));
    else if (req.url === '/SHA256SUMS') res.end(`${sum ?? createHash('sha256').update(bytes).digest('hex')}  ${ASSET}\n`);
    else if (req.url === `/${ASSET}`) res.end(bytes);
    else { res.statusCode = 404; res.end(); }
  });
  httpServers.push(server);
  await new Promise(done => server.listen(0, '127.0.0.1', done));
  return { hits, env: { ECU_UPDATE: 'on', ECU_UPDATE_SOURCE: `http://127.0.0.1:${server.address().port}` } };
}

test('the installed server finds a newer release, installs it when idle and restarts, and a running session goes on', async () => {
  const t = installEnv();
  const github = await fakeGitHub(t, { version: '3.0.1' });
  Object.assign(t.env, github.env);
  assert.equal((await install(t)).code, 0);
  const client = await agentOn(t);
  // A call still running when the update is ready holds it back until the call returns
  let returned;
  waiting(client, 20).then(() => { returned = Date.now(); });
  await until('the update to install', 60000, () => versionOf(t.exe) === '3.0.1');
  assert.ok(returned, 'the program changed while a call was still running');
  const status = await until('the new server', 20000, async () => { const s = (await client.call('status')).structuredContent; return s?.version === '3.0.1' && s; });
  await until('the install to finish', 30000, () => /Installed 3\.0\.1 in .*, replacing 3\.0\.0\./.test(readFileSync(join(t.state, 'update.log'), 'utf8')));
  assert.equal(status.update.error, null);
  assert.deepEqual(github.hits.slice(0, 3), ['/latest', '/SHA256SUMS', `/${ASSET}`]);
  client.kill();
});

test('a download that fails its checksum, or holds another version than the release names, is refused and named, and the installed copy stays', async () => {
  for (const [options, said] of [[{ sum: 'a'.repeat(64) }, /The download of 3\.0\.1 does not match its checksum, so it was not installed\./], [{ holds: '3.0.0' }, /The download holds 3\.0\.0, not 3\.0\.1, so it was not installed\./]]) {
    const t = installEnv();
    const github = await fakeGitHub(t, { version: '3.0.1', ...options });
    Object.assign(t.env, github.env);
    assert.equal((await install(t)).code, 0);
    const client = await agentOn(t);
    const pid = serverPid(t);
    await until('the failure to show', 30000, async () => said.test((await client.call('status')).structuredContent.update.error));
    assert.equal(serverPid(t), pid, 'the server kept running');
    assert.equal(versionOf(t.exe), '3.0.0');
      assert.match((await run(t.exe, t.env, 'check')).out, /The last automatic update failed/);
    client.kill();
  }
});

test('before the first release is out, a check finds nothing newer and reports no failure', async () => {
  const t = installEnv();
  const github = await fakeGitHub(t, { version: '3.0.0' });
  Object.assign(t.env, github.env, { ECU_UPDATE_SOURCE: `${github.env.ECU_UPDATE_SOURCE}/none` });
  assert.equal((await install(t)).code, 0);
  const client = new Client(t.env, t.exe);
  await client.init();
  await client.call('status');
  await until('the check', 20000, () => readJson(join(t.state, 'update.json'))?.checked && github.hits.length);
  assert.equal(readJson(join(t.state, 'update.json')).error, undefined);
  assert.equal((await client.call('status')).structuredContent.update.error, null);
  client.kill();
});

test('a check that finds the installed version current keeps a failed install on record', async () => {
  const t = installEnv();
  const github = await fakeGitHub(t, { version: '3.0.0' });
  Object.assign(t.env, github.env);
  assert.equal((await install(t)).code, 0);
  writeFileSync(join(t.state, 'update.json'), JSON.stringify({ error: 'The install of 3.0.0 did not pass.', failed: '3.0.0', failedAt: Date.now() }));
  const client = new Client(t.env, t.exe);
  await client.init();
  await client.call('status'); // starts the installed server, which checks shortly after
  await until('the check', 20000, () => readJson(join(t.state, 'update.json'))?.latest === '3.0.0');
  assert.equal(readJson(join(t.state, 'update.json')).failed, '3.0.0');
  assert.equal((await client.call('status')).structuredContent.update.error, 'The install of 3.0.0 did not pass.');
  client.kill();
});

test('a server that is not the installed copy never looks for an update', async () => {
  const t = installEnv();
  const github = await fakeGitHub(t, { version: '9.0.0' });
  const env = { ...t.env, ...github.env };
  const client = new Client(env);
  await client.init();
  assert.ok(!(await client.call('status')).isError);
  await sleep(5000); // past the first check an installed server makes
  assert.deepEqual(github.hits, []);
  client.kill();
});
