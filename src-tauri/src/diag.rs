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

pub fn clear() {
    if let Ok(mut g) = TIMES.lock() {
        *g = None;
    }
}
