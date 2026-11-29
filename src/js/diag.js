// Zeitmessung für die Vorschaubilder – nur zur Fehlersuche.
// Misst still mit, solange die App läuft (nur Zeitstempel im Arbeitsspeicher, keine Dateien).
// Strg+Umschalt+D zeigt einen Bericht und führt zusätzlich einige gezielte Messungen aus.

import { invoke, fileSrc, cmdStats } from './api.js';

const now = () => performance.now();
const MAX = 4000; // so viele Vorschaubilder höchstens merken

let since = now();
let open = new Map(); // id -> { q, path, how, ipc, shown }
let done = []; // fertige Messungen
let counts = { dropped: 0, errors: 0, loadedOther: 0, batches: 0, batchItems: 0, batchHits: 0 };
let batchMs = [];
let otherNet = [];
let firstFill = null; // Zeit vom Öffnen des Sortierers, bis alle sichtbaren Vorschaubilder da sind
let mountAt = null;
let provider = null;
let scan = null;
const parts = new Map(); // Programmteile: Name -> Dauern

/** Das Einlesen meldet, wie viele Vorschaubild-Pfade es gleich mitgeliefert hat. */
export function scanInfo(res, totalMs) {
  const items = res.items || [];
  scan = {
    total: items.length,
    known: items.filter((it) => it.thumb).length,
    ms: res.thumbs_ms ?? '?',
    files: res.files_ms,
    times: res.times_ms,
    timesKnown: res.times_known,
    all: Math.round(totalMs),
  };
}

const sizes = new Map(); // Name -> { n, last }
/** Größe (z. B. einer gespeicherten Datei) mitschreiben. */
export function size(name, chars) {
  const e = sizes.get(name) || { n: 0, last: 0 };
  e.n++;
  e.last = chars;
  sizes.set(name, e);
}

/** Dauer eines Programmteils mitschreiben (z. B. Filmleiste zeichnen, Speichern). */
export function time(name, fn) {
  const t = now();
  try {
    return fn();
  } finally {
    const d = now() - t;
    let a = parts.get(name);
    if (!a) parts.set(name, (a = []));
    if (a.length < 5000) a.push(d);
  }
}
const longTasks = { n: 0, ms: 0, max: 0 };
// Lange Bildaufbauten (Long Animation Frames): wofür die Oberfläche die Zeit braucht
let frames = [];

// Ladezeiten der Vorschaubilder: höchstens 1000 merken, dann von vorn (sonst wächst der Speicher
// in langen Sitzungen, und das Nachschlagen je Bild wird langsamer)
try {
  performance.setResourceTimingBufferSize(1000);
  performance.addEventListener('resourcetimingbufferfull', () => performance.clearResourceTimings());
} catch {
  /* egal */
}
let appVersion = '';
window.__TAURI__?.app
  ?.getVersion?.()
  .then((v) => (appVersion = v))
  .catch(() => {});
try {
  new PerformanceObserver((list) => {
    for (const e of list.getEntries()) {
      longTasks.n++;
      longTasks.ms += e.duration;
      longTasks.max = Math.max(longTasks.max, e.duration);
    }
  }).observe({ type: 'longtask', buffered: true });
} catch {
  /* nicht jede WebView kennt das */
}
try {
  new PerformanceObserver((list) => {
    for (const e of list.getEntries()) if (frames.length < 5000) frames.push(e);
  }).observe({ type: 'long-animation-frame', buffered: true });
} catch {
  /* nicht jede WebView kennt das */
}

export function reset() {
  since = now();
  open = new Map();
  done = [];
  counts = { dropped: 0, errors: 0, loadedOther: 0, batches: 0, batchItems: 0, batchHits: 0 };
  batchMs = [];
  otherNet = [];
  firstFill = null;
  mountAt = null;
  Object.assign(longTasks, { n: 0, ms: 0, max: 0 });
  frames = [];
  parts.clear();
  sizes.clear();
  cmdStats.clear();
  invoke('diag_rust_clear').catch(() => {});
  try {
    performance.clearResourceTimings();
  } catch {
    /* egal */
  }
}

/** Der Sortierer meldet sich an: was gerade sichtbar ist, Warteschlange usw. */
export function setProvider(p) {
  provider = p;
  mountAt = now();
  firstFill = null;
}

export function queued(id) {
  const r = open.get(id);
  if (!r || r.path) open.set(id, { q: now() });
}

export function dropped(id) {
  const r = open.get(id);
  if (r && !r.path) {
    open.delete(id);
    counts.dropped++;
  }
}

export function batch(n, hits, ms) {
  counts.batches++;
  counts.batchItems += n;
  counts.batchHits += hits;
  batchMs.push(ms);
}

export function path(id, how, ipc) {
  const r = open.get(id) || { q: null };
  Object.assign(r, { path: now(), how, ipc });
  open.set(id, r);
}

export function shown(id) {
  const r = open.get(id);
  if (r && !r.shown) r.shown = now();
}

function netTime(src) {
  const list = performance.getEntriesByName(src);
  const e = list[list.length - 1];
  return e ? e.duration : null;
}

export function loaded(id, src) {
  const r = open.get(id);
  const net = netTime(src);
  if (!r || !r.shown) {
    counts.loadedOther++;
    if (net != null) otherNet.push(net);
  } else {
    r.loaded = now();
    r.net = net;
    open.delete(id);
    if (done.length < MAX) done.push(r);
  }
  if (firstFill == null && mountAt != null && provider?.missingVisible?.() === 0) firstFill = now() - mountAt;
}

export function failed(id) {
  counts.errors++;
  open.delete(id);
}

// ---------------- Auswertung ----------------

function st(arr) {
  const a = arr.filter((x) => x != null && isFinite(x)).sort((x, y) => x - y);
  if (!a.length) return 'keine Werte';
  const q = (p) => a[Math.min(a.length - 1, Math.floor(p * a.length))];
  const f = (x) => (x >= 100 ? Math.round(x) : x.toFixed(1)) + ' ms';
  return `n=${a.length}  Median ${f(q(0.5))}  90 % ${f(q(0.9))}  Max ${f(a[a.length - 1])}`;
}

const us = (arr) => st(arr.map((x) => x / 1000));

function drive(p) {
  if (!p) return '–';
  const m = /^([A-Za-z]:)\\/.exec(p);
  if (m) return m[1];
  if (p.startsWith('\\\\')) return 'Netzwerk';
  return p.split('/').slice(0, 3).join('/');
}

function passive() {
  const L = [];
  const by = (how) => done.filter((r) => r.how === how);
  L.push(`Gemessene Vorschaubilder: ${done.length}  (noch offen: ${open.size}, weggescrollt vor dem Laden: ${counts.dropped}, Fehler: ${counts.errors})`);
  if (firstFill != null) L.push(`Filmleiste nach dem Öffnen gefüllt: ${Math.round(firstFill)} ms`);
  L.push('');
  L.push('Sichtbar → Pfad bekannt');
  if (scan)
    L.push(
      scan.ms === '?'
        ? 'Einlesen: ACHTUNG – der Rust-Teil ist noch der alte (liefert keine Vorschaubild-Pfade). Bitte neu bauen.'
        : `Einlesen: ${scan.known} von ${scan.total} Vorschaubildern schon im Speicher, Nachsehen dauerte ${scan.ms} ms`
    );
  if (scan && scan.files != null)
    L.push(
      `Einlesen gesamt ${scan.all} ms: Dateien suchen ${scan.files} ms · Aufnahmezeiten ${scan.times} ms (${scan.timesKnown} von ${scan.total} gemerkt, Rest aus den Dateien gelesen) · Vorschaubilder nachsehen ${scan.ms} ms`
    );
  for (const how of ['list', 'batch', 'single', 'retry']) {
    const a = by(how);
    if (a.length) L.push(`  ${how.padEnd(7)} ${st(a.map((r) => (r.q != null ? r.path - r.q : null)))}`);
  }
  L.push('Pfad bekannt → Bild fertig angezeigt');
  L.push(`  gesamt  ${st(done.map((r) => r.loaded - r.shown))}`);
  L.push(`  davon Laden über asset:// (Resource Timing)  ${st(done.map((r) => r.net))}`);
  L.push('Sichtbar → Bild fertig angezeigt (das, was man sieht)');
  L.push(`  gesamt  ${st(done.map((r) => (r.q != null ? r.loaded - r.q : null)))}`);
  L.push(`Bilder, die beim Aufbau der Leiste schon bekannt waren: ${counts.loadedOther}, Laden ${st(otherNet)}`);
  L.push(`Sammelabfragen: ${counts.batches}, Bilder darin: ${counts.batchItems}, davon im Speicher: ${counts.batchHits}, Dauer ${st(batchMs)}`);
  L.push(`Lange Aufgaben der Oberfläche (> 50 ms): ${longTasks.n}, zusammen ${Math.round(longTasks.ms)} ms, längste ${Math.round(longTasks.max)} ms`);
  L.push(...frameLines());
  if (parts.size) {
    L.push('');
    L.push('Programmteile (Dauer je Aufruf)');
    const sum = (a) => a.reduce((x, y) => x + y, 0);
    for (const [k, a] of [...parts.entries()].sort((x, y) => sum(y[1]) - sum(x[1])))
      L.push(`  ${k.padEnd(32)} zusammen ${String(Math.round(sum(a))).padStart(5)} ms  ${st(a)}`);
  }
  for (const [k, e] of sizes) L.push(`  ${k}: ${e.n}× gespeichert, zuletzt ${Math.round(e.last / 1024)} KB`);
  L.push('');
  L.push('Aufrufe an Rust (seit Beginn der Messung)');
  const rows = [...cmdStats.entries()].sort((a, b) => b[1].ms.length - a[1].ms.length);
  for (const [cmd, s] of rows) L.push(`  ${cmd.padEnd(16)} ${st(s.ms)}  gleichzeitig max ${s.maxBusy}`);
  L.push(...rustSteps);
  return L;
}

function frameLines() {
  const L = [''];
  if (!frames.length) {
    L.push('Lange Bildaufbauten: keine (oder die WebView kann das nicht messen)');
    return L;
  }
  let total = 0;
  let script = 0;
  let layout = 0;
  let forced = 0;
  let before = 0;
  const src = new Map();
  for (const f of frames) {
    const end = f.startTime + f.duration;
    total += f.duration;
    if (f.styleAndLayoutStart > 0) layout += end - f.styleAndLayoutStart;
    if (f.renderStart > 0 && f.styleAndLayoutStart > 0) before += f.styleAndLayoutStart - f.renderStart;
    for (const sc of f.scripts || []) {
      script += sc.duration;
      forced += sc.forcedStyleAndLayoutDuration || 0;
      const file = (sc.sourceURL || '').split('/').pop() || '–';
      const key = `${sc.invokerType || '?'} · ${sc.invoker || '?'} · ${sc.sourceFunctionName || '(anonym)'} @ ${file}:${sc.sourceCharPosition ?? '?'}`;
      const e = src.get(key) || { n: 0, ms: 0, forced: 0, max: 0 };
      e.n++;
      e.ms += sc.duration;
      e.forced += sc.forcedStyleAndLayoutDuration || 0;
      e.max = Math.max(e.max, sc.duration);
      src.set(key, e);
    }
  }
  const r = (x) => Math.round(x);
  L.push(`Lange Bildaufbauten (> 50 ms): ${frames.length}, zusammen ${r(total)} ms`);
  L.push(`  davon Programmcode ${r(script)} ms (darin erzwungenes Layout ${r(forced)} ms)`);
  L.push(`  davon Darstellen: Animationsrahmen ${r(before)} ms, Stil + Layout + Zeichnen ${r(layout)} ms`);
  L.push(`  Rest (Bilder entpacken, Warten u. a.) ${r(Math.max(0, total - script - layout - before))} ms`);
  L.push('  Größte Verursacher im Programmcode:');
  const top = [...src.entries()].sort((a, b) => b[1].ms - a[1].ms).slice(0, 10);
  for (const [k, e] of top) L.push(`    ${String(r(e.ms)).padStart(6)} ms  ${String(e.n).padStart(4)}×  max ${r(e.max)} ms  Layout ${r(e.forced)} ms  ${k}`);
  return L;
}

// ---------------- gezielte Messungen ----------------

function loadImg(src) {
  return new Promise((res) => {
    const img = new Image();
    const s = now();
    img.onload = async () => {
      const l = now();
      try {
        await img.decode();
      } catch {
        /* egal */
      }
      res({ ok: true, total: now() - s, load: l - s, decode: now() - l, net: netTime(img.src) });
    };
    img.onerror = () => res({ ok: false, total: now() - s });
    img.src = src;
  });
}

async function bench(L) {
  const items = provider?.sample?.() || [];
  if (!items.length) {
    L.push('Keine Bilder geöffnet – für die gezielten Messungen bitte zuerst ein Shooting öffnen.');
    return;
  }
  const refs = items.map((it) => ({ raw: it.raw, main: it.main }));

  // 1. Reiner Aufruf an Rust ohne Arbeit
  let a = [];
  for (let k = 0; k < 30; k++) {
    const s = now();
    await invoke('diag_ping');
    a.push(now() - s);
  }
  L.push(`1. Leerer Aufruf an Rust, nacheinander     ${st(a)}`);
  let s = now();
  await Promise.all(Array.from({ length: 30 }, () => invoke('diag_ping')));
  L.push(`   30 leere Aufrufe gleichzeitig           ${Math.round(now() - s)} ms gesamt`);

  // 2. Was Rust pro Bild tut (innen gemessen)
  s = now();
  const d = await invoke('diag_thumbs', { items: refs });
  const round = now() - s;
  const have = d.filter((x) => x.path);
  L.push(`2. In Rust gemessen, ${d.length} Bilder (${have.length} im Speicher), Aufruf gesamt ${Math.round(round)} ms`);
  L.push(`   Dateiinfos des Originals, erster Zugriff  ${us(d.map((x) => x.stat_us))}`);
  L.push(`   Name im Speicher berechnen (2. Zugriff)   ${us(d.map((x) => x.key_us))}`);
  L.push(`   Prüfen, ob im Speicher                    ${us(d.map((x) => x.exists_us))}`);
  L.push(`   Vorschaubild-Datei lesen                  ${us(have.map((x) => x.read_us))}`);
  if (have.length) {
    const kb = have.reduce((n, x) => n + x.bytes, 0) / have.length / 1024;
    L.push(`   Größe eines Vorschaubilds im Schnitt      ${kb.toFixed(0)} KB`);
  }

  // 3. Die echten Aufrufe der App
  s = now();
  await invoke('thumbs_cached', { items: refs });
  L.push(`3. Sammelabfrage für ${refs.length} Bilder             ${Math.round(now() - s)} ms`);
  a = [];
  for (const r of refs.slice(0, 12)) {
    const t = now();
    try {
      await invoke('get_thumb', r);
    } catch {
      /* egal */
    }
    a.push(now() - t);
  }
  L.push(`   Einzelabfrage, nacheinander               ${st(a)}`);

  if (!have.length) {
    L.push('4. Keine Vorschaubilder im Speicher – Laden und Entpacken lässt sich nicht messen.');
    return;
  }
  // 4. Laden über asset:// und Entpacken. Mit Zusatz in der Adresse, damit die WebView nicht
  // ihre eigene Kopie im Arbeitsspeicher nimmt.
  const src = (p, k) => fileSrc(p) + '?diag=' + Date.now() + '-' + k;
  const probeOk = (await loadImg(src(have[0].path, 'x'))).ok;
  const mk = probeOk ? src : (p) => fileSrc(p);
  if (!probeOk) L.push('   (Hinweis: Adresse mit Zusatz geht nicht – Werte können aus dem Zwischenspeicher der WebView kommen)');
  const seq = [];
  for (const [k, x] of have.entries()) seq.push(await loadImg(mk(x.path, 's' + k)));
  const ok = seq.filter((r) => r.ok);
  L.push(`4. Vorschaubild anzeigen, nacheinander (${ok.length} von ${seq.length} geladen)`);
  L.push(`   gesamt                                    ${st(ok.map((r) => r.total))}`);
  L.push(`   davon Laden (bis load)                    ${st(ok.map((r) => r.load))}`);
  L.push(`   davon Übertragung asset://                ${st(ok.map((r) => r.net))}`);
  L.push(`   davon Entpacken (decode)                  ${st(ok.map((r) => r.decode))}`);
  s = now();
  const par = await Promise.all(have.map((x, k) => loadImg(mk(x.path, 'p' + k))));
  L.push(`   alle ${have.length} gleichzeitig                       ${Math.round(now() - s)} ms gesamt, einzeln ${st(par.filter((r) => r.ok).map((r) => r.total))}`);
}

async function startLines() {
  const b = window.__boot || {};
  let r = [];
  try {
    r = (await invoke('diag_start')) || [];
  } catch {
    return ['Start: (Rust-Teil kennt die Messung noch nicht)'];
  }
  const t0 = r[0];
  if (!t0) return [];
  const paint = performance.getEntriesByType('paint').find((e) => e.name === 'first-contentful-paint');
  const fcp = paint ? performance.timeOrigin + paint.startTime : null;
  const at = (t) => (t ? `${Math.round(t - t0)} ms` : '–');
  return [
    'Start (Zeit seit Programmstart):',
    `  Fenster angelegt ${at(r[1])} · WebView beginnt zu laden ${at(r[2])} · erstes Skript ${at(b.boot)}`,
    `  Ladebildschirm sichtbar ${at(fcp)} · Seite geladen ${at(r[3])} · alle Skripte ${at(b.main)} · Startbildschirm fertig ${at(b.ready)}`,
  ];
}

function envLines() {
  const p = provider?.info?.() || {};
  return [
    `ShotSort ${appVersion || p.version || '?'} · ${navigator.userAgent.match(/(Edg|Chrome|WebKit)\/[\d.]+/g)?.join(' ') || navigator.userAgent}`,
    `Prozessorkerne ${navigator.hardwareConcurrency}, Bildschirm-Skalierung ${devicePixelRatio}`,
    `Bilder im Shooting: ${p.items ?? '–'}, Quelle auf ${drive(p.source)}, Vorschau-Speicher auf ${drive(p.cache)}`,
    `Vorschaubilder parallel: ${p.parallel ?? '–'}, Warteschlange jetzt: ${p.queue ?? '–'}, in Arbeit: ${p.busy ?? '–'}`,
    `Hintergrundarbeit: ${p.background || '–'}`,
    `Messzeitraum: ${Math.round((now() - since) / 1000)} s · Filmleiste ${document.body.classList.contains('diag-plain') ? 'OHNE' : 'mit'} Optimierung`,
  ];
}

// ---------------- Bericht ----------------

let busy = false;
let rustSteps = [];

export async function showReport() {
  if (busy) return;
  busy = true;
  const host = document.getElementById('overlay');
  host.innerHTML = `
    <div class="modal-back">
      <div class="modal diag" role="dialog" aria-modal="true" aria-label="Zeitmessung">
        <h2>Zeitmessung Vorschaubilder</h2>
        <p class="small muted" id="diag-state">Messe … (einige Sekunden)</p>
        <textarea id="diag-text" readonly spellcheck="false"></textarea>
        <label class="row small"><input type="checkbox" id="diag-plain"${document.body.classList.contains('diag-plain') ? ' checked' : ''}> Filmleiste und Raster ohne die Optimierung beim Seitenaufbau (zum Vergleich, gilt bis zum Neustart)</label>
        <div class="actions">
          <button class="btn" data-a="reset" title="Gesammelte Werte verwerfen und neu mitmessen">Neu beginnen</button>
          <button class="btn" data-a="close">Schließen</button>
          <button class="btn primary" data-a="copy">Kopieren</button>
        </div>
      </div>
    </div>`;
  const ta = host.querySelector('#diag-text');
  const close = () => {
    host.innerHTML = '';
    document.removeEventListener('keydown', onKey, true);
  };
  const onKey = (e) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      close();
    }
  };
  document.addEventListener('keydown', onKey, true);
  host.querySelector('[data-a="close"]').onclick = close;
  host.querySelector('#diag-plain').onchange = (e) => document.body.classList.toggle('diag-plain', e.target.checked);
  host.querySelector('[data-a="reset"]').onclick = () => {
    reset();
    if (provider) mountAt = null;
    close();
  };
  host.querySelector('[data-a="copy"]').onclick = async () => {
    ta.select();
    try {
      await navigator.clipboard.writeText(ta.value);
    } catch {
      document.execCommand('copy');
    }
    host.querySelector('#diag-state').textContent = 'Kopiert – einfach in den Chat einfügen.';
  };

  rustSteps = [];
  try {
    const r = await invoke('diag_rust');
    const rows = Object.entries(r || {}).sort((a, b) => b[1].reduce((x, y) => x + y, 0) - a[1].reduce((x, y) => x + y, 0));
    if (rows.length) {
      rustSteps.push('  Arbeitsschritte im Rust-Teil (Vorschaubilder, Schärfe):');
      for (const [k, a] of rows) rustSteps.push(`    ${k.padEnd(38)} ${st(a)}`);
    }
  } catch {
    /* alter Rust-Teil */
  }
  const L = ['=== ShotSort Zeitmessung ===', ...envLines(), ...(await startLines()), '', '--- Beim Benutzen mitgemessen ---', ...passive(), '', '--- Gezielte Messungen ---'];
  ta.value = L.join('\n') + '\n…';
  try {
    await bench(L);
  } catch (e) {
    L.push('Fehler bei der Messung: ' + (e?.message || e));
  }
  ta.value = L.join('\n');
  const state = host.querySelector('#diag-state');
  if (state) state.textContent = 'Fertig. „Kopieren“ und in den Chat einfügen.';
  busy = false;
}
