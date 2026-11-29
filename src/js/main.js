import { appWindow, invoke } from './api.js';
import { startAutoUpdate } from './update.js';
// Einstiegspunkt der Oberfläche: Ansichten wechseln, Tastatur, Farbschema.

import { S, nav } from './state.js';
import { loadSettings } from './store.js';
import { isMod } from './keys.js';
import * as diag from './diag.js';
import { modalOpen, setToastDuration, toast, initTooltips } from './ui.js';
import { applyTheme } from './theme.js';
import { toggleFullscreen, setImageView } from './fullscreen.js';
import * as start from './views/start.js';
import * as loading from './views/loading.js';
import * as empty from './views/empty.js';
import * as sorter from './views/sorter.js';
import * as finish from './views/finish.js';
import * as settings from './views/settings.js';
import * as trash from './views/trash.js';

// Zeitmessung (Strg+Umschalt+D): alle Skripte geladen
(window.__boot ||= {}).main = performance.timeOrigin + performance.now();

const views = { start, loading, empty, sorter, finish, settings, trash };
let current = null;
let currentName = null;

nav.go = (name, params) => {
  setImageView(name === 'sorter');
  try {
    current?.unmount?.();
  } catch (e) {
    console.error(e);
  }
  const root = document.getElementById('app');
  root.innerHTML = '';
  currentName = name;
  current = views[name].mount(root, params) || {};
};

document.addEventListener('keydown', (e) => {
  // Zeitmessung der Vorschaubilder (zur Fehlersuche)
  if (isMod(e) && e.shiftKey && e.key.toLowerCase() === 'd') {
    e.preventDefault();
    if (!modalOpen()) diag.showReport();
    return;
  }
  if (modalOpen()) return;
  const tag = e.target?.tagName;
  if ((tag === 'INPUT' || tag === 'SELECT' || tag === 'TEXTAREA') && e.key !== 'Escape') return;
  // F11 schaltet überall das Vollbild um (wie in Windows üblich)
  if (e.key === 'F11') {
    e.preventDefault();
    toggleFullscreen();
    return;
  }
  if (isMod(e) && e.key === ',') {
    e.preventDefault();
    if (currentName !== 'settings') {
      // Der Startbildschirm merkt sich vorher den gewählten Quellordner und die Zielordner
      if (current?.openSettings) current.openSettings();
      else {
        S.returnTo = currentName === 'sorter' ? 'sorter' : 'start';
        nav.go('settings');
      }
    }
    return;
  }
  current?.onKey?.(e);
});

// Rechtsklick-Menü des Browsers ausblenden (wirkt sonst fremd in einer App)
document.addEventListener('contextmenu', (e) => {
  if (!['INPUT', 'TEXTAREA'].includes(e.target?.tagName)) e.preventDefault();
});

window.addEventListener('unhandledrejection', (e) => {
  console.error(e.reason);
  toast('Fehler: ' + (e.reason?.message || e.reason), '#FF99A4');
});

// Das Fenster startet unsichtbar; unter Windows zeigt bis dahin ein Startbild Logo und Ladebalken.
// Sobald der Startbildschirm gezeichnet ist: Fenster zeigen, Startbild ausblenden.
function showWindow() {
  invoke('app_ready').catch(() => {
    try {
      appWindow().show(); // älterer Rust-Teil
    } catch {
      /* im Browser-Test gibt es kein Fenster */
    }
  });
}

async function init() {
  try {
    S.settings = await loadSettings();
    applyTheme(S.settings.theme);
    initTooltips();
    setToastDuration(S.settings.toastMs);
    nav.go('start');
    requestAnimationFrame(() => (window.__boot.ready = performance.timeOrigin + performance.now()));
  } finally {
    // erst nach dem nächsten Zeichnen zeigen, damit sofort die fertige Seite zu sehen ist
    requestAnimationFrame(() => requestAnimationFrame(showWindow));
  }
  // Still im Hintergrund nach Updates suchen (beim Start und alle 6 Stunden)
  startAutoUpdate(() => S.settings);
}

init();
