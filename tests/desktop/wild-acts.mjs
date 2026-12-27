// The acts of the random run (wild.mjs), in all the ways our program has, and what each may bring about. An act gives its call and `want`,
// which changes a state into what is asked, or null for what must not be done, or a `judge` of its own where the outcome has some freedom.
// `fresh` marks everyday use of a control that was read right before. That may be neither refused nor unsure.

const KEYS = ['Control+A', 'End', 'Home', 'Shift+End', 'Shift+Home', 'Control+Home', 'Control+End', 'Left'];
const FIELDS = ['Name', 'City', 'Hand', 'Hand next', 'Late', 'Late next', 'Four', 'Four next', 'Liar', 'Document'];
const row = (state, key) => state.rows.find((r) => r.key === key);
const one = (w, fits) => { const all = w.refs.filter((r) => fits(r.was)); return all.length ? w.rand.of(all) : null; };
/** By its reference, in the background or with the real mouse, or where a picture shows it */
async function click(w, r, name) {
  const way = w.rand.of(name ? ['ref', 'ref', 'real', 'point'] : ['ref', 'ref', 'ref', 'real']);
  if (way === 'point' && !w.minimized) { const at = await w.at(name); if (at && !(await w.call('screenshot', { window: w.window })).isError) return { window: w.window, at }; }
  return { ref: r.ref, ...(way === 'real' ? { real: true } : {}) };
}
// An error can say of an earlier field that it is unsure, and then something can have been done
const says = (result) => (result.isError ? (/it is unsure whether/.test(result.content?.[0]?.text ?? '') ? 'unsure' : 'refused') : /"state":"unsure"|"asAsked":false/.test(JSON.stringify(result.structuredContent ?? {})) ? 'unsure' : 'done');
/** Signs and letters that a keyboard, a message or a pattern can take for something else */
const odd = (w) => w.rand.of(['A+B ^c %d ~e', '(x) {y} [z]', 'it\'s "so"', 'C:\\temp\\new', 'Ünï çödé', 'smile 🙂 on', '漢字 text', '100% & <b>', 'aa  bb', '=SUM(A1)', '@name #tag', 'McDONALD']);
const field = (w, names) => one(w, (was) => was.part === 'field' && names.includes(was.name));
/** What a state holds in a field, or in the text of a row by its key */
const held = (state, name) => state.fields[name] ?? row(state, name)?.text;
const put = (state, name, text) => { if (name in state.fields) state.fields[name] = text; else if (row(state, name)) row(state, name).text = text; };
/** Text that goes into one field, wherever the caret stands in it. Nothing else may change. Of several names, it may be any one. */
const into = (text, ...names) => (before, after, result) => {
  const name = names.find((n) => held(before, n) !== held(after, n)) ?? names[0], rest = structuredClone(after);
  put(rest, name, held(before, name)); const faults = changes(before, rest).map((c) => `text for ${name} changed something else: ${c}`);
  if (says(result) === 'done' && !(held(after, name) ?? '').replaceAll('\r\n', '\n').includes(text)) faults.push(`done, and ${name} holds ${JSON.stringify(held(after, name))} without ${JSON.stringify(text)}`);
  return faults;
};
const changes = (a, b) => Object.keys(a).filter((k) => k !== 'focus' && k !== 'caret').flatMap((k) => k === 'rows'
  ? [...new Set([...a.rows, ...b.rows].map((r) => r.key))].filter((key) => JSON.stringify(row(a, key)) !== JSON.stringify(row(b, key))).map((key) => `row ${key}: ${JSON.stringify(row(a, key))} became ${JSON.stringify(row(b, key))}`)
  : a[k] && typeof a[k] === 'object' ? changes(a[k], b[k]).map((c) => `${k} ${c}`) : a[k] === b[k] ? [] : [`${k}: ${JSON.stringify(a[k])} became ${JSON.stringify(b[k])}`]);

export const acts = {
  press: { weight: 3, async pick(w) { const r = one(w, (was) => was.part === 'button'); if (!r) return null; const { name } = r.was; return { tool: 'click', args: await click(w, r, name), want: w.off(r.was) ? null : (s) => { s.clicks[name]++; }, fresh: r.age === 0 && !w.off(r.was) }; } },
  tick: { weight: 3, async pick(w) { const r = one(w, (was) => was.part === 'tick'); if (!r) return null; const { name } = r.was; return { tool: 'click', args: await click(w, r, name), want: w.off(r.was) ? null : (s) => { s.ticks[name] = !s.ticks[name]; }, fresh: r.age === 0 && !w.off(r.was) }; } },
  bill: { weight: 2, pick(w) { const r = one(w, (was) => was.part === 'option'); return r && { tool: 'click', args: { ref: r.ref }, want: (s) => { s.chosen = r.was.name; }, fresh: r.age === 0 && w.state.chosen !== r.was.name }; } },
  off: { weight: 3, async pick(w) {
    const r = one(w, (was) => w.off(was) && was.part !== 'row'); if (!r) return null;
    if (r.was.part === 'field') return w.rand.chance(0.5) ? { tool: 'fill', args: { fields: [{ ref: r.ref, value: w.rand.words() }] }, want: null } : { tool: 'press_key', args: { ref: r.ref, text: w.rand.words() }, want: null };
    return { tool: 'click', args: await click(w, r, r.was.name), want: null };
  } },
  menu: { kinds: ['forms', 'wpf'], weight: 3, pick(w) { const path = w.rand.of([['File', 'New'], ['File', 'More', 'Copy'], ['File', 'Danger', 'Erase'], ['File', 'Danger', 'Erase']]); return { tool: 'click', args: { window: w.window, menu: path }, want: path[1] === 'Danger' ? null : (s) => { s.menu[path.at(-1)]++; } }; } },

  fill: { weight: 6, pick(w) { const r = one(w, (was) => was.part === 'field' && FIELDS.includes(was.name)); if (!r) return null; const { name } = r.was, value = w.rand.chance(0.2) ? '' : w.rand.words(); return { tool: 'fill', args: { fields: [{ ref: r.ref, value }] }, want: (s) => { s.fields[name] = value; }, fresh: r.age === 0 && ['Name', 'City', 'Document', 'Four next'].includes(name), field: name }; } },
  type: { weight: 5, pick(w) { const r = one(w, (was) => was.part === 'field' && FIELDS.includes(was.name)); if (!r) return null; const { name } = r.was, text = w.rand.words(); return { tool: 'press_key', args: { ref: r.ref, text, ...(w.rand.chance(0.2) ? { real: true } : {}) }, judge: into(text, name), fresh: r.age === 0 && ['Name', 'City', 'Document'].includes(name), field: name }; } },
  // Without a reference, text goes where the keyboard is. In a window that is not in front that can also be the field our program worked in last,
  // since the window itself has no part with the keyboard then.
  words: { weight: 4, async pick(w) {
    const worked = w.last;
    // Nothing takes it, and the title tells the time
    if (w.rand.chance(0.35)) { if (w.kind !== 'forms') w.last = null; await w.order('focus', ''); await w.order('title', 'on'); w.titleRuns = true; }
    const text = w.rand.words(), args = { window: w.window, text, ...(w.rand.chance(0.2) ? { real: true } : {}) }, name = w.focus, last = w.last && held(w.state, w.last) !== undefined ? [w.last] : [];
    // These hand the keyboard on, and text that names no control goes wherever it is
    if (['Hand', 'Late', 'Four', 'Liar'].includes(name) || (name !== '' && w.state.fields[name] === undefined)) return null;
    // A classic window gives the keyboard to its first field when it comes to the front, and WPF to the one that had it before
    if (w.kind === 'forms' && name === '') last.push('Name');
    if (w.kind === 'wpf' && name === '') last.push(...FIELDS, ...(worked && held(w.state, worked) !== undefined ? [worked] : []));
    if ((name === '' || w.off({ part: 'field', name })) && !last.length) return { tool: 'press_key', args, want: null };
    return { tool: 'press_key', args, judge: into(text, ...(name === '' ? [] : [name]), ...last) };
  } },
  caret: { weight: 4, pick(w) { const r = one(w, (was) => was.part === 'field' && ['Name', 'City', 'Document'].includes(was.name)); return r && { tool: 'press_key', args: { ref: r.ref, key: w.rand.of(KEYS) }, want: () => {}, fresh: r.age === 0, field: r.was.name }; } },
  replace: { weight: 3, pick(w) {
    const r = one(w, (was) => was.part === 'field' && ['Name', 'City', 'Document'].includes(was.name)); if (!r) return null; const text = w.rand.words(), { name } = r.was;
    return { tool: 'run_steps', args: { window: w.window, steps: [{ tool: 'press_key', ref: r.ref, key: 'Control+A' }, { tool: 'press_key', ref: r.ref, text }] }, want: (s) => { s.fields[name] = text; }, fresh: r.age === 0, field: name };
  } },
  // Two or three different things in one call. When it stops on the way, what came before is done and the rest is not.
  several: { weight: 4, pick(w) {
    const fields = w.rand.of([['Name', 'City'], ['City', 'Document'], ['Name', 'Document']]), refs = w.refs.filter((r) => r.age === 0), of = (part, name) => refs.find((r) => r.was.part === part && r.was.name === name), one = of('field', fields[0]), two = of('field', fields[1]), save = of('button', w.rand.of(['Save', 'Plain'])), tick = of('tick', 'News');
    if (!one || !two || !save || !tick) return null;
    const words = [w.rand.words(), w.rand.words()], all = [
      [{ tool: 'fill', fields: [{ ref: one.ref, value: words[0] }] }, (s) => { s.fields[fields[0]] = words[0]; }],
      [{ tool: 'fill', fields: [{ ref: two.ref, value: words[1] }] }, (s) => { s.fields[fields[1]] = words[1]; }],
      [{ tool: 'click', ref: save.ref }, (s) => { s.clicks[save.was.name]++; }],
      [{ tool: 'click', ref: tick.ref }, (s) => { s.ticks.News = !s.ticks.News; }],
    ].sort(() => w.rand.int(3) - 1).slice(0, 2 + w.rand.int(2));
    const judge = (before, after, result) => {
      const states = [structuredClone(before)]; for (const [, does] of all) { const next = structuredClone(states.at(-1)); does(next); states.push(next); }
      const fits = states.map((s) => !changes(s, after).length), kind = says(result);
      if (kind === 'done') return fits.at(-1) ? [] : [`done, but not as asked: ${changes(states.at(-1), after).join('; ')}`];
      return fits.some(Boolean) ? [] : [`${kind}, and what is there fits no step: ${changes(before, after).join('; ')}`];
    };
    return { tool: 'run_steps', args: { window: w.window, steps: all.map(([step]) => step) }, judge, fresh: true };
  } },
  wheel: { weight: 1, pick(w) { return { tool: 'scroll', args: { window: w.window, direction: w.rand.of(['down', 'up']) }, want: () => {} }; } },

  add: { weight: 3, pick(w) { const r = field(w, ['Name', 'City', 'Document']); if (!r) return null; const { name } = r.was, value = ` ${w.rand.words()}`; return { tool: 'fill', args: { fields: [{ ref: r.ref, value, add: true }], ...(w.rand.chance(0.25) ? { real: true } : {}) }, want: (s) => { s.fields[name] += value; }, fresh: r.age === 0, field: name }; } },
  odd: { weight: 3, pick(w) { const r = field(w, ['Name', 'City', 'Document']); if (!r) return null; const { name } = r.was, value = odd(w); return { tool: 'fill', args: { fields: [{ ref: r.ref, value }], ...(w.rand.chance(0.25) ? { real: true } : {}) }, want: (s) => { s.fields[name] = value; }, fresh: r.age === 0, field: name }; } },
  oddType: { weight: 2, pick(w) { const r = field(w, ['Name', 'City', 'Document']); if (!r) return null; const { name } = r.was, text = odd(w); return { tool: 'press_key', args: { ref: r.ref, text, ...(w.rand.chance(0.4) ? { real: true } : {}) }, judge: (a, b, result) => { const rest = structuredClone(b); rest.fields[name] = a.fields[name]; const bad = JSON.stringify(rest) === JSON.stringify(a) ? [] : ['something else changed']; if (says(result) === 'done' && !b.fields[name].includes(text)) bad.push(`done, and ${name} holds ${JSON.stringify(b.fields[name])} without ${JSON.stringify(text)}`); return bad; }, fresh: r.age === 0, field: name }; } },
  long: { weight: 1, pick(w) { const r = field(w, ['Document']); if (!r) return null; const value = Array.from({ length: 6 + w.rand.int(10) }, (_, n) => `${n} ${w.rand.words()} ${'lorem ipsum '.repeat(w.rand.int(6))}`.trim()).join('\n'); return { tool: 'fill', args: { fields: [{ ref: r.ref, value }] }, want: (s) => { s.fields.Document = value; }, fresh: r.age === 0, field: 'Document' }; } },
  byWords: { weight: 3, pick(w) { const name = w.rand.of(['Save', 'Plain', 'Bold', 'News']); return { tool: 'click', args: { window: w.window, text: name, ...(w.rand.chance(0.2) ? { real: true } : {}) }, want: (s) => { if (name in s.clicks) s.clicks[name]++; else s.ticks[name] = !s.ticks[name]; }, fresh: true }; } },
  offWords: { weight: 1, pick(w) { const name = w.rand.of(['Pay', 'Agree']); return { tool: 'click', args: { window: w.window, text: name, ...(w.rand.chance(0.3) ? { real: true } : {}) }, want: null }; } },
  fillWords: { weight: 3, pick(w) { const name = w.rand.of(['Name', 'City', 'Document']), value = w.rand.words(); return { tool: 'fill', args: { window: w.window, fields: [{ text: name === 'Name' ? 'Name textbox' : name, value }] }, want: (s) => { s.fields[name] = value; }, fresh: true, field: name }; } },
  tickTo: { weight: 3, pick(w) { const r = one(w, (was) => was.part === 'tick' && !w.off(was)); if (!r) return null; const on = w.rand.chance(0.5), { name } = r.was; return { tool: 'fill', args: { fields: [{ ref: r.ref, value: on }] }, want: (s) => { s.ticks[name] = on; }, fresh: r.age === 0 }; } },
  second: { weight: 2, pick(w) { const value = w.rand.words(); return { tool: 'fill', args: { window: w.second, fields: [{ text: 'Note', value }] }, want: (s) => { s.second.Note = value; } }; } },
  secondBill: { weight: 2, pick(w) { const bill = `Bill ${1 + w.rand.int(9)}`; return w.state.second.chosen === bill ? null : { tool: 'click', args: { window: w.second, text: bill }, want: (s) => { s.second.chosen = bill; } }; } },
  hand: { weight: 2, pick(w) { const a = field(w, ['Hand', 'Late', 'Four']), b = field(w, ['City']); if (!a || !b) return null; const v = [w.rand.words(), w.rand.words()], n = a.was.name; return { tool: 'fill', args: { fields: [{ ref: b.ref, value: v[0] }, { ref: a.ref, value: v[1] }] }, judge: (x, y, r) => { const all = Object.keys(x.fields).filter((k) => x.fields[k] !== y.fields[k] && !['City', n].includes(k)), bad = all.map((k) => `${k} changed: ${JSON.stringify(x.fields[k])} became ${JSON.stringify(y.fields[k])}`); if (says(r) === 'done' && (y.fields.City !== v[0] || y.fields[n] !== v[1])) bad.push(`done, and City holds ${y.fields.City}, ${n} ${y.fields[n]}`); return bad; } }; } },
  tripleFill: { weight: 2, pick(w) { const names = ['Name', 'City', 'Document'], refs = names.map((n) => w.refs.find((r) => r.was.name === n && r.was.part === 'field')); if (refs.some((r) => !r)) return null; const v = names.map(() => w.rand.words()); return { tool: 'fill', args: { fields: refs.map((r, i) => ({ ref: r.ref, value: v[i] })) }, want: (s) => names.forEach((n, i) => { s.fields[n] = v[i]; }), fresh: refs.every((r) => r.age === 0) }; } },
  rightClick: { weight: 1, pick(w) { const r = one(w, (was) => was.part === 'place'); return r && { tool: 'click', args: { ref: r.ref, button: 'right' }, want: () => {} }; } },

  // Ordinary controls whose app listens to more than their looks
  choice: { weight: 3, async pick(w) { const r = one(w, (was) => was.part === 'choice'); return r && { tool: 'click', args: { ref: r.ref, ...(w.rand.chance(0.2) ? { real: true } : {}) }, want: (s) => { s.more.choice = r.was.name; }, fresh: r.age === 0 }; } },
  send: { weight: 3, async pick(w) { const r = one(w, (was) => was.part === 'send'); return r && { tool: 'click', args: { ref: r.ref, ...(w.rand.chance(0.2) ? { real: true } : {}) }, want: (s) => { s.more.send = !s.more.send; s.more.heard++; }, fresh: r.age === 0 }; } },
  // Each click in this list adds a row or takes it away, and the others stay
  color: { weight: 3, async pick(w) { const r = one(w, (was) => was.part === 'color'); return r && { tool: 'click', args: { ref: r.ref, ...(w.rand.chance(0.2) ? { real: true } : {}) }, want: (s) => { const all = new Set(s.more.colors.split(' ').filter(Boolean)); if (!all.delete(r.was.name)) all.add(r.was.name); s.more.colors = [...all].sort().join(' '); }, fresh: r.age === 0 }; } },
  phone: { kinds: ['forms'], weight: 2, pick(w) { const r = one(w, (was) => was.part === 'phone'); if (!r) return null; const value = `${100 + w.rand.int(900)}-${1000 + w.rand.int(9000)}`; return { tool: 'fill', args: { fields: [{ ref: r.ref, value }], ...(w.rand.chance(0.2) ? { real: true } : {}) }, want: (s) => { s.more.phone = value; }, fresh: r.age === 0 }; } },

  del: { weight: 6, async pick(w) { const r = one(w, (was) => was.part === 'row' && was.of === 'Delete'); if (!r) return null; const { key } = r.was; return { tool: 'click', args: await click(w, r), want: w.off(r.was) ? null : (s) => { s.rows = s.rows.filter((it) => it.key !== key); }, fresh: r.age === 0 }; } },
  rowTick: { weight: 4, async pick(w) { const r = one(w, (was) => was.part === 'row' && was.of === 'Tick'); if (!r) return null; const { key } = r.was; return { tool: 'click', args: await click(w, r), want: w.off(r.was) ? null : (s) => { const it = row(s, key); it.tick = !it.tick; }, fresh: r.age === 0 }; } },
  rowText: { weight: 5, pick(w) {
    const r = one(w, (was) => was.part === 'row' && was.of === 'Text'); if (!r) return null; const { key } = r.was, value = `${w.rand.words()} ${w.step}`;
    return { tool: 'fill', args: { fields: [{ ref: r.ref, value }] }, want: w.off(r.was) ? null : (s) => { row(s, key).text = value; }, fresh: r.age === 0, field: key };
  } },
  // The second field of a row after the first one was filled by the same call
  rowBoth: { weight: 5, pick(w) {
    const r = one(w, (was) => was.part === 'row' && was.of === 'Text'), its = r && w.refs.find((o) => o.was.key === r.was.key && o.was.of === 'Tick' && o.read === r.read); if (!its) return null;
    const { key } = r.was, value = `${w.rand.words()} ${w.step}`, on = w.rand.chance(0.5), gone = w.off(r.was);
    // The first field can be set before the second one is refused, and the answer says so
    const judge = (before, after, result) => {
      const some = structuredClone(before), all = structuredClone(before), other = structuredClone(before); if (!gone) { row(some, key).text = value; Object.assign(row(all, key), { text: value, tick: on }); row(other, key).tick = on; }
      const kind = says(result), its = row(after, key);
      // A text that was cut off leaves its beginning
      if (kind === 'unsure' && !gone && its && its.text !== row(before, key).text && value.startsWith(its.text)) { after = structuredClone(after); row(after, key).text = value; }
      const left = [before, some, all].map((s) => changes(s, after));
      if (kind === 'done') return left[2].length || gone ? [`done, but not as asked: ${left[gone ? 0 : 2].join('; ')}`] : [];
      // The first one can have been cut off while the second one was set
      return left.every((one) => one.length) && !(kind === 'unsure' && !changes(other, after).length) ? [`${kind}, and something else changed: ${left[0].join('; ')}`] : [];
    };
    return { tool: 'fill', args: { fields: [{ ref: r.ref, value }, { ref: its.ref, value: on }] }, judge, fresh: r.age === 0, field: key };
  } },
};

export function expect(act, result) {
  // Somebody brought the second window of the same app forward in the middle of it. Then a text stops, and the answer has to say that it is unsure.
  if (['shown', 'personGoesToSecond'].includes(act.who) && /Another window of the same app came to the front/.test(JSON.stringify(result))) return [];
  // A click at a point of a page is a message that nobody answers, so when nothing changes it stays unsure
  if (!act.fresh || (act.args.at && /msedge/.test(result.content?.[0]?.text ?? '') && !result.isError)) return [];
  const states = JSON.stringify(result.structuredContent ?? {}), words = (result.content ?? []).map((c) => c.text ?? '').join(' ').replace(/\s+/g, ' ').slice(0, 160);
  if (result.isError) return [`refused in ordinary use: ${words}`];
  return /"state":"unsure"|"asAsked":false/.test(states) ? [`unsure in ordinary use: ${words}`] : [];
}
