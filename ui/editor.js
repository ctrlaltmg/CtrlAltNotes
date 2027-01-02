/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* CtrlAltNotes UI: the editor, toolbar, preview, saving, titles and [[links]]. */
import { attachFiles, closeLockedNote, loadAttachment, lockPanel, saveAttachment } from './attachments.js';
import { A, S, clear, h, oops, toast } from './core.js';
import { tr } from './i18n.js';
import { dialog, itemMenu, newItem, refresh, restoreItem } from './menus.js';
import { loadTree } from './screens.js';
import { drawingView, newBlock, openDrawing } from './draw.js';
import { liveEditor, showCaret } from './live.js';
import { renderTree, setNav, setSide, svgIcon } from './sidebar.js';

/* ---------- editor ---------- */
/* A note as stored, for the editor. `base` is the text it starts from: a save sends it along, so
 * an edit that a sync brought in meanwhile is combined with it, never overwritten. */
export async function readNote(id) { const n = await A('get_note', { id }); n.base = n.body; n.baseTitle = n.title; return n; }
/* The stored note, once everything typed is saved (typing may go on while it is read). null: the
 * text could not be saved, or the vault was locked. */
async function settled(id) {
  for (;;) {
    const seen = edits;
    if (!(await flush())) return null;
    const n = await readNote(id);
    if (S.view !== 'main') return null;
    if (edits === seen) return n;
  }
}
let opening = 0;
export async function openNote(id) {
  const mine = ++opening;
  let n; try { n = await settled(id); } catch (e) { oops(e); return; }
  if (mine !== opening) return;                       // another note was chosen meanwhile
  if (!n) {
    if (!S.dirty || S.view !== 'main' || document.querySelector('.ov')) return;
    // never a trap: a note that can no longer be saved (locked on another device) can be left on purpose
    const d = await dialog(tr('This note could not be saved'), [], tr('Keep it open'), h('div', { class: 'hint' }, tr('Your last changes are not stored yet. The app keeps trying while the note is open.')), [[tr('Discard changes'), 'drop']]);
    if (d?.alt !== 'drop' || mine !== opening) return;
    clearTimeout(S.timer); S.dirty = false; if (S.note) S.note.trashed = true;       // nothing more is written to it
    return openNote(id);
  }
  S.sel = id; S.note = n; S.preview = false; setNav(false);
  renderDoc(true); renderTree();
}
/* Before something that closes the note or the vault: true when nothing typed would be lost. */
export async function allSaved() {
  if (await flush()) return true;
  if (S.view === 'main') toast(tr('Your last changes could not be saved, so nothing was done. Try again in a moment.'));
  return false;
}
export function closeNote() { S.sel = null; S.note = null; renderDoc(); }
/* Show the open note as it is stored now (after a sync, a menu action, a restore). The caret stays
 * where it was; a paragraph being written on a phone is finished first. */
let stale = false;
const writingBlock = () => !!document.querySelector('textarea.lped:focus,input.title:focus');
export async function reloadNote() {
  if (!S.note) return;
  if (writingBlock()) { stale = true; return; }
  stale = false;
  if (!(await flush()) || !S.note) return;
  const id = S.note.id, mine = opening; let n;
  try { n = await settled(id); }
  catch (e) {
    // gone for good; a drawing still being drawn keeps it open, and saving it brings the note back
    if (e.code !== 'locked' && S.note?.id === id && !S.draft) closeNote();
    return;
  }
  if (!n || mine !== opening || S.note?.id !== id) return;
  // a drawing in progress keeps its editor, so that saving it can bring the note back
  if (writingBlock() || (S.draft && (n.trashed || (n.locked && !n.open)))) { stale = true; return; }
  const same = ['title', 'body', 'pinned', 'favorite', 'archived', 'trashed', 'locked', 'open'].every((k) => S.note[k] === n[k]);
  Object.assign(S.note, n); if (!same) renderDoc();      // the same object: an open drawing still knows its note
}
document.addEventListener('blur', () => setTimeout(() => { if (stale && S.view === 'main') reloadNote(); }, 400), true);
/* Where the caret at `pos` in `a` belongs in `b`, the same text changed somewhere. */
export function carry(a, b, pos) {
  let p = 0; while (p < pos && a[p] === b[p]) p++;
  return p === pos ? pos : Math.max(p, b.length - (a.length - pos));
}
export function setStatus(t, ok, why) {
  const s = document.getElementById('status'); if (!s) return;
  s.textContent = t; s.className = ok ? 'ok' : ''; s.title = why || '';
}

/* Toolbar actions edit the Markdown source in the textarea (works on the selection). */
export function edit(ta, fn) {
  const s = ta.selectionStart, e = ta.selectionEnd, v = ta.value;
  const top = ta.scrollTop; const r = fn(v, s, e);
  ta.focus({ preventScroll: true });
  // only the part that differs is replaced, the way typing does it: undo then takes it back
  // (setting the field's value would throw the undo history away)
  let a = 0; while (a < v.length && a < r.value.length && v[a] === r.value[a]) a++;
  let z = 0; while (z < v.length - a && z < r.value.length - a && v[v.length - 1 - z] === r.value[r.value.length - 1 - z]) z++;
  const add = r.value.slice(a, r.value.length - z);
  if (v !== r.value) {
    ta.setSelectionRange(a, v.length - z);
    // the browser reports every line as an input of its own: the editor hears of the change once.
    // Hundreds of lines take it seconds, so those are set at once, without undo
    const hush = (ev) => ev.stopImmediatePropagation();
    document.addEventListener('input', hush, true);
    try { if (add.split('\n').length <= 300) document.execCommand(add ? 'insertText' : 'delete', false, add); }
    finally { document.removeEventListener('input', hush, true); }
    if (ta.value !== r.value) ta.value = r.value;
    ta.dispatchEvent(new Event('input', { bubbles: true }));
  }
  ta.setSelectionRange(r.start, r.end); ta.scrollTop = top;
  if (!r.value.slice(r.start, r.end).includes('\n')) showCaret(ta);       // several lines selected: the view stays
}
export const wrap = (before, after, ph) => (v, s, e) => {
  const sel = v.slice(s, e) || ph;
  if (v.slice(s - before.length, s) === before && v.slice(e, e + after.length) === after && s !== e)   // toggle off
    return { value: v.slice(0, s - before.length) + sel + v.slice(e + after.length), start: s - before.length, end: e - before.length };
  return { value: v.slice(0, s) + before + sel + after + v.slice(e), start: s + before.length, end: s + before.length + sel.length };
};
const lineStart = (v, s) => (s ? v.lastIndexOf('\n', s - 1) + 1 : 0);     // lastIndexOf reads -1 as 0
export const prefixLines = (prefix, numbered) => (v, s, e) => {
  const a = lineStart(v, s); let z = v.indexOf('\n', e); if (z < 0) z = v.length;
  const lines = v.slice(a, z).split('\n'); let n = 0;
  const has = lines.every((l) => (numbered ? /^\d+\.\s/.test(l) : l.startsWith(prefix)));
  const out = lines.map((l) => (has ? (numbered ? l.replace(/^\d+\.\s/, '') : l.slice(prefix.length)) : (numbered ? (++n) + '. ' + l : prefix + l))).join('\n');
  return { value: v.slice(0, a) + out + v.slice(z), start: a, end: a + out.length };
};
export const block = (before, after) => (v, s, e) => { const sel = v.slice(s, e) || 'code'; /* plain concatenation: "$&", "$'" in the selection stay literal */ return { value: v.slice(0, s) + before + sel + after + v.slice(e), start: s + before.length, end: s + before.length + sel.length }; };
export const insertAt = (text) => (v, s, e) => ({ value: v.slice(0, s) + text + v.slice(e), start: s + text.length, end: s + text.length });
export const link = (v, s, e) => { const sel = v.slice(s, e) || tr('link text'); const t = '[' + sel + '](https://)'; return { value: v.slice(0, s) + t + v.slice(e), start: s + sel.length + 3, end: s + sel.length + 11 }; };
/* Indent or outdent the selected lines by two spaces (lists nest this way): phones have no Tab key. */
export const indent = (out) => (v, s, e) => {
  const a = lineStart(v, s); let z = v.indexOf('\n', e); if (z < 0) z = v.length;
  const lines = v.slice(a, z).split('\n');
  const done = lines.map((l) => (out ? l.replace(/^( {1,2}|\t)/, '') : '  ' + l)).join('\n');
  const first = out ? (lines[0].match(/^( {1,2}|\t)/) || [''])[0].length : -2;
  return { value: v.slice(0, a) + done + v.slice(z), start: Math.max(a, s - first), end: e + done.length - (z - a) };
};
/* Toolbar icons: stroke drawings built with DOM calls, or a letter set like the formatting it
 * applies (as in Apple's Notes). */
const I = {
  b: () => h('b', { class: 'ti' }, 'B'), i: () => h('i', { class: 'ti serif' }, 'I'), u: () => h('u', { class: 'ti' }, 'U'), s: () => h('s', { class: 'ti' }, 'S'),
  hi: () => svgIcon(['path', { d: 'm9 11-5 5v3h3l5-5' }], ['path', { d: 'm9 11 6-6 4 4-6 6z' }], ['path', { d: 'M13 20h7' }]),
  code: () => svgIcon(['path', { d: 'm8 8-4 4 4 4M16 8l4 4-4 4' }]),
  h1: () => h('span', { class: 'ti hx' }, 'H', h('small', {}, '1')), h2: () => h('span', { class: 'ti hx' }, 'H', h('small', {}, '2')), h3: () => h('span', { class: 'ti hx' }, 'H', h('small', {}, '3')),
  ul: () => svgIcon(['path', { d: 'M9 6h11M9 12h11M9 18h11' }], ['circle', { cx: 4.5, cy: 6, r: 1 }], ['circle', { cx: 4.5, cy: 12, r: 1 }], ['circle', { cx: 4.5, cy: 18, r: 1 }]),
  ol: () => svgIcon(['path', { d: 'M10 6h10M10 12h10M10 18h10M4 4.5h1.5V9M3.5 9h3.5M3.5 14.2a1.4 1.4 0 0 1 2.8.2c0 1.2-2.8 2-2.8 3.6h3' }]),
  task: () => svgIcon(['rect', { x: 3.5, y: 4, width: 7, height: 7, rx: 1.6 }], ['path', { d: 'm5.3 7.6 1.4 1.4 2.4-2.6M14 7.5h6.5M14 16.5h6.5' }], ['rect', { x: 3.5, y: 13, width: 7, height: 7, rx: 1.6 }]),
  quote: () => svgIcon(['path', { d: 'M5 6v12M10 8h10M10 12h10M10 16h6' }]),
  link: () => svgIcon(['path', { d: 'M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1' }], ['path', { d: 'M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1' }]),
  wiki: () => h('span', { class: 'ti mono' }, '[[ ]]'),
  block: () => svgIcon(['rect', { x: 3, y: 4.5, width: 18, height: 15, rx: 2.5 }], ['path', { d: 'm9 10-2 2 2 2M13 14h4' }]),
  table: () => svgIcon(['rect', { x: 3, y: 4.5, width: 18, height: 15, rx: 2.5 }], ['path', { d: 'M3 9.5h18M3 14.5h18M9 4.5v15' }]),
  hr: () => svgIcon(['path', { d: 'M4 12h16' }], ['path', { d: 'M8 7h8M8 17h8', opacity: '.45' }]),
  chart: () => svgIcon(['path', { d: 'M5 20V11M12 20V5M19 20v-6M3 20h18' }]),
  flow: () => svgIcon(['rect', { x: 3.5, y: 3.5, width: 7, height: 5, rx: 1.2 }], ['rect', { x: 13.5, y: 15.5, width: 7, height: 5, rx: 1.2 }], ['path', { d: 'M7 8.5V12h10v3.5' }]),
  math: () => h('span', { class: 'ti serif' }, '∑'),
  attach: () => svgIcon(['path', { d: 'm20 11.5-8.2 8.2a5 5 0 0 1-7-7L13 4.5a3.3 3.3 0 0 1 4.7 4.7l-8.2 8.2a1.7 1.7 0 0 1-2.4-2.4L15 7.4' }]),
  indent: () => svgIcon(['path', { d: 'M11 6h9M11 12h9M11 18h9M4 8.5 7.5 12 4 15.5' }]),
  outdent: () => svgIcon(['path', { d: 'M11 6h9M11 12h9M11 18h9M7.5 8.5 4 12l3.5 3.5' }]),
  done: () => svgIcon(['path', { d: 'm6 9 6 6 6-6' }]),
  draw: () => svgIcon(['path', { d: 'M3 17c3-6 5-9 7-9 3 0-1 9 2 9 2 0 3-4 5-5' }], ['path', { d: 'm16 4 4 4-6 6h-4v-4z' }]),
};
/* [icon, name (tooltip and screen readers), action, Ctrl/Cmd key]; null = a gap between groups */
export const TOOLS = () => [
  [I.b, tr('Bold (Ctrl/Cmd+B)'), wrap('**', '**', 'bold'), 'b'], [I.i, tr('Italic (Ctrl/Cmd+I)'), wrap('*', '*', 'italic'), 'i'],
  [I.u, tr('Underline (Ctrl/Cmd+U)'), wrap('++', '++', 'underline'), 'u'], [I.s, tr('Strikethrough'), wrap('~~', '~~', 'text')],
  [I.hi, tr('Highlight'), wrap('==', '==', 'highlight')], [I.code, tr('Inline code'), wrap('`', '`', 'code')], null,
  [I.h1, tr('Heading 1'), prefixLines('# ')], [I.h2, tr('Heading 2'), prefixLines('## ')], [I.h3, tr('Heading 3'), prefixLines('### ')], null,
  [I.ul, tr('Bulleted list'), prefixLines('- ')], [I.ol, tr('Numbered list'), prefixLines('', true)], [I.task, tr('Task list'), prefixLines('- [ ] ')],
  [I.outdent, tr('Outdent'), indent(true)], [I.indent, tr('Indent'), indent(false)], [I.quote, tr('Quote'), prefixLines('> ')], null,
  [I.link, tr('Link (Ctrl/Cmd+K)'), link, 'k'], [I.wiki, tr('Link to a note'), wrap('[[', ']]', tr('Note title'))], [I.block, tr('Code block'), block('\n```\n', '\n```\n')],
  [I.table, tr('Table'), insertAt('\n| Column 1 | Column 2 |\n|---|---|\n| Cell | Cell |\n')], [I.hr, tr('Horizontal rule'), insertAt('\n\n---\n\n')], null,
  [I.chart, tr('Chart'), insertAt('\n```chart\ntype: bar\ntitle: My chart\nJan: 10\nFeb: 14\nMar: 9\n```\n')],
  [I.flow, tr('Flowchart'), insertAt('\n```flow\nStart -> Check\nCheck -> Done : yes\nCheck -> Fix : no\nFix -> Check\n```\n')],
  [I.math, tr('Math formula'), wrap('$', '$', 'x^2')]];   // a function: names follow the chosen language

/* How the preview shows what is stored in this note: images, files, #tags and [[links]]. */
export const MD_OPTS = {
  image: (id, alt) => { const img = h('img', { class: 'att', alt: alt || 'image', 'data-att': id }); loadAttachment(id).then((u) => { if (u) img.src = u; else img.replaceWith(h('span', { class: 'viz-err' }, tr('Image not found'))); }); return img; },
  attachment: (id, label) => h('button', { type: 'button', class: 'att-file', onclick: () => saveAttachment(id, label) }, '📎 ' + label),
  tag: (name) => h('button', { type: 'button', class: 'tag', onclick: () => setSide('tag', name) }, '#' + name),
  /* a drawing opens to draw in where the note can be changed (drawOpen is set by renderDoc) */
  drawing: (code) => drawingView(code, drawOpen),
  wikilink: (title, label) => h('a', { href: '#', class: 'wikilink' + (titleKnown(title) ? '' : ' missing'), title: titleKnown(title) ? tr('Open “{title}”', { title }) : tr('Create “{title}”', { title }), onclick: (e) => { e.preventDefault(); followLink(title); } }, label),
};
/** @type {((id: string) => void) | null} */ let drawOpen = null;
/* The editor on screen: the note it edits, its text, a way to change it, and the field to type in. */
/** @type {{ id: string, body: () => string, change: (fn: (md: string) => string | null) => void, current: () => HTMLTextAreaElement, aside: (make: (before: string) => string) => void } | null} */
let ed = null;
document.addEventListener('wiped', () => { ed = null; drawOpen = null; stale = false; known = new Set(); knownFor = null; });      // no note text stays in memory after a lock
/* Put text where the person is writing in note `id` (a file that is ready); false if it is not open to edit. */
export function insertInto(id, make) {
  if (!ed || ed.id !== id) return false;
  const at = document.activeElement;
  // the person is in a dialog, the search or the title by now: the keyboard stays there, or the
  // rest of a password would be typed into the note
  if (document.querySelector('.ov') || at?.matches('input,select,textarea:not(.ed,.lped)')) { ed.aside(make); return true; }
  const ta = ed.current(); edit(ta, insertAt(make(ta.value.slice(0, ta.selectionStart)))); return true;
}
/* `opened`: the note was just opened, so a computer puts the caret in it. Otherwise the caret and
 * the scroll position stay as they were, and nothing takes the keyboard from a dialog. */
export function renderDoc(opened) {
  const doc = document.getElementById('doc'); if (!doc) return;
  const old = /** @type {HTMLTextAreaElement | null} */ (doc.querySelector('textarea.ed'));
  const was = !opened && old && ed && S.note && ed.id === S.note.id
    ? { text: old.value, s: old.selectionStart, e: old.selectionEnd, top: old.scrollTop, focus: document.activeElement === old } : null;
  const top = opened ? 0 : doc.scrollTop;
  clear(doc); drawOpen = null; ed = null;
  const t = document.getElementById('toggle'); if (t) t.textContent = S.preview ? tr('Edit') : tr('Preview');
  if (!S.note) {
    // the empty screen offers the way forward itself (a phone does not even show the list)
    doc.append(h('div', { class: 'empty blank' }, h('p', {}, tr('Select or create a note.')),
      h('button', { type: 'button', class: 'go', onclick: () => newItem('note', null) }, tr('New note')),
      S.mobile ? h('button', { type: 'button', class: 'alt', onclick: () => setNav(true) }, tr('Show all notes')) : null));
    setStatus(''); return;
  }
  const n = S.note, live = S.set.live_preview;
  const inline = live && S.mobile;                // phones: the note stays formatted and is edited in place
  const sealed = n.locked && !n.open, ro = S.preview || n.trashed || sealed;
  const title = h('input', { class: 'title', value: n.title, 'aria-label': tr('Title'), placeholder: tr('Untitled'), readonly: ro ? '' : null });
  title.addEventListener('input', () => { S.note.title = title.value; queueSave(); });
  const nbar = h('div', { class: 'nbar' },
    n.archived ? h('span', { class: 'count' }, tr('Archived')) : null,
    n.locked ? h('span', { class: 'count' }, n.open ? tr('Locked note · open for now') : tr('Locked note')) : null,
    h('span', { class: 'grow' }),
    n.locked && n.open ? h('button', { type: 'button', onclick: closeLockedNote }, tr('Lock again')) : null,
    n.trashed ? null : h('button', { type: 'button', 'aria-label': tr('Note actions'), title: tr('More'), onclick: (e) => { e.stopPropagation(); itemMenu(e.clientX, e.clientY, n, 'note'); } }, '⋯'));
  const page = h('div', { class: 'page' + (live && !ro && !S.mobile ? ' wide' : '') + (ro || inline ? '' : ' fit') }, nbar, title);
  if (n.trashed) page.prepend(h('div', { class: 'banner' }, tr('This note is in the trash.'), ' ', h('button', { type: 'button', onclick: () => restoreItem(n.id) }, tr('Restore'))));
  if (sealed) { page.append(lockPanel(n)); doc.append(page); setStatus(''); return; }
  const md = h('div', { class: 'md', id: 'preview', 'aria-label': tr('Preview') });
  let ta = null; let lp = null;
  // beside the editor, the preview scrolls on its own and follows the editor, until it is scrolled itself
  // (scrolling the editor by hand makes it follow again)
  let led = 0;
  const following = () => Math.abs(md.scrollTop - led) < 2;
  const lead = () => { md.scrollTop = ta.scrollTop / Math.max(1, ta.scrollHeight - ta.clientHeight) * (md.scrollHeight - md.clientHeight); led = md.scrollTop; };
  const paint = () => {
    const at = md.scrollTop; const follow = following();
    clear(md);
    try { md.append(window.renderMarkdown(S.note.body, MD_OPTS)); }
    catch (_) { md.append(h('p', { class: 'muted' }, tr('This note could not be previewed.'))); }   // never break the editor
    if (ta && follow) lead(); else md.scrollTop = at;
  };
  const links = h('div', { class: 'blinks', 'aria-label': tr('Linked from') });
  if (!n.trashed) A('backlinks', { id: n.id }).then((bl) => {
    if (!bl.length || S.sel !== n.id) return;
    links.append(h('div', { class: 'shead' }, tr('Linked from')), ...bl.map((x) => h('a', { href: '#', onclick: (e) => { e.preventDefault(); openNote(x.id); } }, x.title || tr('Untitled'))));
  }).catch(() => {});
  if (ro) { paint(); page.append(md, links); doc.append(page); return; }        // Preview button / trash: only the formatted text

  // phones: the note stays formatted and the block being edited shows its Markdown (live
  // preview); computers: the Markdown editor with the formatted note beside it, or alone

  const keys = (ta) => {
    // browsers keep the caret in sight while typing, but not after a button, an undo or a long paste
    ta.addEventListener('input', (e) => {
      if (!e.inputType) return;                                  // the app's own change, which looks after the view
      const typed = /^(delete|insertLineBreak)/.test(e.inputType) || (/^insert(Text|CompositionText)$/.test(e.inputType) && e.data != null && e.data.length <= 20);
      if (!typed || (S.mobile && ta.value.length < 60000)) showCaret(ta);
    });
    ta.addEventListener('keydown', (e) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      const tool = TOOLS().find((x) => x && x[3] === e.key.toLowerCase());
      if (tool) { e.preventDefault(); edit(ta, tool[2]); }
    });
    ta.addEventListener('paste', (e) => {           // pasting a screenshot attaches it (metadata removed)
      const files = [...(e.clipboardData?.files || [])];
      if (files.length && !n.locked) { e.preventDefault(); attachFiles(files); }
    });
  };
  /* Drawings: the note's text is changed where it is being edited (the phone's blocks or the
   * Markdown field), so saving and the preview follow as after typing. */
  const body = () => (lp ? lp.body() : ta.value);
  const change = (fn) => {
    if (lp) { lp.update(fn); return; }
    const v = fn(ta.value); if (v == null) return;
    // the caret and the view stay where they were
    const old = ta.value, s = ta.selectionStart, e = ta.selectionEnd, top = ta.scrollTop;
    ta.value = v; ta.setSelectionRange(carry(old, v, s), carry(old, v, e)); ta.scrollTop = top;
    ta.dispatchEvent(new Event('input', { bubbles: true })); paint();
  };
  /* Adds text where the caret was left (phones: at the end) without taking the keyboard. */
  let left = -1;                                    // a browser may forget the caret of a field without the keyboard
  ta?.addEventListener('blur', () => { left = ta.selectionEnd; });
  ta?.addEventListener('focus', () => { left = -1; });
  const aside = (make) => {
    const i = lp ? body().length : Math.min(left < 0 ? ta.selectionEnd : left, ta.value.length);
    const add = make(body().slice(0, i));
    change((md) => md.slice(0, i) + add + md.slice(i));
    if (!lp) { left = i + add.length; ta.setSelectionRange(left, left); }          // the next file goes after this one
  };
  const ink = window.CANInk;
  // the note may be drawn again while a drawing is open (a sync): write to the editor on screen
  const inNote = (fn) => { if (!ed || S.note?.id !== n.id) return false; ed.change(fn); return true; };
  // the drawing's block was removed on another device meanwhile: it is added again at the end
  const drawSave = (id) => (code, text) => inNote((md) => ink.replace(md, id, code, text) ?? (code == null ? null : md.replace(/\n*$/, '\n\n') + ink.fence(code) + (text ? '\n\n' + text : '') + '\n'));
  drawOpen = (id) => { const code = ink.find(body(), id); if (code != null) openDrawing(code, drawSave(id), false); };
  if (inline) lp = liveEditor(n.body, (src) => window.renderMarkdown(src, MD_OPTS), (body) => { S.note.body = body; queueSave(); }, keys);
  else {
    ta = h('textarea', { class: 'ed', 'aria-label': tr('Markdown'), spellcheck: 'true', placeholder: tr('Write in Markdown…') }); ta.value = n.body;
    let timer = null;
    ta.addEventListener('input', (e) => {
      S.note.body = ta.value; queueSave();
      if (!live) return;
      clearTimeout(timer);
      const ch = e.data || '';
      // a space, newline or closing mark renders at once; a very long note only in a pause, or typing would lag
      if (ta.value.length > 60000) timer = setTimeout(paint, 400);
      else if (e.inputType === 'insertLineBreak' || /[\s*_`~=+\])>#|$-]/.test(ch)) paint();
      else timer = setTimeout(paint, 250);
    });
    if (live) {
      ta.addEventListener('scroll', () => { if (following()) lead(); }, { passive: true });
      for (const by of ['wheel', 'touchmove']) ta.addEventListener(by, () => { led = md.scrollTop; }, { passive: true });
    }
    keys(ta);
  }
  const cur = () => (lp ? lp.current() : ta);
  ed = { id: n.id, body, change, current: cur, aside };
  const addDrawing = () => {
    const b = newBlock(); const id = (/^v1 \d+ \d+ ([0-9a-f]{8})/m.exec(b) || [])[1];
    const ta0 = cur(); const prev = body();
    // below the line the caret is on, with a blank line before and after it
    edit(ta0, (v, st) => {
      let at = v.indexOf('\n', st); if (at < 0) at = v.length;
      const before = v.slice(0, at), rest = v.slice(at);
      const sep = before === '' || before.endsWith('\n\n') ? '' : before.endsWith('\n') ? '\n' : '\n\n';
      const tail = rest === '' || !rest.startsWith('\n\n') ? '\n' : '';
      const t = sep + b + tail;
      return { value: before + t + rest, start: at + t.length, end: at + t.length };
    });
    let left = body();                                     // the note as this drawing last left it
    /** @type {HTMLElement | null} */ (document.activeElement)?.blur();      // the phone's keyboard goes away
    const save = drawSave(id);
    const code = ink.find(body(), id);
    // closed while still empty: the note goes back to what it was
    if (code != null) openDrawing(code, (c, text) => {
      const alone = ed?.body() === left;                     // nothing else changed the note since
      const ok = c == null && !text && alone ? inNote(() => prev) : save(c, text);
      if (alone && ed) left = ed.body();
      return ok;
    }, true);
  };
  const fileIn = h('input', { type: 'file', multiple: true, hidden: true, 'aria-label': tr('Choose files to attach') });
  fileIn.addEventListener('change', () => { sheet(false); attachFiles([...fileIn.files]); fileIn.value = ''; });
  fileIn.addEventListener('cancel', () => sheet(false));
  const btn = (icon, name, fn) => h('button', { type: 'button', title: name, 'aria-label': name, onmousedown: (e) => e.preventDefault(), onclick: fn }, icon());
  // phones: drawing comes first on the bar, as with Apple's Notes
  const drawBtn = btn(I.draw, tr('Add a drawing'), addDrawing);
  // phones: the buttons scroll sideways and Done stays at the end, like a keyboard's bar
  if (S.set.toolbar) page.append(h('div', { class: 'tbar', role: 'toolbar', 'aria-label': tr('Formatting') },
    h('div', { class: 'tscroll' }, S.mobile ? drawBtn : null, S.mobile ? h('span', { class: 'sep' }) : null, ...TOOLS().map((x) => (x ? btn(x[0], x[1], () => edit(cur(), x[2])) : h('span', { class: 'sep' }))),
      h('span', { class: 'sep' }), S.mobile ? null : drawBtn,
      n.locked ? null : btn(I.attach, tr('Attach an image or file (photo location data is removed)'), () => { sheet(true); fileIn.click(); }), fileIn),
    S.mobile ? Object.assign(btn(I.done, tr('Done'), () => { /** @type {HTMLElement | null} */ (document.activeElement)?.blur(); }), { className: 'done' }) : null));
  if (lp) page.append(lp.el);
  else if (live) { paint(); page.append(h('div', { class: 'split' }, ta, md)); } else page.append(ta);
  page.append(links);
  doc.append(page);
  doc.scrollTop = top;
  if (ta && was) {
    ta.setSelectionRange(carry(was.text, ta.value, was.s), carry(was.text, ta.value, was.e)); ta.scrollTop = was.top;
    if (was.focus) { ta.focus({ preventScroll: true }); showCaret(ta); }
  } else if (ta && opened && !S.mobile) setTimeout(() => { if (!document.querySelector('.ov')) ta.focus(); }, 0);
}
/* Phones: a file picker the app opens is not "leaving the app" (see Lock when leaving the app). */
export function sheet(open) { if (S.mobile) A('system_sheet', { open }).catch(() => {}); }
export function togglePreview() {
  if (S.mobile && S.set.live_preview) return;             // always formatted there: no button to come back with
  S.preview = !S.preview; renderDoc(true);
}
let edits = 0;
export function queueSave() { edits++; S.dirty = true; S.lastEdit = Date.now(); setStatus(tr('Editing…')); clearTimeout(S.timer); S.timer = setTimeout(flush, 700); }
/* Save what was typed or drawn. One save at a time; true when nothing is left unsaved. After a
 * failure the note stays open and the save is tried again. */
/** @type {Promise<boolean> | null} */ let saving = null;
export async function flush() {
  if (S.draft) S.draft();
  while (saving) await saving;
  clearTimeout(S.timer);
  if (!S.dirty || !S.note) return true;
  saving = save(S.note);
  try { return await saving; } finally { saving = null; }
}
async function save(n) {
  S.dirty = false;
  if (n.trashed || (n.locked && !n.open)) return true;
  const { body, title } = n; let r;
  try {
    try { r = await sendNote(n, body, title); }
    catch (e) { if (!(await bringBack(n, body, e))) throw e; r = await sendNote(n, body, title); }
  } catch (e) {
    if (e.code !== 'locked' && S.note === n) { S.dirty = true; S.timer = setTimeout(flush, 5000); setStatus(tr('Could not save'), false, e.message); }
    return false;
  }
  n.base = body; n.baseTitle = title;
  if (!S.dirty) setStatus(tr('Saved · encrypted'), true);
  if (r.merged && S.note === n) setTimeout(reloadNote, 0);         // another device's edit is in it now: show it
  try { await loadTree(); renderTree(); } catch (_) { /* the list is refreshed by the next save */ }
  return true;
}
/* A title is one line of at most 200 characters; the field also takes longer ones and tabs. */
const storedTitle = (t) => [...String(t).replace(/[\u0000-\u001f\u007f]+/g, ' ')].slice(0, 200).join('');
// (an undefined argument is not sent: the title goes along only when it was changed here)
const sendNote = (n, body, title) => A('update_note', { id: n.id, body, base: n.base, title: title === n.baseTitle ? undefined : storedTitle(title), base_title: storedTitle(n.baseTitle) });
/* Deleted on another device while it was being written here: what is being written wins. */
async function bringBack(n, body, e) {
  if (e.code === 'locked') return false;
  let now = null;
  // a note that has a password of its own never comes back without it
  try { now = await A('get_note', { id: n.id }); if (now.locked) n.guarded = true; } catch (x) { if (x.message !== 'note not found' || n.locked || n.guarded) return false; }
  if (now && !now.trashed) return false;
  if (now) await A('restore_item', { id: n.id });
  else { const id = (await A('create_note', { title: storedTitle(n.title), body })).id; if (S.sel === n.id) S.sel = id; if (ed?.id === n.id) ed.id = id; n.id = id; n.base = body; }
  toast(tr('This note was deleted on another device. It is back, with your changes.'));
  return true;
}

/* ---------- titles, [[links]] ---------- */
export function allEntries() {
  const out = []; const walk = (n) => { for (const x of n.notes || []) out.push(x); for (const f of n.folders || []) walk(f); };
  if (S.tree) walk(S.tree); return out;
}
export const tkey = (t) => String(t).trim().normalize('NFKC').toLowerCase();
let known = new Set(); let knownFor = null;               // the titles of S.tree, gathered once
export function titleKnown(t) {
  if (knownFor !== S.tree) { knownFor = S.tree; known = new Set(allEntries().map((x) => tkey(x.title))); }
  return known.has(tkey(t));
}
export async function followLink(title) {
  await flush();
  try {
    const r = await A('resolve_link', { title });
    if (r.id) return openNote(r.id);
    const ok = await dialog(tr('Create “{title}”?', { title }), [], tr('Create note'), h('div', { class: 'hint' }, tr('No note has this title yet.')));
    if (!ok) return;
    const c = await A('create_note', { title, parent: S.note ? S.note.parent : null }); await refresh(); await openNote(c.id);
  } catch (e) { oops(e); }
}
