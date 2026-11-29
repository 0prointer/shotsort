// Hintergrundarbeit während einer Sitzung: Vorschaubilder vorbereiten und Schärfe erkennen.
// Die Schärfe-Erkennung rechnet für jedes Bild einen Schärfe-Wert aus (Rust: sharpness)
// und leitet daraus zwei Markierungen ab:
// - S.sharpBest: das schärfste Bild jeder Serie
// - S.blurry:    möglicherweise unscharfe Bilder
// Die Werte sind nur im Vergleich aussagekräftig: innerhalb einer Serie mit dem schärfsten Bild,
// sonst mit dem typischen Wert (Median) des ganzen Shootings. Gespeichert werden sie in der Sitzung.

import { api } from './api.js';
import { S } from './state.js';
import * as A from './actions.js';
import * as diag from './diag.js';

const SERIES_RATIO = 0.5; // in einer Serie: deutlich weniger scharf als das schärfste Bild
const SHOOT_RATIO = 0.35; // einzeln: deutlich weniger scharf als ein typisches Bild des Shootings

let token = 0;

/**
 * Fortschritt der Hintergrundarbeit – für den Hinweis unten in der Sortieransicht.
 * running: läuft gerade · rating: Schärfe-Bewertung noch nicht fertig (Filter unvollständig)
 * done/total: erledigte und anstehende Bilder dieses Laufs · since: Startzeit des Laufs
 */
export const progress = { running: false, rating: false, done: 0, total: 0, since: 0 };
let listener = null;
/** Eine Funktion, die bei jeder Änderung des Fortschritts aufgerufen wird (null = keine). */
export function onProgress(fn) {
  listener = fn;
}
const emit = () => listener?.();

// Vorschaubilder, die in dieser Sitzung schon im Hintergrund vorbereitet wurden –
// damit ein Neustart (z. B. wenn live neue Bilder kommen) nicht alles erneut anfragt
let preparedFor = null;
let prepared = new Set();

/**
 * Hintergrundarbeit starten (oder neu starten), ab dem aktuellen Bild:
 * - Schärfe bewerten (wenn eingeschaltet). Rust legt dabei das Vorschaubild gleich mit an.
 * - Vorschaubilder für die Filmleiste vorbereiten, auch für Bilder, die gerade nicht zu sehen sind –
 *   so ist das Scrollen später überall sofort flüssig.
 * Beides wartet, solange in der Filmleiste sichtbare Vorschaubilder fehlen.
 * onChange wird zwischendurch und am Ende aufgerufen (nur wenn Schärfe bewertet wird).
 */
export function startSharpness(onChange) {
  const t = ++token;
  S.sharpBest = new Set();
  S.blurry = new Set();
  // Neustart während eines laufenden Durchgangs (z. B. neue Live-Bilder): Hinweis zählt weiter
  const continued = progress.running && preparedFor === S.session;
  progress.running = false;
  progress.rating = false;
  if (!S.session) return emit();
  const sess = S.session;
  if (preparedFor !== sess) {
    preparedFor = sess;
    prepared = new Set();
  }
  const rate = S.settings.detectBlur !== false;
  if (rate) {
    sess.sharp = sess.sharp || {};
    recompute();
    onChange?.();
  }
  const needSharp = (it) => rate && !(it.id in sess.sharp);
  const needThumb = (it) => !it.thumb && !S.thumbs.has(it.id) && !prepared.has(it.id);
  // Was schon im Vorschau-Speicher liegt (z. B. beim Fortsetzen einer Sitzung), muss nicht noch
  // einmal angefragt werden – einmal gesammelt nachsehen, dann zählt der Hinweis nur echte Arbeit
  (async () => {
    // Erst die Filmleiste: Der Sammelaufruf liest die Dateiinfos aller Bilder und würde sonst die
    // sichtbaren Vorschaubilder auf demselben Datenträger aufhalten
    await new Promise((r) => setTimeout(r, 300));
    while (t === token && S.thumbLoad?.() > 0) await new Promise((r) => setTimeout(r, 150));
    if (t !== token) return;
    const ask = S.items.filter((it) => !A.isDeleted(it.id) && needThumb(it));
    if (ask.length) {
      try {
        const have = await api.thumbsCached(ask);
        ask.forEach((it, k) => have[k] && prepared.add(it.id));
      } catch {
        /* dann wird eben einzeln nachgefragt */
      }
    }
    if (t !== token) return;
    run();
  })();

  function run() {
    // ab dem aktuellen Bild nach vorne, dann der Rest – so ist zuerst fertig, was man als Nächstes sieht
    const n = S.items.length;
    const todo = [];
    for (let k = 0; k < n; k++) {
      const it = S.items[(sess.index + k) % n];
      if (!A.isDeleted(it.id) && (needSharp(it) || needThumb(it))) todo.push(it);
    }
    if (!todo.length) return emit();
    let sharpLeft = todo.filter(needSharp).length;
    if (continued) Object.assign(progress, { running: true, rating: sharpLeft > 0, total: progress.done + todo.length });
    else Object.assign(progress, { running: true, rating: sharpLeft > 0, done: 0, total: todo.length, since: Date.now() });
    emit();
    let i = 0;
    let lastShown = Date.now();
    let lastSaved = Date.now();
    const worker = async () => {
      while (t === token && i < todo.length) {
        // Vorschaubilder in der Filmleiste haben Vorrang – sonst teilen sich beide den Prozessor
        while (t === token && S.thumbLoad?.() > 0) await new Promise((r) => setTimeout(r, 150));
        if (t !== token || i >= todo.length) return;
        const it = todo[i++];
        if (needSharp(it)) {
          try {
            sess.sharp[it.id] = await api.sharpness(it);
          } catch {
            sess.sharp[it.id] = null; // nicht lesbar – keine Markierung
          }
          if (t === token) {
            // Markierungen höchstens alle 1,5 s neu bestimmen und zeigen, laufend sichern höchstens
            // alle 10 s (sonst fehlen die Werte nach Verlassen und Fortsetzen). Öfter kostet die
            // Oberfläche spürbar Zeit – bei 1000 Bildern wurde sonst über 300-mal gespeichert.
            const ms = Date.now();
            if (ms - lastShown >= 1500) {
              lastShown = ms;
              recompute();
              onChange?.();
            }
            if (ms - lastSaved >= 10000) {
              lastSaved = ms;
              A.save();
            }
          }
          if (t === token && --sharpLeft === 0) progress.rating = false;
        }
        // Vorschaubild auf der Festplatte anlegen. Meist hat es die Schärfe-Bewertung schon getan,
        // dann ist das nur eine schnelle Nachfrage. Angezeigt wird es erst, wenn das Bild ins Blickfeld
        // kommt – dann liegt es aber schon bereit.
        if (t === token && needThumb(it)) {
          try {
            await api.thumb(it);
          } catch {
            /* dann entsteht es später beim Hinscrollen */
          }
          prepared.add(it.id);
        }
        if (t === token) {
          progress.done++;
          emit();
        }
      }
    };
    // zwei gleichzeitig: schnell genug, ohne das Blättern auszubremsen
    Promise.all([worker(), worker()]).then(() => {
      if (t !== token) return;
      progress.running = false;
      progress.rating = false;
      emit();
      if (!rate) return;
      recompute();
      onChange?.();
      A.save();
    });
  }
}

export function stopSharpness() {
  token++;
  progress.running = false;
  progress.rating = false;
  emit();
}

/** Markierungen aus den vorhandenen Werten neu bestimmen. */
export function recompute() {
  diag.time('Schärfe: Markierungen bestimmen', recomputeNow);
}
function recomputeNow() {
  const best = new Set();
  const blurry = new Set();
  const sh = S.session?.sharp || {};
  const ok = (id) => sh[id] > 0 && !A.isDeleted(id);
  const inSeries = new Set();
  for (const [id, ids] of A.seriesMap()) {
    if (inSeries.has(id)) continue;
    ids.forEach((x) => inSeries.add(x));
    const alive = ids.filter((x) => !A.isDeleted(x));
    const scored = alive.filter(ok);
    if (scored.length < 2) continue;
    const sorted = [...scored].sort((a, b) => sh[b] - sh[a]);
    const top = sorted[0];
    // nur markieren, wenn es einen echten Unterschied gibt (nicht bei Kopien oder fast gleichen Bildern)
    // und erst, wenn die ganze Serie berechnet ist
    if (scored.length === alive.length && sh[top] > sh[sorted[1]] * 1.05) best.add(top);
    for (const x of scored) if (sh[x] < SERIES_RATIO * sh[top]) blurry.add(x);
  }
  const vals = Object.keys(sh).filter(ok).map((id) => sh[id]).sort((a, b) => a - b);
  if (vals.length >= 10) {
    const median = vals[vals.length >> 1];
    for (const id of Object.keys(sh)) if (ok(id) && !inSeries.has(id) && sh[id] < SHOOT_RATIO * median) blurry.add(id);
  }
  S.sharpBest = best;
  S.blurry = blurry;
}
