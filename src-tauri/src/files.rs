//! Löschen (über einen Zwischenordner, damit Rückgängig überall funktioniert),
//! Papierkorb, Ordnerprüfung und Speichern von Einstellungen.

use crate::copy::io_msg;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Name des Zwischenordners im Quellordner. Beginnt mit einem Punkt und wird beim Einlesen ignoriert.
pub const STAGING: &str = ".shotsort-papierkorb";

#[derive(Serialize, Deserialize, Clone)]
pub struct Move {
    pub from: String,
    pub to: String,
}

/// "Löschen": Dateien in den Zwischenordner verschieben. Das geht sofort und lässt sich rückgängig machen.
/// Beim Beenden der Sitzung wandern sie in den echten Papierkorb des Systems.
pub fn stage_delete(root: &Path, files: &[String]) -> Result<Vec<Move>, String> {
    let staging = root.join(STAGING);
    let mut moves = vec![];
    for f in files {
        let from = PathBuf::from(f);
        let rel = from
            .strip_prefix(root)
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|_| PathBuf::from(from.file_name().unwrap_or_default()));
        let to = staging.join(rel);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(|e| io_msg(&e))?;
        }
        if let Err(e) = fs::rename(&from, &to) {
            // bereits verschobene Dateien zurückholen
            let _ = restore(&moves);
            return Err(io_msg(&e));
        }
        moves.push(Move {
            from: f.clone(),
            to: to.to_string_lossy().to_string(),
        });
    }
    Ok(moves)
}

pub fn restore(moves: &[Move]) -> Result<(), String> {
    let mut err = None;
    for m in moves {
        if let Err(e) = fs::rename(&m.to, &m.from) {
            err = Some(io_msg(&e));
        }
    }
    err.map_or(Ok(()), Err)
}

/// Alles im Zwischenordner in den System-Papierkorb verschieben.
pub fn flush(root: &Path) -> Result<usize, String> {
    let staging = root.join(STAGING);
    if !staging.exists() {
        return Ok(0);
    }
    let files: Vec<PathBuf> = walkdir::WalkDir::new(&staging)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .map(|e| e.into_path())
        .collect();
    let n = files.len();
    if n > 0 {
        trash::delete_all(&files).map_err(|e| format!("Papierkorb nicht erreichbar: {e}"))?;
    }
    let _ = fs::remove_dir_all(&staging);
    Ok(n)
}

pub fn trash_files(paths: &[String]) -> Result<(), String> {
    let existing: Vec<&String> = paths.iter().filter(|p| Path::new(p).exists()).collect();
    if existing.is_empty() {
        return Ok(());
    }
    trash_context()
        .delete_all(existing)
        .map_err(|e| format!("Papierkorb nicht erreichbar: {e}"))
}

/// Unter macOS über die Systemfunktion des Dateimanagers (NSFileManager) in den Papierkorb –
/// die Voreinstellung der Bibliothek lässt dafür den Finder per AppleScript fernsteuern. Das löst
/// die Rückfrage „… möchte den Finder steuern“ aus, und wer sie ablehnt, kann nie mehr löschen.
fn trash_context() -> trash::TrashContext {
    #[allow(unused_mut)]
    let mut ctx = trash::TrashContext::default();
    #[cfg(target_os = "macos")]
    {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        ctx.set_delete_method(DeleteMethod::NsFileManager);
    }
    ctx
}

/// Von uns angelegte Kopien direkt entfernen (für "Rückgängig" direkt nach dem Kopieren).
pub fn remove_files(paths: &[String]) {
    for p in paths {
        let _ = fs::remove_file(p);
    }
}

#[derive(Serialize)]
pub struct DirInfo {
    pub exists: bool,
    pub writable: bool,
    /// freier Speicher in Bytes
    pub free: u64,
}

pub fn check_dir(path: &Path) -> DirInfo {
    if !path.is_dir() {
        return DirInfo {
            exists: false,
            writable: false,
            free: 0,
        };
    }
    let probe = path.join(".shotsort-schreibtest");
    let writable = fs::write(&probe, b"ok").is_ok();
    let _ = fs::remove_file(&probe);
    let free = fs2::available_space(path).unwrap_or(0);
    DirInfo {
        exists: true,
        writable,
        free,
    }
}

/// Einfacher Speicher für Einstellungen und Sitzungen (JSON-Dateien im App-Datenordner).
pub fn store_path(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let ok = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !ok {
        return Err("Ungültiger Name".into());
    }
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    Ok(dir.join(format!("{name}.json")))
}

// ------------------------------------------------------------------ Schnellstart

/// Ordner anlegen (auch mehrere Ebenen). Vorhandene Ordner bleiben unverändert.
#[derive(Serialize)]
pub struct MissingDir {
    pub path: String,
    /// Lässt sich der Ordner neu anlegen? Nein, wenn das Laufwerk selbst fehlt (abgezogener
    /// USB-Stick, Netzlaufwerk nicht verbunden) – sonst landeten Bilder womöglich am falschen Ort.
    pub creatable: bool,
}

/// Welche dieser Ordner gibt es nicht (mehr), und lassen sie sich wieder anlegen?
pub fn missing_dirs(paths: &[String]) -> Vec<MissingDir> {
    paths
        .iter()
        .filter(|p| !Path::new(p).is_dir())
        .map(|p| MissingDir {
            path: p.clone(),
            creatable: can_create(Path::new(p)),
        })
        .collect()
}

fn can_create(p: &Path) -> bool {
    // nächster vorhandener übergeordneter Ordner
    let Some(base) = p.ancestors().skip(1).find(|a| a.is_dir()) else {
        return false;
    };
    #[cfg(windows)]
    {
        // Das Laufwerk (z. B. D:\) bzw. die Netzwerkfreigabe muss erreichbar sein
        let _ = base;
        let root: PathBuf = p
            .components()
            .take_while(|c| {
                matches!(
                    c,
                    std::path::Component::Prefix(_) | std::path::Component::RootDir
                )
            })
            .collect();
        !root.as_os_str().is_empty() && root.is_dir()
    }
    #[cfg(not(windows))]
    {
        // Unter Linux/macOS hängen Laufwerke in Sammelordnern; fehlt das Laufwerk, existiert nur
        // noch der Sammelordner – dort nichts anlegen
        let s = base.to_string_lossy();
        let mounts = ["/", "/media", "/mnt", "/run/media", "/Volumes"];
        let under_mount_root = ["/media/", "/run/media/"].iter().any(|m| {
            s.starts_with(m) && s[m.len()..].split('/').filter(|x| !x.is_empty()).count() <= 1
        });
        !mounts.contains(&s.as_ref()) && !under_mount_root
    }
}

pub fn create_dirs(paths: &[String]) -> Result<(), String> {
    for p in paths {
        fs::create_dir_all(p).map_err(|e| format!("{p}: {}", io_msg(&e)))?;
    }
    Ok(())
}

// ------------------------------------------------------------------ Speicher

/// Größe aller Dateien in einem Ordner (Bytes) und ihre Anzahl.
pub fn dir_size(dir: &Path) -> (u64, usize) {
    let mut bytes = 0;
    let mut n = 0;
    for e in walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        if e.file_type().is_file() {
            bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
            n += 1;
        }
    }
    (bytes, n)
}

/// Vorschau-Speicher leeren. Gibt die freigegebenen Bytes zurück.
/// Dateien, die gerade benutzt werden, bleiben einfach liegen.
pub fn clear_dir(dir: &Path) -> u64 {
    let mut freed = 0;
    if let Ok(it) = fs::read_dir(dir) {
        for e in it.flatten() {
            let p = e.path();
            if p.is_file() {
                let len = e.metadata().map(|m| m.len()).unwrap_or(0);
                if fs::remove_file(&p).is_ok() {
                    freed += len;
                }
            }
        }
    }
    freed
}

/// Vorschauen entfernen, die älter als `days` Tage sind. Läuft beim Start im Hintergrund.
pub fn prune_dir(dir: &Path, days: u64) {
    let limit = std::time::Duration::from_secs(days * 24 * 3600);
    let now = std::time::SystemTime::now();
    if let Ok(it) = fs::read_dir(dir) {
        for e in it.flatten() {
            let old = e
                .metadata()
                .and_then(|m| m.modified())
                .map(|t| now.duration_since(t).map_or(false, |d| d > limit))
                .unwrap_or(false);
            if old && e.path().is_file() {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

#[derive(Serialize)]
pub struct StoreFile {
    /// Name ohne .json, z. B. "sitzung-1a2b3c"
    pub name: String,
    pub bytes: u64,
}

/// Gespeicherte Dateien mit einem bestimmten Anfang auflisten (z. B. alle Sitzungen).
pub fn store_list(dir: &Path, prefix: &str) -> Vec<StoreFile> {
    let mut out = vec![];
    if let Ok(it) = fs::read_dir(dir) {
        for e in it.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if let Some(stem) = name.strip_suffix(".json") {
                if stem.starts_with(prefix) {
                    out.push(StoreFile {
                        name: stem.to_string(),
                        bytes: e.metadata().map(|m| m.len()).unwrap_or(0),
                    });
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Verschieben: Originale erst entfernen, wenn ihre Kopien nachweislich da sind
// ---------------------------------------------------------------------------

/// Ein Bild mit seinen Originaldateien und allen Kopien, die ShotSort davon angelegt hat
#[derive(serde::Deserialize)]
pub struct MoveItem {
    pub id: String,
    pub originals: Vec<String>,
    pub copies: Vec<String>,
}

#[derive(Serialize)]
pub struct MoveVerdict {
    pub id: String,
    /// Jede Originaldatei hat eine gleich große Kopie mit derselben Dateiendung
    pub ok: bool,
    /// Größe der Originale (für die Anzeige)
    pub bytes: u64,
    /// Originaldateien ohne passende Kopie (nur Dateinamen)
    pub missing: Vec<String>,
}

/// Prüft je Bild, ob jede Originaldatei (RAW, JPG, XMP …) als unveränderte Kopie in einem Zielordner
/// liegt: gleiche Dateiendung und gleiche Größe. Beim Kopieren hat ShotSort jede Kopie schon Byte
/// für Byte verglichen – hier geht es darum, ob sie noch da und unverändert ist. Ein nur bearbeitet
/// kopiertes Bild (z. B. zugeschnittenes JPG) zählt nicht: Sein Original wäre sonst verloren.
pub fn move_check(items: &[MoveItem]) -> Vec<MoveVerdict> {
    let ext = |p: &Path| {
        p.extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    };
    let len = |p: &Path| {
        fs::metadata(p)
            .ok()
            .filter(|m| m.is_file())
            .map(|m| m.len())
    };
    items
        .iter()
        .map(|it| {
            // Sicherheitsnetz: Eine „Kopie“, die in Wahrheit die Originaldatei selbst ist (gleicher Pfad,
            // auch anders geschrieben), zählt nie – sonst würde das einzige Exemplar gelöscht
            let real = |p: &str| fs::canonicalize(p).ok();
            let originals: Vec<Option<PathBuf>> = it.originals.iter().map(|o| real(o)).collect();
            let copies: Vec<(String, Option<u64>)> = it
                .copies
                .iter()
                .filter(|c| {
                    let r = real(c);
                    r.is_none() || !originals.contains(&r)
                })
                .map(|c| (ext(Path::new(c)), len(Path::new(c))))
                .collect();
            let mut bytes = 0;
            let mut missing = vec![];
            for o in &it.originals {
                let p = Path::new(o);
                let Some(size) = len(p) else {
                    // Original gibt es nicht mehr – darf auf keinen Fall als „entfernbar“ gelten,
                    // wenn wir es nicht prüfen konnten
                    missing.push(file_name(p));
                    continue;
                };
                bytes += size;
                let e = ext(p);
                if !copies.iter().any(|(ce, cl)| *ce == e && *cl == Some(size)) {
                    missing.push(file_name(p));
                }
            }
            MoveVerdict {
                id: it.id.clone(),
                ok: missing.is_empty() && !it.originals.is_empty(),
                bytes,
                missing,
            }
        })
        .collect()
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Hat das Laufwerk des Ordners einen Papierkorb? Speicherkarten, USB-Sticks und Netzlaufwerke
/// haben unter Windows keinen – dort wäre Löschen endgültig.
pub fn has_trash(path: &str) -> bool {
    #[cfg(windows)]
    {
        if path.starts_with(r"\\") {
            return false; // Netzwerkpfad
        }
        let Some(drive) = path.get(..2).filter(|d| d.ends_with(':')) else {
            return false;
        };
        let root: Vec<u16> = format!("{drive}\\")
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // 3 = DRIVE_FIXED (feste Platte, auch externe USB-Festplatten); 2 = Wechseldatenträger,
        // 4 = Netzlaufwerk, 5 = CD/DVD, 6 = RAM-Disk
        let kind = unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(root.as_ptr()) };
        kind == 3
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        true
    }
}

#[derive(Serialize)]
pub struct RemoveResult {
    pub removed: usize,
    pub failed: Vec<String>,
    /// erste Fehlermeldung, damit der Nutzer erfährt, warum
    pub error: Option<String>,
}

/// Originale entfernen: in den Papierkorb oder – wo es keinen gibt und der Nutzer zugestimmt hat –
/// endgültig.
pub fn remove_originals(paths: &[String], permanent: bool) -> RemoveResult {
    let mut removed = 0;
    let mut failed = vec![];
    let mut error = None;
    if permanent {
        for p in paths {
            match fs::remove_file(p) {
                Ok(()) => removed += 1,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    error.get_or_insert(e.to_string());
                    failed.push(p.clone());
                }
            }
        }
    } else {
        // in kleinen Gruppen, damit ein Fehler nicht alles aufhält
        for chunk in paths.chunks(50) {
            let list: Vec<String> = chunk.to_vec();
            match trash_files(&list) {
                // Erfolg gemeldet – trotzdem nachsehen: Was noch da ist, gilt als nicht entfernt
                Ok(()) => {
                    for p in &list {
                        if Path::new(p).exists() {
                            failed.push(p.clone());
                        } else {
                            removed += 1;
                        }
                    }
                }
                Err(_) => {
                    for p in chunk {
                        match trash_files(std::slice::from_ref(p)) {
                            Ok(()) if !Path::new(p).exists() => removed += 1,
                            Ok(()) => failed.push(p.clone()),
                            Err(e) => {
                                error.get_or_insert(e);
                                failed.push(p.clone());
                            }
                        }
                    }
                }
            }
        }
    }
    RemoveResult {
        removed,
        failed,
        error,
    }
}
