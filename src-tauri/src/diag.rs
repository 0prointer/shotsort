//! Zeitmessung (Strg+Umschalt+D): Dauer einzelner Arbeitsschritte im Rust-Teil.
//! Nur Zahlen im Arbeitsspeicher, höchstens 5000 je Schritt – kostet praktisch nichts.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

static TIMES: Mutex<Option<HashMap<&'static str, Vec<f32>>>> = Mutex::new(None);

/// Dauer seit `since` unter `name` mitschreiben (in Millisekunden).
pub fn record(name: &'static str, since: Instant) {
    let ms = since.elapsed().as_secs_f32() * 1000.0;
    if let Ok(mut g) = TIMES.lock() {
        let v = g.get_or_insert_with(HashMap::new).entry(name).or_default();
        if v.len() < 5000 {
            v.push(ms);
        }
    }
}

/// Alle bisher gemessenen Dauern.
pub fn all() -> HashMap<String, Vec<f32>> {
    TIMES
        .lock()
        .ok()
        .and_then(|g| {
            g.as_ref()
                .map(|m| m.iter().map(|(k, v)| (k.to_string(), v.clone())).collect())
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Start der App: wann was geschah (Millisekunden seit 1970, wie Date.now() in der Oberfläche)
// ---------------------------------------------------------------------------

/// Programmstart, Fenster angelegt, WebView beginnt bzw. beendet das Laden der Seite
static START: Mutex<[Option<u64>; 4]> = Mutex::new([None; 4]);
pub const PROGRAM: usize = 0;
pub const WINDOW: usize = 1;
pub const PAGE_STARTED: usize = 2;
pub const PAGE_FINISHED: usize = 3;

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Zeitpunkt merken – nur beim ersten Mal (z. B. erstes Laden der Seite)
pub fn mark(what: usize) {
    if let Ok(mut s) = START.lock() {
        s[what].get_or_insert(now_ms());
    }
}

pub fn start_marks() -> [Option<u64>; 4] {
    START.lock().map(|s| *s).unwrap_or([None; 4])
}

pub fn clear() {
    if let Ok(mut g) = TIMES.lock() {
        *g = None;
    }
}
