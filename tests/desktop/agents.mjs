// Several agents at once: two that open the same program get a window each, a window that was just worked in can be brought forward
// and stays there, one that is out of sight for a step stays in the list, and an opened program gets the user's folder and variables.
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { Client, testEnv, text } from '../program/fakes.mjs';
import { built, done, folder, helper, page, sleep, target, until } from './desk.mjs';
const { env } = testEnv(), out = {}, a = new Client(env), b = new Client(env);
await Promise.all([a.init(), b.init()]);
const desk = helper('app 1', env); await desk.ready;
const mine = [];
try {
  const cover = await target(desk, 'forms', 'Ecu Cover', 260, 160);
  const list = async (agent) => (await agent.call('list_windows')).structuredContent.windows;
  // The first look through the apps, by both at once
  let began = performance.now();
  out.firstApps = (await Promise.all([a, b].map((agent, n) => agent.call('open_app', { name: `no such app ${n}` })))).map((r) => text(r).split(':')[0]);
  out.firstAppsMs = Math.round(performance.now() - began); began = performance.now();
  await a.call('open_app', { name: 'no such app 3' }); out.laterAppsMs = Math.round(performance.now() - began);

  out.pairs = [];
  for (let n = 0; n < 3; n++) {
    const open = (agent, who) => agent.call('open_app', { name: built('Target'), arguments: ['forms', join(folder, `${who}${n}.jsonl`), `Ecu ${who}${n}`, String(300 + 40 * n), '220'], new_window: true });
    const answers = await Promise.all([open(a, 'A'), open(b, 'B')]);
    const got = answers.map((r) => r.structuredContent.window), now = await list(a);
    mine.push(...got);
    out.pairs.push(got.map((w) => now.find((x) => x.window === w)?.title));
  }
  const [window] = mine;
  out.front = [];
  for (let n = 0; n < 4; n++) {
    await desk.ask('front.show', { hwnd: cover.hwnd }).catch(() => {});
    await a.call('click', { window, text: 'Save' });
    const said = text(await a.call('manage_window', { window, action: 'front' }));
    const state = async () => (await list(a)).find((w) => w.window === window).state.includes('front');
    const now = await state(); await sleep(1800);
    out.front.push([/in front now/.test(said), now, await state()]);
  }
  const p = await page(desk, { size: [500, 400] }); await sleep(800);
  await desk.ask('test.over', { hwnd: cover.hwnd, on: true });
  const listed = async () => (await list(b)).some((w) => w.title === 'Ecu Page');
  const before = await listed(), step = desk.request('test.unseen', { hwnd: p.hwnd, ms: 1500 }); await sleep(700);
  out.listedDuringStep = [before, await listed()]; await step; out.listedDuringStep.push(await listed());

  const bat = join(folder, 'env.cmd'), seen = join(folder, 'env.txt');
  writeFileSync(bat, `@cd > "${seen}"\r\n@set >> "${seen}"\r\n`);
  await a.call('open_app', { name: bat }); await until(() => existsSync(seen), 5000); await sleep(400);
  const [cwd, ...vars] = readFileSync(seen, 'utf8').split(/\r?\n/), has = new Set(vars.map((v) => v.split('=')[0].toUpperCase()));
  const want = execFileSync('powershell.exe', ['-NoProfile', '-Command', "[Environment]::GetEnvironmentVariables('User').Keys + [Environment]::GetEnvironmentVariables('Machine').Keys"], { encoding: 'utf8' }).split(/\r?\n/).filter(Boolean);
  out.startsInTheUsersFolder = cwd.toLowerCase() === homedir().toLowerCase();
  out.missingVariables = want.filter((v) => !has.has(v.toUpperCase())).length;
} catch (error) { out.error = error.stack; }
for (const window of mine) if (window) await a.call('manage_window', { window, action: 'close' });
a.kill(); b.kill();
console.log(JSON.stringify(out));
await done();
process.exit(0);
