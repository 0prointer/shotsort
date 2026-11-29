//! Vorschaubilder: RAW-Vorschau herauslösen, Filmleisten-Miniaturen, Überbelichtungs-Maske.

use crate::edits::apply_orientation;
use crate::meta::{self, ext_lower};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use serde::Serialize;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::diag;

#[derive(Serialize)]
pub struct Preview {
    /// Datei, die die Oberfläche anzeigt
    pub src: String,
    /// Um wie viel Grad die Oberfläche das Bild drehen muss (nur bei RAW-Vorschauen nötig)
    pub rotate: i32,
}

#[derive(Serialize)]
pub struct Mask {
    pub src: String,
    /// Anteil überbelichteter Bildpunkte in Prozent
    pub percent: f64,
    /// Anteil zu dunkler Bildpunkte (reines Schwarz) in Prozent – nur bei der Belichtungs-Maske
    pub dark: f64,
}

/// Dateiinfos, aus denen der Name im Vorschau-Speicher entsteht: Größe und Änderungszeit
pub type FileMeta = (u64, Option<std::time::SystemTime>);

pub fn cache_key(path: &Path, tag: &str) -> String {
    let meta = fs::metadata(path)
        .ok()
        .map(|m| (m.len(), m.modified().ok()));
    cache_key_with(path, meta, tag)
}

/// Wie `cache_key`, aber mit schon bekannten Dateiinfos (z. B. vom Einlesen) – ergibt denselben Namen.
pub fn cache_key_with(path: &Path, meta: Option<FileMeta>, tag: &str) -> String {
    let mut h = DefaultHasher::new();
    path.hash(&mut h);
    if let Some((len, modified)) = meta {
        len.hash(&mut h);
        if let Some(t) = modified {
            t.hash(&mut h);
        }
    }
    tag.hash(&mut h);
    format!("{:016x}", h.finish())
}

// ---------------------------------------------------------------------------
// Eingebettetes JPEG in RAW-Dateien finden
// ---------------------------------------------------------------------------

/// Prüft, ob bei `start` ein vollständiges, vom Browser lesbares JPEG beginnt.
/// Gibt das Ende (exklusiv) zurück.
fn parse_jpeg(d: &[u8], start: usize) -> Option<usize> {
    let n = d.len();
    let mut i = start + 2;
    let mut sof: Option<u8> = None;
    loop {
        if i + 1 >= n || d[i] != 0xFF {
            return None;
        }
        let mut j = i + 1;
        while d[j] == 0xFF {
            j += 1;
            if j >= n {
                return None;
            }
        }
        let m = d[j];
        i = j + 1;
        match m {
            0xD9 => {
                // nur Baseline/Progressive – verlustfreie JPEGs (RAW-Daten) kann der Browser nicht zeigen
                return matches!(sof, Some(0xC0 | 0xC1 | 0xC2)).then_some(i);
            }
            0xD0..=0xD7 | 0x01 => continue,
            _ => {}
        }
        if i + 1 >= n {
            return None;
        }
        let len = ((d[i] as usize) << 8) | d[i + 1] as usize;
        if len < 2 || i + len > n {
            return None;
        }
        if (0xC0..=0xCF).contains(&m) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
            sof = Some(m);
        }
        let seg_end = i + len;
        if m == 0xDA {
            // komprimierte Bilddaten bis zum nächsten echten Marker überspringen
            let mut k = seg_end;
            loop {
                let rel = d.get(k..)?.iter().position(|&b| b == 0xFF)?;
                k += rel;
                let nb = *d.get(k + 1)?;
                if nb == 0x00 || (0xD0..=0xD7).contains(&nb) {
                    k += 2;
                } else if nb == 0xFF {
                    k += 1;
                } else {
                    break;
                }
            }
            i = k;
        } else {
            i = seg_end;
        }
    }
}

/// Größtes eingebettetes JPEG suchen (bei fast allen RAW-Formaten die Vorschau in voller Größe).
pub fn find_largest_jpeg(d: &[u8]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    let mut i = 0;
    let mut tries = 0;
    while i + 3 < d.len() && tries < 200 {
        let rel = match d[i..].windows(3).position(|w| w == [0xFF, 0xD8, 0xFF]) {
            Some(r) => r,
            None => break,
        };
        let s = i + rel;
        tries += 1;
        match parse_jpeg(d, s) {
            Some(e) => {
                if e - s > 20_000 && best.map_or(true, |(bs, be)| e - s > be - bs) {
                    best = Some((s, e));
                }
                i = e;
            }
            None => i = s + 2,
        }
    }
    best
}

/// EXIF-Block (APP1) aus einem JPEG entfernen, damit es nicht doppelt gedreht wird.
fn strip_app1(d: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(d.len());
    out.extend_from_slice(&d[..2]);
    let mut i = 2;
    while i + 4 <= d.len() && d[i] == 0xFF {
        let m = d[i + 1];
        if m == 0xDA {
            break;
        }
        let len = ((d[i + 2] as usize) << 8) | d[i + 3] as usize;
        let end = (i + 2 + len).min(d.len());
        if m != 0xE1 {
            out.extend_from_slice(&d[i..end]);
        }
        i = end;
    }
    out.extend_from_slice(&d[i.min(d.len())..]);
    out
}

/// EXIF aus dem eingebetteten JPEG eines RAWs lesen (Notlösung für z. B. CR3/RAF).
pub fn exif_from_raw_preview(raw: &Path) -> Option<exif::Exif> {
    let data = fs::read(raw).ok()?;
    let (s, e) = find_largest_jpeg(&data)?;
    meta::exif_from_bytes(data[s..e].to_vec())
}

fn raw_rotation(raw: &Path) -> i32 {
    meta::read_exif(raw)
        .map(|e| meta::orientation_to_deg(meta::orientation(&e)))
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Öffentliche Funktionen
// ---------------------------------------------------------------------------

fn is_browser_image(p: &Path) -> bool {
    matches!(ext_lower(p).as_str(), "jpg" | "jpeg" | "png")
}

pub fn preview(cache: &Path, raw: Option<&Path>, main: Option<&Path>) -> Result<Preview, String> {
    if let Some(m) = main {
        if is_browser_image(m) {
            return Ok(Preview {
                src: m.to_string_lossy().to_string(),
                rotate: 0,
            });
        }
        // TIFF in JPG umwandeln – der Browser kann TIFF nicht anzeigen
        let out = cache.join(format!("{}.jpg", cache_key(m, "tif")));
        if !out.exists() {
            let img =
                image::open(m).map_err(|e| format!("Bild konnte nicht gelesen werden: {e}"))?;
            let o = meta::read_exif(m)
                .map(|e| meta::orientation(&e))
                .unwrap_or(1);
            let img = apply_orientation(img, o);
            save_jpeg(&DynamicImage::ImageRgb8(img.to_rgb8()), &out, 92)?;
        }
        return Ok(Preview {
            src: out.to_string_lossy().to_string(),
            rotate: 0,
        });
    }
    let raw = raw.ok_or("Keine Bilddatei vorhanden")?;
    let out = cache.join(format!("{}.jpg", cache_key(raw, "raw")));
    if !out.exists() {
        let data = fs::read(raw).map_err(|e| format!("RAW konnte nicht gelesen werden: {e}"))?;
        let (s, e) =
            find_largest_jpeg(&data).ok_or("In dieser RAW-Datei wurde keine Vorschau gefunden")?;
        let tmp = unique_tmp(&out);
        fs::write(&tmp, strip_app1(&data[s..e])).map_err(|e| e.to_string())?;
        replace_file(&tmp, &out)?;
    }
    Ok(Preview {
        src: out.to_string_lossy().to_string(),
        rotate: raw_rotation(raw),
    })
}

/// Bild laden, so wie es die Oberfläche aufrecht zeigt (Ausrichtung schon angewendet).
pub fn load_upright(
    cache: &Path,
    raw: Option<&Path>,
    main: Option<&Path>,
) -> Result<DynamicImage, String> {
    let p = preview(cache, raw, main)?;
    let img = image::open(&p.src).map_err(|e| format!("Bild konnte nicht gelesen werden: {e}"))?;
    Ok(upright(img, &p, main))
}

/// Bild so drehen, wie die Oberfläche es zeigt: ein JPG/PNG anhand seiner EXIF-Daten,
/// eine RAW-Vorschau um `p.rotate`. Funktioniert auch für ein bereits verkleinertes Bild.
fn upright(img: DynamicImage, p: &Preview, main: Option<&Path>) -> DynamicImage {
    let src = Path::new(&p.src);
    if main.map_or(false, |m| is_browser_image(m) && m == src) {
        let o = meta::read_exif(src)
            .map(|e| meta::orientation(&e))
            .unwrap_or(1);
        apply_orientation(img, o)
    } else {
        match p.rotate {
            90 => img.rotate90(),
            180 => img.rotate180(),
            270 => img.rotate270(),
            _ => img,
        }
    }
}

/// Bild laden, so wie es die Oberfläche anzeigen würde – aber ohne die große RAW-Vorschau
/// als Datei im Vorschau-Speicher abzulegen (sie ist 2–8 MB groß). Für Vorschaubilder und die
/// Schärfe-Bewertung genügt sie im Arbeitsspeicher. Als Datei entsteht sie erst, wenn das Bild
/// wirklich groß angezeigt wird (`preview`). Liegt sie schon als Datei vor, wird diese genommen.
fn load_for_analysis(
    cache: &Path,
    raw: Option<&Path>,
    main: Option<&Path>,
) -> Result<(DynamicImage, Preview), String> {
    if let (None, Some(raw)) = (main, raw) {
        let out = cache.join(format!("{}.jpg", cache_key(raw, "raw")));
        if !out.exists() {
            let t = Instant::now();
            let data =
                fs::read(raw).map_err(|e| format!("RAW konnte nicht gelesen werden: {e}"))?;
            diag::record("Datei lesen (RAW)", t);
            let t = Instant::now();
            let (s, e) = find_largest_jpeg(&data)
                .ok_or("In dieser RAW-Datei wurde keine Vorschau gefunden")?;
            diag::record("Vorschau im RAW suchen", t);
            let t = Instant::now();
            let img = image::load_from_memory_with_format(&data[s..e], ImageFormat::Jpeg)
                .map_err(|e| format!("Bild konnte nicht gelesen werden: {e}"))?;
            diag::record("Entpacken (volle Größe)", t);
            // dieselben Angaben, die `preview` liefern würde (Pfad und Drehung)
            let p = Preview {
                src: out.to_string_lossy().to_string(),
                rotate: raw_rotation(raw),
            };
            return Ok((img, p));
        }
    }
    let p = preview(cache, raw, main)?;
    let t = Instant::now();
    let data = fs::read(&p.src).map_err(|e| format!("Bild konnte nicht gelesen werden: {e}"))?;
    diag::record("Datei lesen (JPG)", t);
    let t = Instant::now();
    let img = image::load_from_memory(&data)
        .map_err(|e| format!("Bild konnte nicht gelesen werden: {e}"))?;
    diag::record("Entpacken (volle Größe)", t);
    Ok((img, p))
}

/// Wo das Vorschaubild für die Filmleiste liegt.
fn thumb_path(cache: &Path, raw: Option<&Path>, main: Option<&Path>) -> Result<PathBuf, String> {
    let key_src = raw.or(main).ok_or("Keine Datei")?;
    Ok(cache.join(format!("{}.jpg", cache_key(key_src, "thumb"))))
}

/// Wie `thumb_cached`, aber mit den Dateiinfos vom Einlesen (liest sie nicht noch einmal)
pub fn thumb_cached_with(cache: &Path, key_src: &Path, meta: Option<FileMeta>) -> Option<String> {
    let p = cache.join(format!("{}.jpg", cache_key_with(key_src, meta, "thumb")));
    p.exists().then(|| p.to_string_lossy().to_string())
}

/// Pfad des Vorschaubilds, wenn es schon im Vorschau-Speicher liegt (erstellt nichts)
pub fn thumb_cached(cache: &Path, raw: Option<&Path>, main: Option<&Path>) -> Option<String> {
    thumb_path(cache, raw, main)
        .ok()
        .filter(|p| p.exists())
        .map(|p| p.to_string_lossy().to_string())
}

/// Nur für die Zeitmessung (Strg+Umschalt+D): Dauer der einzelnen Datei-Schritte eines Vorschaubilds
#[derive(serde::Serialize)]
pub struct DiagThumb {
    stat_us: u64,
    key_us: u64,
    exists_us: u64,
    read_us: u64,
    bytes: u64,
    path: Option<String>,
}

pub fn diag_thumb(cache: &Path, raw: Option<&Path>, main: Option<&Path>) -> DiagThumb {
    use std::time::Instant;
    let us = |t: Instant| t.elapsed().as_micros() as u64;
    // Dateiinfos des Originals – der erste Zugriff, so wie ihn die App beim Nachsehen braucht
    let t = Instant::now();
    if let Some(src) = raw.or(main) {
        let _ = fs::metadata(src);
    }
    let stat_us = us(t);
    // Namen im Vorschau-Speicher berechnen (liest die Dateiinfos ein zweites Mal)
    let t = Instant::now();
    let out = thumb_path(cache, raw, main).ok();
    let key_us = us(t);
    let t = Instant::now();
    let exists = out.as_ref().map_or(false, |p| p.exists());
    let exists_us = us(t);
    let t = Instant::now();
    let bytes = match (&out, exists) {
        (Some(p), true) => fs::read(p).map_or(0, |b| b.len() as u64),
        _ => 0,
    };
    let read_us = us(t);
    DiagThumb {
        stat_us,
        key_us,
        exists_us,
        read_us,
        bytes,
        path: out
            .filter(|_| exists)
            .map(|p| p.to_string_lossy().to_string()),
    }
}

/// Vorschaubild aus einem schon geladenen Bild speichern (360 Pixel, aufrecht).
fn save_thumb(
    img: &DynamicImage,
    p: &Preview,
    main: Option<&Path>,
    out: &Path,
) -> Result<(), String> {
    save_jpeg(&upright(img.thumbnail(360, 360), p, main), out, 80)
}

pub fn thumb(cache: &Path, raw: Option<&Path>, main: Option<&Path>) -> Result<String, String> {
    let out = thumb_path(cache, raw, main)?;
    if !out.exists() {
        let t_all = Instant::now();
        let (img, p) = load_for_analysis(cache, raw, main)?;
        let t = Instant::now();
        save_thumb(&img, &p, main, &out)?;
        diag::record("Vorschaubild verkleinern + speichern", t);
        diag::record("Vorschaubild erzeugen: gesamt", t_all);
    }
    Ok(out.to_string_lossy().to_string())
}

/// Rote Maske für überbelichtete Stellen. Sie hat dieselbe Ausrichtung wie das angezeigte Bild.
/// Das Bild so laden, wie die Oberfläche es im <img> zeigt (für Masken, die genau darüber liegen).
/// Ein JPG/PNG dreht der Browser selbst anhand seiner EXIF-Daten, eine RAW-Vorschau dreht die Oberfläche.
fn as_displayed(
    cache: &Path,
    raw: Option<&Path>,
    main: Option<&Path>,
) -> Result<(PathBuf, DynamicImage), String> {
    let p = preview(cache, raw, main)?;
    let src = PathBuf::from(&p.src);
    let img = image::open(&src).map_err(|e| e.to_string())?;
    let img = if main.map_or(false, |m| m == src.as_path()) {
        let o = meta::read_exif(&src)
            .map(|e| meta::orientation(&e))
            .unwrap_or(1);
        apply_orientation(img, o)
    } else {
        img
    };
    Ok((src, img))
}

fn save_mask(mask: &RgbaImage, out: &Path) -> Result<(), String> {
    if !out.exists() {
        let tmp = unique_tmp(out);
        mask.save_with_format(&tmp, ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        replace_file(&tmp, out)?;
    }
    Ok(())
}

/// Belichtungs-Maske wie in Lightroom: zu helle Stellen rot, zu dunkle blau.
/// Zu hell: ein Farbkanal erreicht die Schwelle. Zu dunkel: alle Kanäle liegen
/// genauso nah an Schwarz (255 − Schwelle), z. B. 250 → hell ab 250, dunkel bis 5.
pub fn clip_mask(
    cache: &Path,
    raw: Option<&Path>,
    main: Option<&Path>,
    threshold: u8,
) -> Result<Mask, String> {
    let (src, img) = as_displayed(cache, raw, main)?;
    let out = cache.join(format!(
        "{}.png",
        cache_key(&src, &format!("expo{threshold}"))
    ));
    let small = img.thumbnail(1600, 1600).to_rgb8();
    let low = 255 - threshold;
    let mut mask = RgbaImage::new(small.width(), small.height());
    let (mut hi, mut lo) = (0usize, 0usize);
    for (x, y, px) in small.enumerate_pixels() {
        if px.0.iter().any(|&c| c >= threshold) {
            mask.put_pixel(x, y, Rgba([255, 40, 40, 210]));
            hi += 1;
        } else if px.0.iter().all(|&c| c <= low) {
            mask.put_pixel(x, y, Rgba([40, 120, 255, 220]));
            lo += 1;
        }
    }
    save_mask(&mask, &out)?;
    let total = (small.width() as usize * small.height() as usize).max(1);
    Ok(Mask {
        src: out.to_string_lossy().to_string(),
        percent: hi as f64 * 100.0 / total as f64,
        dark: lo as f64 * 100.0 / total as f64,
    })
}

/// Schärfe-Hilfe (Fokus-Peaking): Kanten mit starkem Kontrast werden grün markiert.
/// Die Schwelle passt sich an das Bild an, damit auch weiche Motive etwas zeigen.
pub fn focus_mask(cache: &Path, raw: Option<&Path>, main: Option<&Path>) -> Result<Mask, String> {
    let (src, img) = as_displayed(cache, raw, main)?;
    let out = cache.join(format!("{}.png", cache_key(&src, "focus2")));
    let gray = img.thumbnail(2000, 2000).to_luma8();
    let (w, h) = (gray.width() as usize, gray.height() as usize);
    let mut mask = RgbaImage::new(w as u32, h as u32);
    if w < 3 || h < 3 {
        save_mask(&mask, &out)?;
        return Ok(Mask {
            src: out.to_string_lossy().to_string(),
            percent: 0.0,
            dark: 0.0,
        });
    }
    let g = gray.as_raw();
    let px = |x: usize, y: usize| g[y * w + x] as i32;
    // Sobel-Operator: Stärke der Helligkeitsänderung je Bildpunkt
    let mut mag = vec![0u16; w * h];
    let mut hist = [0u32; 2041];
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let gx = px(x + 1, y - 1) + 2 * px(x + 1, y) + px(x + 1, y + 1)
                - px(x - 1, y - 1)
                - 2 * px(x - 1, y)
                - px(x - 1, y + 1);
            let gy = px(x - 1, y + 1) + 2 * px(x, y + 1) + px(x + 1, y + 1)
                - px(x - 1, y - 1)
                - 2 * px(x, y - 1)
                - px(x + 1, y - 1);
            let m = ((gx.abs() + gy.abs()) as u32).min(2040) as u16;
            mag[y * w + x] = m;
            hist[m as usize] += 1;
        }
    }
    // die stärksten 4 % der Kanten, mindestens aber ein deutlicher Kontrast
    let total: u32 = hist.iter().sum();
    let mut acc = 0u32;
    let mut threshold = 2040u16;
    for v in (0..=2040).rev() {
        acc += hist[v];
        if acc as f64 >= total as f64 * 0.04 {
            threshold = v as u16;
            break;
        }
    }
    let threshold = threshold.max(160);
    let mut count = 0usize;
    for y in 0..h {
        for x in 0..w {
            if mag[y * w + x] >= threshold {
                mask.put_pixel(x as u32, y as u32, Rgba([60, 255, 90, 235]));
                count += 1;
            }
        }
    }
    save_mask(&mask, &out)?;
    Ok(Mask {
        src: out.to_string_lossy().to_string(),
        percent: count as f64 * 100.0 / (w * h) as f64,
        dark: 0.0,
    })
}

/// Schärfe-Wert eines Bildes (größer = schärfer). Nur zum Vergleichen innerhalb eines Shootings gedacht.
///
/// Das Bild wird in Kacheln geteilt; je Kachel zählt, wie stark sich die Helligkeit von Punkt zu Punkt
/// ändert (Laplace-Filter). Bewertet werden die schärfsten 10 % der Kacheln – so gilt ein Porträt mit
/// unscharfem Hintergrund trotzdem als scharf, solange das Motiv scharf ist. Verwackelte oder falsch
/// fokussierte Bilder haben dagegen nirgends scharfe Kacheln.
/// Das Ergebnis wird zwischengespeichert, damit jedes Bild nur einmal berechnet wird.
pub fn sharpness(cache: &Path, raw: Option<&Path>, main: Option<&Path>) -> Result<f32, String> {
    // Schlüssel aus der Originaldatei (Pfad, Größe, Änderungszeit) – unabhängig davon, ob die
    // große RAW-Vorschau schon als Datei vorliegt. Bewertet wird dasselbe Bild wie bisher.
    let key_src = raw.or(main).ok_or("Keine Datei")?;
    let out = cache.join(format!("{}.txt", cache_key(key_src, "sharp2")));
    if let Some(v) = fs::read_to_string(&out)
        .ok()
        .and_then(|s| s.trim().parse::<f32>().ok())
    {
        return Ok(v);
    }
    let t_all = Instant::now();
    let (img, p) = load_for_analysis(cache, raw, main)?;
    // Das Bild ist ohnehin geladen: Vorschaubild für die Filmleiste gleich mit speichern,
    // dann ist es da, bevor man hinscrollt (Fehler hier sind egal – dann entsteht es später)
    if let Ok(t) = thumb_path(cache, raw, main) {
        if !t.exists() {
            let s = Instant::now();
            let _ = save_thumb(&img, &p, main, &t);
            diag::record("Vorschaubild verkleinern + speichern", s);
        }
    }
    let t = Instant::now();
    let gray = img.thumbnail(1600, 1600).to_luma8();
    diag::record("Schärfe: auf 1600 px verkleinern", t);
    let t_rate = Instant::now();
    let (w, h) = (gray.width() as usize, gray.height() as usize);
    if w < 32 || h < 32 {
        return Ok(0.0);
    }
    let g = gray.as_raw();
    const TX: usize = 16;
    const TY: usize = 12;
    let mut sum = vec![0f64; TX * TY];
    let mut cnt = vec![0u32; TX * TY];
    for y in 1..h - 1 {
        let ty = (y * TY / h).min(TY - 1);
        for x in 1..w - 1 {
            let c = g[y * w + x] as i32;
            let lap = g[y * w + x - 1] as i32
                + g[y * w + x + 1] as i32
                + g[(y - 1) * w + x] as i32
                + g[(y + 1) * w + x] as i32
                - 4 * c;
            let tx = (x * TX / w).min(TX - 1);
            sum[ty * TX + tx] += (lap * lap) as f64;
            cnt[ty * TX + tx] += 1;
        }
    }
    let mut tiles: Vec<f64> = sum
        .iter()
        .zip(&cnt)
        .map(|(s, &n)| if n > 0 { s / n as f64 } else { 0.0 })
        .collect();
    tiles.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    let top = (tiles.len() / 10).max(3);
    let v = (tiles[..top].iter().sum::<f64>() / top as f64).sqrt() as f32;
    diag::record("Schärfe: berechnen", t_rate);
    let _ = fs::write(&out, format!("{v}"));
    diag::record("Schärfe: gesamt je Bild", t_all);
    Ok(v)
}

/// Speicherkarten finden: Laufwerke bzw. eingehängte Datenträger mit einem Ordner DCIM.
pub fn find_cards() -> Vec<String> {
    let mut out = Vec::new();
    #[cfg(windows)]
    {
        let sys = std::env::var("SystemDrive")
            .unwrap_or_else(|_| "C:".into())
            .to_uppercase();
        for l in b'D'..=b'Z' {
            let drive = format!("{}:", l as char);
            if drive == sys {
                continue;
            }
            let p = PathBuf::from(format!("{drive}\\DCIM"));
            if p.is_dir() {
                out.push(p.to_string_lossy().to_string());
            }
        }
    }
    #[cfg(not(windows))]
    {
        let user = std::env::var("USER").unwrap_or_default();
        let roots = [
            PathBuf::from("/Volumes"),
            PathBuf::from("/media").join(&user),
            PathBuf::from("/run/media").join(&user),
            PathBuf::from("/media"),
        ];
        for r in roots {
            if let Ok(it) = fs::read_dir(&r) {
                for e in it.flatten() {
                    let p = e.path().join("DCIM");
                    if p.is_dir() {
                        let s = p.to_string_lossy().to_string();
                        if !out.contains(&s) {
                            out.push(s);
                        }
                    }
                }
            }
        }
    }
    out
}

/// Histogramm: Häufigkeit jeder Helligkeitsstufe für Rot, Grün und Blau (je 256 Werte).
pub fn histogram(
    cache: &Path,
    raw: Option<&Path>,
    main: Option<&Path>,
) -> Result<Vec<Vec<u32>>, String> {
    let p = preview(cache, raw, main)?;
    let img = image::open(&p.src).map_err(|e| e.to_string())?;
    let small = img.thumbnail(800, 800).to_rgb8();
    let mut h = vec![vec![0u32; 256]; 3];
    for px in small.pixels() {
        h[0][px[0] as usize] += 1;
        h[1][px[1] as usize] += 1;
        h[2][px[2] as usize] += 1;
    }
    Ok(h)
}

/// Mittelgroße Vorschau (lange Kante 2048 px) – für den Vergleich vieler Bilder einer Serie.
/// Spart Arbeitsspeicher, weil nicht jedes Bild in voller Größe geladen wird.
pub fn medium(cache: &Path, raw: Option<&Path>, main: Option<&Path>) -> Result<Preview, String> {
    let key_src = raw.or(main).ok_or("Keine Datei")?;
    let out = cache.join(format!("{}.jpg", cache_key(key_src, "medium")));
    if !out.exists() {
        let img = load_upright(cache, raw, main)?;
        let img = if img.width().max(img.height()) > 2048 {
            img.resize(2048, 2048, image::imageops::FilterType::Triangle)
        } else {
            img
        };
        save_jpeg(&img, &out, 88)?;
    }
    Ok(Preview {
        src: out.to_string_lossy().to_string(),
        rotate: 0,
    })
}

/// Eindeutiger Name für eine Zwischendatei – mehrere Vorschauen können gleichzeitig entstehen.
fn unique_tmp(out: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let name = out
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    out.with_file_name(format!("{name}.{}-{n}.part", std::process::id()))
}

/// Zwischendatei an ihren Platz schieben. Hat ein gleichzeitiger Aufruf die Datei schon
/// angelegt (oder wird sie gerade angezeigt und ist gesperrt), ist das kein Fehler.
fn replace_file(tmp: &Path, out: &Path) -> Result<(), String> {
    match fs::rename(tmp, out) {
        Ok(()) => Ok(()),
        Err(_) if out.exists() => {
            let _ = fs::remove_file(tmp);
            Ok(())
        }
        Err(e) => {
            let _ = fs::remove_file(tmp);
            Err(e.to_string())
        }
    }
}

pub fn save_jpeg(img: &DynamicImage, path: &Path, quality: u8) -> Result<(), String> {
    let tmp = unique_tmp(path);
    {
        let f = fs::File::create(&tmp).map_err(|e| e.to_string())?;
        let mut w = std::io::BufWriter::new(f);
        let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut w, quality);
        DynamicImage::ImageRgb8(img.to_rgb8())
            .write_with_encoder(enc)
            .map_err(|e| e.to_string())?;
    }
    replace_file(&tmp, path)
}
