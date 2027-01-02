/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* CtrlAltNotes UI: updates (docs/technical/25-updates.md). Only where the app can update itself:
 * status.updates is 'install' (Mac, Windows, the Linux AppImage, Android) or 'notify' (Linux .deb
 * and .rpm: say so and open the download page). iPhone and iPad update through Apple, and there
 * this module shows nothing. The app shell does the network work and checks every download;
 * the page only asks, once, whether to check automatically, and offers what was found. */
import { A, S, h, toast, oops } from './core.js';
import { tr } from './i18n.js';
import { dialog } from './menus.js';

const DAY = 24 * 3600 * 1000;
let timer = 0;
let offered = '';

/* After unlocking: ask once whether to check automatically, then check now and once a day. */
export async function afterUnlock() {
  if (!S.updates || S.view !== 'main') return;            // locked while the question before was open
  if (S.updateCheck === null) {
    const yes = await dialog(tr('Check for updates automatically?'), [], tr('Check automatically'),
      h('p', {}, tr('CtrlAltNotes can ask ctrlaltnotes.com once a day whether a new version exists. Nothing about you or your notes is sent; like any website, it sees your internet address. You can change this in Settings.')),
      [[tr('Not now'), null]], true);
    if (S.view !== 'main') return;                       // locked meanwhile: not an answer, ask again next time
    try { await A('set_update_check', { on: !!yes }); S.updateCheck = !!yes; } catch (e) { oops(e); return; }
  }
  schedule();
}

function schedule() {
  clearInterval(timer);
  if (!S.updates || !S.updateCheck) return;
  check(true);
  timer = setInterval(() => check(true), DAY);
}

/* `auto`: the scheduled check, quiet unless something is found (and only once per version). */
export async function check(auto) {
  if (S.view !== 'main') return;
  let r;
  try { r = await A('check_update', auto ? { auto: true } : {}); } catch (e) { if (!auto) oops(e, tr('Could not check for updates.')); return; }
  if (S.view !== 'main') return;
  if (!r.available) { if (!auto) toast(tr('CtrlAltNotes is up to date.')); return; }
  if (auto && offered === r.version) return;
  offered = r.version;
  await offer(r, auto);
}

async function offer(r, auto) {
  const install = S.updates === 'install';
  const text = !install ? tr('Install it from the download page, the same way you installed this version.')
    : S.mobile ? tr('The update is checked before it is installed. Android then asks you to confirm, and your vault locks.')
      : tr('The update is checked before it is installed. Your vault locks and the app restarts.');
  const yes = await dialog(tr('CtrlAltNotes {version} is available', { version: r.version }), [], install ? tr('Update now') : tr('Open download page'),
    h('p', {}, text), [[tr('Later'), null]], auto);
  if (!yes) return;
  if (install) toast(tr('Downloading the update…'));
  try {
    const done = await A('install_update');
    if (done && done.status === 'permission') toast(tr('Allow CtrlAltNotes to install updates in the screen that opened, then choose Update now again.'));
  } catch (e) { oops(e, tr('Could not install the update.')); }
}

/* The Settings section. */
export function updatesRows() {
  if (!S.updates) return [];
  const sw = h('button', { type: 'button', class: 'sw', role: 'switch', id: 'set-update_check', 'aria-label': tr('Check for updates automatically'), 'aria-checked': String(!!S.updateCheck) });
  sw.addEventListener('click', async (e) => {
    e.stopPropagation();
    const on = !S.updateCheck;
    try { await A('set_update_check', { on }); S.updateCheck = on; schedule(); } catch (err) { oops(err, tr('Could not save the setting.')); }
    sw.setAttribute('aria-checked', String(!!S.updateCheck));
  });
  return [h('h3', {}, tr('Updates')),
    h('div', { class: 'srow' }, h('span', { class: 'stext' }, h('b', {}, tr('Check for updates automatically')),
      h('small', {}, tr('Once a day, CtrlAltNotes asks ctrlaltnotes.com whether a new version exists. Nothing about you or your notes is sent. Every update is checked for the project’s signature before it is installed.'))), sw),
    h('div', { class: 'srow' }, h('span', { class: 'stext' }, h('b', {}, tr('Check now')), h('small', {}, tr('Version {version}', { version: S.version }))),
      h('button', { onclick: () => check(false) }, tr('Check now')))];
}
