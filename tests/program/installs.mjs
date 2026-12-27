// What the tests of installing and updating share: a state folder of their own each (with a space in its path), with fake claude, codex and
// opencode commands first on a PATH that holds no real ones, and settings folders of its own. A copy of the program plays another
// release by the version written at its end, which only a debug build reads.
import assert from 'node:assert/strict';
import { execFile, spawnSync } from 'node:child_process';
import { appendFileSync, copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { after } from 'node:test';
import { fileURLToPath } from 'node:url';
import { Client, program, removeTestDirs, started as running, testEnv } from './fakes.mjs';

const here = dirname(fileURLToPath(import.meta.url));
export const system = process.env.SystemRoot ?? 'C:\\Windows';
export const NAME = 'easy-computer-use.exe';
export const sleep = ms => new Promise(r => setTimeout(r, ms));
export const alive = pid => { try { process.kill(pid, 0); return true; } catch { return false; } };
const envs = [];
export const httpServers = [];

after(async () => {
  for (const thing of running) { try { thing.kill(); } catch {} }
  for (const env of envs) {
    try { process.kill(JSON.parse(readFileSync(join(env.ECU_STATE_DIR, 'server.json'), 'utf8')).pid); } catch {}
  }
  for (const server of httpServers) server.close();
  await sleep(500); // the processes let go of their logs and state
  removeTestDirs();
});

export const CODEX_CONFIG = [
  '# my settings',
  'model = "gpt"',
  '',
  '[mcp_servers.other]',
  'command = "other.exe"',
  '',
  '[profiles.work]',
  'model = "other"',
  '',
].join('\r\n');

export function installEnv(extra = {}) {
  const { dir, env } = testEnv();
  const bin = join(dir, 'bin');
  mkdirSync(bin);
  for (const tool of ['claude', 'codex', 'opencode']) writeFileSync(join(bin, `${tool}.cmd`), `@"${process.execPath}" "${join(here, 'fake-cli.mjs')}" ${tool} %*\r\n`);
  const codexHome = join(dir, 'codex');
  mkdirSync(codexHome);
  writeFileSync(join(codexHome, 'config.toml'), CODEX_CONFIG);
  const state = join(dir, 'app data', 'easy-computer-use');
  const full = {
    ...env,
    ECU_STATE_DIR: state,
    // No folder that could hold the real claude or codex
    PATH: [bin, dirname(process.execPath), join(system, 'System32'), system, join(system, 'System32', 'WindowsPowerShell', 'v1.0')].join(';'),
    CODEX_HOME: codexHome,
    XDG_CONFIG_HOME: join(dir, 'settings'),
    USERPROFILE: join(dir, 'home'),
    ECU_FAKE_CLI_STORE: join(dir, 'cli.json'),
    ...extra,
  };
  envs.push(full);
  const app = join(state, 'app');
  return { dir, env: full, state, app, exe: join(app, NAME), codexFile: join(codexHome, 'config.toml'), openCodeFile: join(dir, 'settings', 'opencode', 'opencode.json') };
}

// A copy of the program that says it is another version
export function copyAt(dir, version) {
  const file = join(dir, `release-${version}`, NAME);
  if (!existsSync(file)) {
    mkdirSync(dirname(file), { recursive: true });
    copyFileSync(program, file);
    appendFileSync(file, `ecu-test-version:${version}`.padEnd(40));
  }
  return file;
}
let shared;
export const release = version => copyAt(shared ??= testEnv().dir, version);
export const run = (file, env, ...args) => new Promise(resolve => execFile(file, args, { env, windowsHide: true, timeout: 240000 },
  (error, stdout, stderr) => resolve({ code: error ? error.code : 0, out: String(stdout) + String(stderr) })));
export const install = (t, version = '3.0.0', env = t.env, ...args) => run(release(version), env, 'install', ...args);

export const versionOf = file => (existsSync(file) ? spawnSync(file, ['--version'], { encoding: 'utf8' }).stdout.trim().split(' ').at(-1) : undefined);
export const readJson = file => { try { return JSON.parse(readFileSync(file, 'utf8')); } catch { return undefined; } };
export const aside = t => readdirSync(t.app).filter(name => /\.(old|new)-/.test(name));
export const cli = t => readJson(t.env.ECU_FAKE_CLI_STORE) ?? { claude: {}, calls: [] };
export const serverPid = t => readJson(join(t.state, 'server.json')).pid;

export async function until(what, ms, check) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(200)) { const v = await check(); if (v) return v; }
  assert.fail(`timed out waiting for ${what}`);
}

// An agent on the installed program, with its server running
export async function agentOn(t) {
  const client = new Client(t.env, t.exe);
  await client.init();
  await until('the server', 15000, async () => (await client.call('status')).structuredContent?.server?.pid);
  return client;
}
// A call that takes this long
export const waiting = (client, seconds) => client.call('wait_for', { opens: "a window nobody will ever open", timeout_s: seconds });
