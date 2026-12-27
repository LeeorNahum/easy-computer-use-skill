// The lock that Easy Browser Use shares, made by a helper with administrator rights, as every one has where Windows gives them to all
// programs. A program without them has to be able to take it, and the helper has to wait meanwhile.
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { program, testEnv } from '../program/fakes.mjs';
import { done, folder, helper, sleep, target, until } from './desk.mjs';
const out = {}, lock = "'Local\\easy-browser-use-helper-desktop'";
const shell = (script) => execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', script], { encoding: 'utf8', windowsHide: true, timeout: 30_000 }).trim();
const there = () => shell(`try { [Threading.Mutex]::OpenExisting(${lock}).Dispose(); 'there' } catch [Threading.WaitHandleCannotBeOpenedException] { 'absent' } catch { $_.Exception.GetType().Name }`);
try {
  const desk = helper(); await desk.ready;
  const w = await target(desk, 'forms', 'Ecu Lock', 230, 150);
  out.before = there();
  const script = join(folder, 'above.mjs'), said = join(folder, 'above.txt'), go = join(folder, 'go');
  const input = { type: 'request', id: 'x', op: 'front.input', params: { timeoutMs: 15000, hwnd: w.hwnd, steps: [{ click: 'left', at: [w.rect[0] + 60, w.rect[1] + 80] }, { text: 'one' }] } };
  writeFileSync(script, `import { spawn } from 'node:child_process'; import { appendFileSync, existsSync } from 'node:fs';
const h = spawn(${JSON.stringify(program)}, ['helper', '--for', 'front'], { env: { ...process.env, ECU_STATE_DIR: ${JSON.stringify(testEnv().env.ECU_STATE_DIR)} }, stdio: ['pipe', 'pipe', 'ignore'] });
h.stdout.on('data', (d) => appendFileSync(${JSON.stringify(said)}, d)); h.on('exit', () => process.exit());
h.stdin.write(JSON.stringify({ type: 'request', id: 'ready', op: 'front.ready', params: { timeoutMs: 5000 } }) + '\\n');
let sent = false; setInterval(() => { if (!sent && existsSync(${JSON.stringify(go)})) { sent = true; h.stdin.write(${JSON.stringify(`${JSON.stringify(input)}\n`)}); } }, 20); setTimeout(() => h.stdin.end(), 40_000);`);
  shell(`Start-Process -Verb RunAs -WindowStyle Hidden -FilePath '${process.execPath}' -ArgumentList '"${script}"'`);
  await until(() => existsSync(said) && readFileSync(said, 'utf8').includes('"id":"ready"'), 20_000, 50);
  out.made = there();
  // A program without those rights holds it for three seconds
  const other = spawn('powershell.exe', ['-NoProfile', '-Command', `$m = New-Object Threading.Mutex($false, ${lock}); 'took ' + $m.WaitOne(2000); Start-Sleep 3; $m.ReleaseMutex(); $m.Dispose()`], { windowsHide: true });
  let told = ''; other.stdout.on('data', (d) => { told += d; }); other.stderr.on('data', (d) => { told += d; });
  await until(() => told, 15_000, 20); out.other = told.trim().slice(0, 200);
  const typed = () => w.got().filter((e) => e.got === 'text').at(-1)?.detail ?? ''; writeFileSync(go, '');
  const began = Date.now(); await sleep(1500); out.arrivedWhileHeld = typed();
  await until(() => typed() === 'one', 10_000, 20); out.arrived = typed(); out.afterMs = Date.now() - began;
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
