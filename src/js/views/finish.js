// Abschluss: Zusammenfassung der Sitzung.

import { api } from '../api.js';
import { S, go } from '../state.js';
import * as A from '../actions.js';
import { saveSession } from '../store.js';
import { bindFullscreenButton } from '../fullscreen.js';
import { esc, $, $$, icons, keycap, fmtInt, fmtBytes, fmtDuration, toast, confirmDialog } from '../ui.js';

export function mount(root) {
  const sess = S.session;
  const alive = S.items.filter((x) => !A.isDeleted(x.id));
  const unseen = alive.filter((x) => !sess.seen[x.id]);
  const deleted = Object.keys(sess.deleted).length;
  const copiedItems = S.items.filter((x) => A.copiedPaths(x.id).length).length;
  sess.done = unseen.length === 0;

  // gelöschte Bilder jetzt endgültig in den Papierkorb des Systems
  A.flushDeleted().then(() => saveSession(sess));

  const movedOut = Object.keys(sess.movedOut || {}).length;
  // im Verschieben-Modus einsortiert: deren Originale werden auf Wunsch entfernt
  const pendingMove = S.items.some((x) => !A.isDeleted(x.id) && A.willMove(x.id));
  const stats = sess.targets.map((t) => {
    const entries = Object.entries(sess.copied).filter(([, c]) => c[t.path]);
    // „Nochmal durchsehen“ geht nur mit Bildern, deren Original noch da ist
    const here = S.items.filter((x) => sess.copied[x.id]?.[t.path]).length;
    const edited = entries.filter(([id]) => !A.isIdentity(A.editsOf(id))).length;
    const renamed = entries.filter(([, c]) => c[t.path].renamed).length;
    const extra = [edited && `${edited} bearbeitet`, renamed && `${renamed} umbenannt (_2)`].filter(Boolean).join(' · ');
    return { t, n: entries.length, extra, here };
  });

  const title = unseen.length
    ? `${fmtInt(alive.length - unseen.length)} von ${fmtInt(alive.length)} Bildern angesehen`
    : `Alle ${fmtInt(alive.length)} Bilder durchgesehen`;

  root.innerHTML = `
    <div class="topbar"><button class="icon-btn" id="back" aria-label="Zurück zum Sortieren">${icons.back}</button><span class="grow"></span><button class="icon-btn" id="fsbtn"></button></div>
    <div class="centered">
      <div style="width:900px;max-width:100%;display:flex;flex-direction:column;gap:24px">
        <div class="row" style="gap:16px">
          <span style="width:52px;height:52px;border-radius:26px;background:${unseen.length ? 'var(--panel2)' : '#6CCB5F'};display:flex;align-items:center;justify-content:center;color:${unseen.length ? 'var(--text)' : '#0E2A0B'}">${unseen.length ? icons.info : '<svg width="28" height="28" viewBox="0 0 16 16" fill="none" stroke="#0E2A0B" stroke-width="2.2" aria-hidden="true"><path d="M3 8.5l3 3 7-7"/></svg>'}</span>
          <div><h1 class="title">${title}</h1>
            <span class="muted">${esc(sess.name)} · Arbeitszeit ${fmtDuration(sess.activeMs || 0)}</span></div>
        </div>
        ${unseen.length ? `<div class="banner warn" style="box-shadow:none">${icons.warn}<span class="grow">${unseen.length === 1 ? '1 Bild hast' : `${fmtInt(unseen.length)} Bilder hast`} du noch nicht angesehen.</span><button class="btn sm" id="unseen" title="Nur die noch nicht angesehenen Bilder zeigen">${unseen.length === 1 ? 'Dieses Bild zeigen' : 'Nur diese zeigen'}</button></div>` : ''}
        <div class="stats">
          ${stats
            .map(
              (s, i) => `<div class="card pad" style="display:flex;flex-direction:column;gap:10px">
              <div class="row">${keycap(s.t)}<b>${esc(s.t.name)}</b></div>
              <span class="stat">${fmtInt(s.n)}</span>
              <span class="muted small">${s.n === 1 ? 'Bild' : 'Bilder'}${s.extra ? ' · ' + s.extra : ''}</span>
              <span class="path">${esc(s.t.path)}</span>
              <div class="row wrap"><button class="btn sm" data-open="${i}">Ordner öffnen</button>
              ${s.here ? `<button class="btn sm ghost" data-pass="${i}">Nochmal durchsehen</button>` : ''}</div></div>`
            )
            .join('')}
        </div>
        <div id="move"></div>
        <div class="card pad row wrap small" style="gap:10px 28px;color:var(--text2)">
          <span>${fmtInt(copiedItems + movedOut)} ${copiedItems + movedOut === 1 ? 'Bild' : 'Bilder'} einsortiert</span>
          ${deleted ? `<span>${fmtInt(deleted)} gelöscht (im Papierkorb)</span>` : ''}
          ${S.videos ? `<span>${fmtInt(S.videos)} ${S.videos === 1 ? 'Video' : 'Videos'} übersprungen</span>` : ''}
          <span>${movedOut ? `${fmtInt(movedOut)} ${movedOut === 1 ? 'Original' : 'Originale'} aus dem Quellordner entfernt` : pendingMove ? 'Originale noch im Quellordner' : 'Originale unverändert'}</span>
        </div>
        <div class="row wrap">
          <button class="btn primary lg" id="new">Neue Sitzung</button>
          ${alive.length ? '<button class="btn ghost lg" id="cont" title="Zurück zum zuletzt angezeigten Bild, alle Bilder">Zurück zum Sortieren</button>' : ''}
        </div>
      </div>
    </div>`;

  const toSorter = (filter, pickIndex) => {
    S.filter = filter;
    const list = A.visibleIndices();
    if (!list.length) return toast('Keine Bilder', '#9A9A9A');
    sess.index = pickIndex ? pickIndex(list) : list[0];
    sess.done = false;
    go('sorter');
  };

  const unbindFs = bindFullscreenButton($('#fsbtn'), icons);
  $('#back').onclick = () => (alive.length ? toSorter('all', () => sess.index) : null);
  if ($('#cont')) $('#cont').onclick = () => toSorter('all', () => sess.index);
  if (pendingMove) renderMove();

  // ---------------------------------------------------------------- Verschieben

  /** Im Verschieben-Modus einsortierte Bilder mit ihren Originalen und allen Kopien. */
  function moveCandidates() {
    return S.items
      .filter((x) => !A.isDeleted(x.id) && A.willMove(x.id))
      .map((x) => ({
        id: x.id,
        originals: x.files,
        copies: A.copiedPaths(x.id).flatMap((p) => sess.copied[x.id][p].files || []),
      }));
  }

  async function renderMove() {
    const el = $('#move');
    if (!el) return;
    el.innerHTML = `<div class="card pad move-card"><span class="muted small">Prüfe die Kopien …</span></div>`;
    let verdicts;
    let trash = true;
    try {
      [verdicts, trash] = await Promise.all([api.moveCheck(moveCandidates()), api.hasTrash(sess.source)]);
    } catch (e) {
      el.innerHTML = `<div class="banner warn" style="box-shadow:none">${icons.warn}<span class="grow">Verschieben ist nicht möglich: ${esc(String(e))}</span></div>`;
      return;
    }
    if (!$('#move')) return;
    const ok = verdicts.filter((v) => v.ok);
    const bad = verdicts.filter((v) => !v.ok);
    const bytes = ok.reduce((n, v) => n + v.bytes, 0);
    const sorted = alive.filter((x) => A.copiedPaths(x.id).length);
    const copiedOnly = sorted.length - verdicts.length; // nur kopiert: bleiben
    const unsorted = alive.length - sorted.length;
    const multi = verdicts.filter((v) => v.ok && A.copiedPaths(v.id).length > 1).length;
    if (!ok.length && !bad.length) {
      el.innerHTML = '';
      return;
    }
    const example = bad[0]?.missing?.[0];
    el.innerHTML = `
      <div class="card pad move-card">
        <div class="row">${icons.moveMode}<b class="grow">Verschieben: Originale aus dem Quellordner entfernen</b></div>
        <ul class="small">
          ${ok.length ? `<li><b>${fmtInt(ok.length)}</b> ${ok.length === 1 ? 'verschobenes Original' : 'verschobene Originale'} (${fmtBytes(bytes)}) ${ok.length === 1 ? (trash ? 'kommt in den Papierkorb' : 'wird endgültig gelöscht') : trash ? 'kommen in den Papierkorb' : 'werden endgültig gelöscht'}${!multi ? '' : ok.length === 1 ? ' – das Bild liegt in mehreren Zielordnern' : multi === ok.length ? ' – alle liegen in mehreren Zielordnern' : ` – ${fmtInt(multi)} davon ${multi === 1 ? 'liegt' : 'liegen'} in mehreren Zielordnern`}</li>` : ''}
          ${copiedOnly > 0 ? `<li>${fmtInt(copiedOnly)} ${copiedOnly === 1 ? 'kopiertes Bild bleibt' : 'kopierte Bilder bleiben'} auch im Quellordner</li>` : ''}
          ${unsorted > 0 ? `<li>${fmtInt(unsorted)} ${unsorted === 1 ? 'nicht einsortiertes Bild bleibt' : 'nicht einsortierte Bilder bleiben'} im Quellordner</li>` : ''}
          ${bad.length ? `<li>${fmtInt(bad.length)} ${bad.length === 1 ? 'Original bleibt' : 'Originale bleiben'}, weil die Kopie fehlt, verändert ist oder nur bearbeitet kopiert wurde${example ? ` (z. B. ${esc(example)})` : ''}</li>` : ''}
        </ul>
        ${!trash && ok.length ? `<span class="mode-warn small">${icons.warn}<span>Der Quellordner liegt auf einer Speicherkarte, einem USB-Stick oder Netzlaufwerk. Dort gibt es keinen Papierkorb – das Entfernen lässt sich nicht rückgängig machen.</span></span>` : ''}
        <div class="row wrap">
          ${ok.length ? `<button class="btn danger" id="mv-go">${trash ? 'Originale in den Papierkorb' : 'Originale endgültig löschen'}</button>` : ''}
          <button class="btn ghost" id="mv-keep" title="Doch nur kopieren: alle Originale bleiben im Quellordner">Originale behalten</button>
        </div>
      </div>`;
    $('#mv-keep').onclick = () => {
      // aus „verschoben“ wird „kopiert“ – für alle Bilder dieser Sitzung
      for (const x of S.items) if (A.willMove(x.id)) A.setMove(x.id, false);
      saveSession(sess);
      toast('Originale bleiben im Quellordner', '#9A9A9A');
      go('finish');
    };
    const goBtn = $('#mv-go');
    if (goBtn)
      goBtn.onclick = async () => {
        if (goBtn.disabled) return;
        goBtn.disabled = true; // kein zweiter Durchgang durch Doppelklick
        try {
          await removeOriginals(trash);
        } finally {
          if (goBtn.isConnected) goBtn.disabled = false;
        }
      };
  }

  async function removeOriginals(trash) {
    // kurz vor dem Entfernen noch einmal prüfen – seit dem Anzeigen kann sich etwas geändert haben
    let verdicts;
    try {
      verdicts = await api.moveCheck(moveCandidates());
    } catch (e) {
      return toast('Prüfen fehlgeschlagen: ' + e, '#FF99A4');
    }
    const ok = verdicts.filter((v) => v.ok);
    if (!ok.length) return renderMove();
    const bytes = ok.reduce((n, v) => n + v.bytes, 0);
    const one = ok.length === 1;
    const n = `${fmtInt(ok.length)} ${one ? 'Original' : 'Originale'} (${fmtBytes(bytes)}) ${one ? 'wird' : 'werden'}`;
    const yes = await confirmDialog({
      title: trash ? 'Originale in den Papierkorb?' : 'Originale endgültig löschen?',
      text: trash
        ? `${n} aus »${sess.name}« in den Papierkorb verschoben. ${one ? 'Die Kopie' : 'Die Kopien'} in den Zielordnern ${one ? 'bleibt' : 'bleiben'}.`
        : `${n} aus »${sess.name}« endgültig gelöscht – auf diesem Laufwerk gibt es keinen Papierkorb. ${one ? 'Die Kopie' : 'Die Kopien'} in den Zielordnern ${one ? 'bleibt' : 'bleiben'}.`,
      ok: trash ? 'In den Papierkorb' : 'Endgültig löschen',
      danger: true,
      safe: true,
    });
    if (!yes) return;
    const byId = new Map(S.items.map((x) => [x.id, x]));
    const paths = ok.flatMap((v) => byId.get(v.id)?.files || []);
    let res;
    try {
      res = await api.removeOriginals(paths, !trash);
    } catch (e) {
      return toast('Entfernen fehlgeschlagen: ' + e, '#FF99A4');
    }
    const failed = new Set(res.failed);
    sess.movedOut ||= {};
    const gone = new Set();
    for (const v of ok) {
      const files = byId.get(v.id)?.files || [];
      if (files.every((f) => !failed.has(f))) {
        sess.movedOut[v.id] = Date.now();
        gone.add(v.id);
      }
    }
    // entfernte Bilder gibt es im Quellordner nicht mehr – und ihr Einsortieren lässt sich nicht
    // mehr rückgängig machen (das würde die nun einzige Kopie löschen)
    S.items = S.items.filter((x) => !gone.has(x.id));
    S.undo = S.undo.filter((a) => !gone.has(a.id));
    sess.total = S.items.length;
    sess.index = Math.min(sess.index, Math.max(0, S.items.length - 1));
    await saveSession(sess);
    if (failed.size) {
      // nicht nur kurz einblenden: Der Nutzer soll lesen können, was passiert ist und warum
      await confirmDialog({
        title: gone.size ? 'Nicht alle Originale entfernt' : 'Originale nicht entfernt',
        text:
          `${fmtInt(gone.size)} ${gone.size === 1 ? 'Original wurde' : 'Originale wurden'} entfernt, ` +
          `${fmtInt(failed.size)} ${failed.size === 1 ? 'Datei ließ' : 'Dateien ließen'} sich nicht entfernen und ${failed.size === 1 ? 'bleibt' : 'bleiben'} im Quellordner.` +
          (res.error ? `\n\nGrund: ${res.error}` : ''),
        ok: 'OK',
        cancel: null,
      });
    } else toast(`✓ ${fmtInt(gone.size)} ${gone.size === 1 ? 'Original' : 'Originale'} ${trash ? 'im Papierkorb' : 'gelöscht'}`, '#6CCB5F');
    go('finish');
  }
  // „Weiter durchsehen“: genau die noch ungesehenen Bilder als Filter öffnen
  $('#unseen') &&
    ($('#unseen').onclick = () => {
      A.startUnseenFilter();
      toSorter('unseen');
    });
  $('#new').onclick = async () => {
    await A.endSession();
    S.session = null;
    go('start');
  };
  $$('[data-open]').forEach((b) => (b.onclick = () => api.openPath(sess.targets[b.dataset.open].path).catch((e) => toast(String(e), '#FF99A4'))));
  $$('[data-pass]').forEach((b) => (b.onclick = () => toSorter(sess.targets[b.dataset.pass].path)));

  return {
    unmount: unbindFs,
    onKey(e) {
      if (e.key === 'Escape' && alive.length) toSorter('all', () => sess.index);
    },
  };
}
