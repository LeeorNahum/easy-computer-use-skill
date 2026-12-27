// Two windows of one program: what is typed for one never goes to the other when that comes forward in the middle.
import { spawn } from 'node:child_process';
import { join } from 'node:path';
import { writeFileSync } from 'node:fs';
import { done, folder, helper, sleep, until, watcher } from './desk.mjs';
const out = { tries: [] };
const front = helper('front'), app = helper('app 1'); await front.ready; await app.ready;
try {
  const script = join(folder, 'twin.ps1');
  writeFileSync(script, `Add-Type -AssemblyName System.Windows.Forms
$first = New-Object Windows.Forms.Form; $first.Show(); $first.Close() # the first window of a hidden start is hidden too
$all = 'A','B' | ForEach-Object { $f = New-Object Windows.Forms.Form; $f.Text = "Ecu Twin $_"; $f.StartPosition = 'Manual'; $f.Left = 200 + 420 * [int]($_ -eq 'B'); $f.Top = 200; $f.Width = 400; $f.Height = 300
  $t = New-Object Windows.Forms.TextBox; $t.Multiline = $true; $t.Dock = 'Fill'; $t.Name = $_; $f.Controls.Add($t); $f }
$all[1].Show(); [Windows.Forms.Application]::Run($all[0])`);
  const child = spawn('powershell.exe', ['-NoProfile', '-STA', '-ExecutionPolicy', 'Bypass', '-File', script], { stdio: 'ignore', windowsHide: true });
  const [a, b] = await Promise.all(['A', 'B'].map((n) => until(async () => (await app.ask('test.find', { title: `Ecu Twin ${n}` }))[0], 25_000, 200)));
  const holds = async (w) => ((await app.ask('ui.read', { hwnd: w.hwnd })).nodes.find((n) => n.value !== undefined)?.value ?? '').length;
  let hadA = 0, hadB = 0;
  for (let i = 0; i < 3; i++) {
    await sleep(900);
    const typing = front.request('front.input', { hwnd: a.hwnd, steps: [{ text: 'x'.repeat(1500) }] });
    await sleep(250 + 60 * i);
    // B comes forward the way a program raises a window of its own
    await app.ask('test.show', { hwnd: b.hwnd, how: 6 }); await app.ask('test.show', { hwnd: b.hwnd, how: 9 });
    const r = await typing; await sleep(400);
    const [inA, inB] = [await holds(a), await holds(b)];
    out.tries.push({ a: inA - hadA, b: inB - hadB, ok: r.ok, ...(r.ok ? { state: r.result.state, ...r.result.input } : { code: r.error.code, message: r.error.message, unsure: !!r.error.data?.outcomeUnknown }) });
    [hadA, hadB] = [inA, inB];
  }
  child.kill();
} catch (error) { out.error = error.stack; }
console.log(JSON.stringify(out, null, 1));
await done();
process.exit(0);
