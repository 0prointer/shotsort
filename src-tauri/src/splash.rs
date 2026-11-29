//! Startbild (nur Windows): ein kleines randloses Fenster mit Logo, Namen und laufendem Balken.
//!
//! Bis Tauri das Hauptfenster samt WebView2 bereit hat, vergehen je nach Rechner mehrere Sekunden –
//! in dieser Zeit kann die Oberfläche (HTML) noch gar nichts anzeigen. Das Startbild zeichnet
//! Windows deshalb direkt, in einem eigenen Thread mit eigener Nachrichtenschleife: Es erscheint
//! sofort und bewegt sich weiter, während der Rest der App noch wartet. Sobald der Startbildschirm
//! der App fertig ist, blendet es sich aus (`close`).
//!
//! Unter Linux gibt es kein Startbild – dort startet WebKitGTK schnell genug.

#[cfg(windows)]
pub use win::{close, show};

#[cfg(not(windows))]
pub fn show() {}
#[cfg(not(windows))]
pub fn close() {}

#[cfg(windows)]
mod win {
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::time::Instant;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, DeleteDC,
        DeleteObject, DrawTextW, EndPaint, InvalidateRect, SelectObject, SetBkMode,
        SetDIBitsToDevice, SetTextColor, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_TOP, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    use windows_sys::Win32::UI::HiDpi::{
        GetDpiForSystem, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        GetSystemMetrics, KillTimer, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassExW,
        SetLayeredWindowAttributes, SetTimer, ShowWindow, TranslateMessage, CS_DROPSHADOW,
        IDC_APPSTARTING, LWA_ALPHA, MSG, SM_CXSCREEN, SM_CYSCREEN, SW_SHOWNOACTIVATE, WM_APP,
        WM_DESTROY, WM_ERASEBKGND, WM_PAINT, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
        WS_EX_TOOLWINDOW, WS_POPUP,
    };

    /// Fenster des Startbilds (0 = keins); als Zahl, damit es zwischen Threads geteilt werden kann
    static HWND_SPLASH: AtomicIsize = AtomicIsize::new(0);
    /// Schon geschlossen worden, bevor das Fenster überhaupt da war?
    static CLOSED: AtomicBool = AtomicBool::new(false);

    /// Bitte ans Fenster: ausblenden und schließen
    const WM_FADE_OUT: u32 = WM_APP + 1;
    const TIMER_FRAME: usize = 1;

    // Maße in Bildpunkten bei 100 % – wie der Ladebildschirm in index.html
    const W: i32 = 320;
    const H: i32 = 200;
    const LOGO: i32 = 64;
    const GAP: i32 = 18;
    const TEXT_H: i32 = 20;
    const BAR_W: i32 = 120;
    const BAR_H: i32 = 3;
    /// Erst nach dieser Zeit sichtbar: Ein zweiter Start (der sich sofort wieder beendet) oder ein
    /// sehr schneller Start zeigt so gar kein Startbild
    const SHOW_AFTER_MS: u128 = 150;
    const FADE_IN_MS: f32 = 180.0;
    const FADE_OUT_MS: f32 = 160.0;
    const CYCLE_MS: f32 = 1600.0;

    const ORANGE: (f32, f32, f32) = (245.0, 154.0, 46.0);

    struct State {
        start: Instant,
        shown: bool,
        fade_out: Option<Instant>,
        scale: f32,
        w: i32,
        h: i32,
        bg: (f32, f32, f32),
        text: u32,
        /// Logo, schon auf die Hintergrundfarbe gelegt (BGRA, w×w)
        logo: Vec<u8>,
        logo_px: i32,
        buf: Vec<u8>,
    }

    thread_local! {
        static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Startbild in eigenem Thread öffnen. Kehrt sofort zurück.
    pub fn show() {
        let dark = dark_theme();
        std::thread::spawn(move || unsafe { run(dark) });
    }

    /// Startbild ausblenden und schließen (darf aus jedem Thread und mehrfach aufgerufen werden).
    pub fn close() {
        CLOSED.store(true, Ordering::SeqCst);
        let h = HWND_SPLASH.load(Ordering::SeqCst);
        if h != 0 {
            unsafe {
                PostMessageW(h as HWND, WM_FADE_OUT, 0, 0);
            }
        }
    }

    /// Farbschema wie in der App: Einstellungen lesen, bei „system“ das von Windows nehmen.
    fn dark_theme() -> bool {
        let theme = std::env::var_os("APPDATA")
            .map(|d| {
                std::path::PathBuf::from(d)
                    .join("de.shotsort.app")
                    .join("einstellungen.json")
            })
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|v| v.get("theme").and_then(|t| t.as_str()).map(str::to_owned))
            .unwrap_or_else(|| "dark".into());
        match theme.as_str() {
            "light" => false,
            "system" => !windows_light_theme(),
            _ => true,
        }
    }

    fn windows_light_theme() -> bool {
        let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let name = wide("AppsUseLightTheme");
        let mut value: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let res = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_DWORD,
                null_mut(),
                &mut value as *mut u32 as *mut c_void,
                &mut size,
            )
        };
        res == 0 && value == 1
    }

    /// Logo laden, auf die Größe bringen und auf den Hintergrund legen (BGRA)
    fn load_logo(px: i32, bg: (f32, f32, f32)) -> Vec<u8> {
        let mut out = vec![0u8; (px * px * 4) as usize];
        let Ok(img) = image::load_from_memory(include_bytes!("../icons/128x128@2x.png")) else {
            return out;
        };
        let img = img
            .resize_exact(px as u32, px as u32, image::imageops::FilterType::Lanczos3)
            .to_rgba8();
        for (i, p) in img.pixels().enumerate() {
            let a = p[3] as f32 / 255.0;
            let mix = |c: u8, b: f32| (c as f32 * a + b * (1.0 - a)).round() as u8;
            out[i * 4] = mix(p[2], bg.2);
            out[i * 4 + 1] = mix(p[1], bg.1);
            out[i * 4 + 2] = mix(p[0], bg.0);
            out[i * 4 + 3] = 255;
        }
        out
    }

    unsafe fn run(dark: bool) {
        // Scharf auch bei 125 %, 150 % … Skalierung
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let scale = GetDpiForSystem() as f32 / 96.0;
        let (w, h) = ((W as f32 * scale) as i32, (H as f32 * scale) as i32);
        let bg = if dark {
            (28.0, 28.0, 28.0)
        } else {
            (243.0, 243.0, 243.0)
        };
        let text = if dark {
            rgb(168, 168, 168)
        } else {
            rgb(94, 94, 94)
        };
        let logo_px = (LOGO as f32 * scale).round() as i32;
        STATE.with(|s| {
            *s.borrow_mut() = Some(State {
                start: Instant::now(),
                shown: false,
                fade_out: None,
                scale,
                w,
                h,
                bg,
                text,
                logo: load_logo(logo_px, bg),
                logo_px,
                buf: vec![0u8; (w * h * 4) as usize],
            })
        });

        let instance = GetModuleHandleW(null());
        let class = wide("ShotSortSplash");
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.style = CS_DROPSHADOW;
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = instance;
        wc.hCursor = LoadCursorW(null_mut(), IDC_APPSTARTING);
        wc.lpszClassName = class.as_ptr();
        RegisterClassExW(&wc);

        // Mittig auf dem Hauptbildschirm – dort erscheint auch das Hauptfenster
        let x = (GetSystemMetrics(SM_CXSCREEN) - w) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - h) / 2;
        let title = wide("ShotSort");
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            x,
            y,
            w,
            h,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return;
        }
        // Windows 11: abgerundete Ecken wie bei normalen Fenstern
        let round = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as _,
            &round as *const _ as *const c_void,
            std::mem::size_of_val(&round) as u32,
        );
        SetLayeredWindowAttributes(hwnd, 0, 0, LWA_ALPHA);
        HWND_SPLASH.store(hwnd as isize, Ordering::SeqCst);
        // Wurde schon geschlossen, bevor das Fenster stand? Dann gar nicht erst zeigen
        if CLOSED.load(Ordering::SeqCst) {
            DestroyWindow(hwnd);
        } else {
            SetTimer(hwnd, TIMER_FRAME, 15, None);
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        HWND_SPLASH.store(0, Ordering::SeqCst);
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_TIMER => {
                // Zustand nur kurz ansehen; Fensterfunktionen erst danach aufrufen
                let (show_now, alpha, done) = STATE.with(|s| {
                    let mut s = s.borrow_mut();
                    let Some(st) = s.as_mut() else {
                        return (false, 0.0, true);
                    };
                    let age = st.start.elapsed().as_millis();
                    let show_now = !st.shown && age >= SHOW_AFTER_MS;
                    if show_now {
                        st.shown = true;
                    }
                    // Ein- bzw. Ausblenden über die Deckkraft des ganzen Fensters
                    let mut alpha =
                        (age.saturating_sub(SHOW_AFTER_MS) as f32 / FADE_IN_MS).min(1.0);
                    let mut done = false;
                    if let Some(t) = st.fade_out {
                        let out = 1.0 - t.elapsed().as_millis() as f32 / FADE_OUT_MS;
                        alpha = alpha.min(out);
                        done = out <= 0.0;
                    }
                    (show_now, alpha.max(0.0), done)
                });
                SetLayeredWindowAttributes(hwnd, 0, (alpha * 255.0) as u8, LWA_ALPHA);
                if show_now {
                    ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                }
                if done {
                    KillTimer(hwnd, TIMER_FRAME);
                    DestroyWindow(hwnd);
                } else {
                    InvalidateRect(hwnd, null(), 0);
                }
                0
            }
            WM_FADE_OUT => {
                STATE.with(|s| {
                    if let Some(st) = s.borrow_mut().as_mut() {
                        if !st.shown {
                            // noch gar nicht sichtbar: sofort weg
                            st.fade_out = Some(Instant::now() - std::time::Duration::from_secs(1));
                        } else if st.fade_out.is_none() {
                            st.fade_out = Some(Instant::now());
                        }
                    }
                });
                0
            }
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                paint(hwnd);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    const fn rgb(r: u8, g: u8, b: u8) -> u32 {
        r as u32 | (g as u32) << 8 | (b as u32) << 16
    }

    fn ease_in_out_quad(p: f32) -> f32 {
        if p < 0.5 {
            2.0 * p * p
        } else {
            1.0 - (-2.0 * p + 2.0).powi(2) / 2.0
        }
    }

    /// Bild in den Puffer zeichnen: Hintergrund, Logo, Balken (Text kommt danach per GDI)
    fn render(st: &mut State) -> (i32, i32) {
        let (w, h, s) = (st.w, st.h, st.scale);
        let bg = st.bg;
        for px in st.buf.chunks_exact_mut(4) {
            px[0] = bg.2 as u8;
            px[1] = bg.1 as u8;
            px[2] = bg.0 as u8;
            px[3] = 255;
        }
        // Anordnung wie im Ladebildschirm: Logo, Name, Balken – zusammen mittig
        let total = ((LOGO + GAP + TEXT_H + GAP + BAR_H) as f32 * s) as i32;
        let top = (h - total) / 2;
        let lx = (w - st.logo_px) / 2;
        for row in 0..st.logo_px {
            let y = top + row;
            if y < 0 || y >= h {
                continue;
            }
            let src = (row * st.logo_px * 4) as usize;
            let dst = ((y * w + lx) * 4) as usize;
            let n = (st.logo_px * 4) as usize;
            st.buf[dst..dst + n].copy_from_slice(&st.logo[src..src + n]);
        }
        let text_top = top + ((LOGO + GAP) as f32 * s) as i32;

        // Balken: Spur und ein „Komet“, der beschleunigt, sich in der Mitte dehnt und mit
        // ausblendendem Schweif durchläuft
        let bw = BAR_W as f32 * s;
        let bh = (BAR_H as f32 * s).round().max(2.0) as i32;
        let bx = (w as f32 - bw) / 2.0;
        let by = text_top + ((TEXT_H + GAP) as f32 * s) as i32;
        let p = (st.start.elapsed().as_millis() as f32 % CYCLE_MS) / CYCLE_MS;
        let e = ease_in_out_quad(p);
        let len = 0.22 + 0.3 * (std::f32::consts::PI * p).sin();
        let head = 1.25 * e; // rechtes Ende, läuft von links hinein und rechts hinaus
        let tail = head - len;
        let track = (128.0, 128.0, 128.0);
        for x in 0..(bw.ceil() as i32) {
            // Abdeckung des Bildpunkts (weiche Kanten an den Enden der Spur)
            let cov = (bw - x as f32).clamp(0.0, 1.0);
            let u0 = x as f32 / bw;
            let u = (x as f32 + 0.5) / bw;
            let mut col = mix(bg, track, 0.25 * cov);
            // Komet: vom Schweif (schwach) zum Kopf (voll)
            if u >= tail && u0 <= head {
                let k = ((u - tail) / len).clamp(0.0, 1.0);
                let a = (0.15 + 0.85 * k.powf(1.6)) * cov;
                // weiche Kante am Kopf
                let edge = ((head - u0) * bw).clamp(0.0, 1.0);
                col = mix(col, ORANGE, a * edge);
            }
            let px = bx as i32 + x;
            for yy in 0..bh {
                let y = by + yy;
                if px < 0 || px >= w || y < 0 || y >= h {
                    continue;
                }
                let i = ((y * w + px) * 4) as usize;
                st.buf[i] = col.2 as u8;
                st.buf[i + 1] = col.1 as u8;
                st.buf[i + 2] = col.0 as u8;
            }
        }
        (text_top, ((TEXT_H as f32) * s) as i32)
    }

    fn mix(a: (f32, f32, f32), b: (f32, f32, f32), t: f32) -> (f32, f32, f32) {
        (
            a.0 + (b.0 - a.0) * t,
            a.1 + (b.1 - a.1) * t,
            a.2 + (b.2 - a.2) * t,
        )
    }

    unsafe fn paint(hwnd: HWND) {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            let Some(st) = s.as_mut() else { return };
            let (text_top, text_h) = render(st);
            let (w, h) = (st.w, st.h);
            // Erst im Speicher zeichnen, dann in einem Rutsch ins Fenster (kein Flackern)
            let mem = CreateCompatibleDC(hdc);
            let bmp = CreateCompatibleBitmap(hdc, w, h);
            let old = SelectObject(mem, bmp as _);
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w;
            bi.bmiHeader.biHeight = -h; // von oben nach unten
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            bi.bmiHeader.biCompression = BI_RGB as _;
            SetDIBitsToDevice(
                mem,
                0,
                0,
                w as u32,
                h as u32,
                0,
                0,
                0,
                h as u32,
                st.buf.as_ptr() as *const c_void,
                &bi,
                DIB_RGB_COLORS,
            );
            let face = wide("Segoe UI");
            let font = CreateFontW(
                -((15.0 * st.scale).round() as i32),
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                0, // DEFAULT_CHARSET
                0,
                0,
                5, // CLEARTYPE_QUALITY
                0,
                face.as_ptr(),
            );
            let old_font = SelectObject(mem, font as _);
            SetBkMode(mem, TRANSPARENT as _);
            SetTextColor(mem, st.text);
            let mut rc = RECT {
                left: 0,
                top: text_top,
                right: w,
                bottom: text_top + text_h,
            };
            let mut label = wide("ShotSort");
            DrawTextW(
                mem,
                label.as_mut_ptr(),
                -1,
                &mut rc,
                DT_CENTER | DT_TOP | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(mem, old_font);
            DeleteObject(font as _);
            BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
            SelectObject(mem, old);
            DeleteObject(bmp as _);
            DeleteDC(mem);
        });
        EndPaint(hwnd, &ps);
    }
}
