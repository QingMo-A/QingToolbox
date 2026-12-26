//! Main-window → badge handoff. The badge acknowledges a painted frame before
//! the main window is hidden. Windows animates a disposable DWM representation,
//! never resizes the real WebView, and never saves a screenshot to disk.
use std::{
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};
use tauri::{Emitter, Manager, Runtime};

const BADGE: &str = "floating-badge";
pub const PREPARE_EVENT: &str = "floating-badge:prepare";
pub const ARRIVED_EVENT: &str = "floating-badge:arrived";

#[derive(Default)]
pub struct Presentation {
    pub ready: AtomicBool,
    generation: AtomicU64,
    painted: AtomicU64,
    motion: AtomicBool,
    busy: AtomicBool,
}

impl Presentation {
    pub fn acknowledge(&self, generation: u64, motion: bool) {
        if self.generation.load(Ordering::Acquire) == generation {
            self.motion.store(motion, Ordering::Relaxed);
            self.painted.store(generation, Ordering::Release);
        }
    }
    fn current(&self, generation: u64) -> bool {
        self.generation.load(Ordering::Acquire) == generation
    }
}

pub fn cancel<R: Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(state) = app.try_state::<crate::HostState>() {
        state
            .floating_presentation
            .generation
            .fetch_add(1, Ordering::AcqRel);
    }
    #[cfg(windows)]
    if let Some(main) = app.get_webview_window("main") {
        if let Ok(hwnd) = main.hwnd() {
            unsafe {
                native::uncloak(hwnd.0 as usize);
            }
        }
    }
}

pub fn request<R: Runtime>(app: &tauri::AppHandle<R>, animate: bool) -> Result<(), String> {
    if app.get_webview_window(BADGE).is_none() {
        return Err("桌面悬浮窗不可用，已保留主窗口。".into());
    }
    let state = app.state::<crate::HostState>();
    if state
        .floating_presentation
        .busy
        .swap(true, Ordering::AcqRel)
    {
        return Ok(());
    }
    let generation = state
        .floating_presentation
        .generation
        .fetch_add(1, Ordering::AcqRel)
        + 1;
    let app = app.clone();
    let worker_app = app.clone();
    if let Err(error) = thread::Builder::new()
        .name("qing-window-to-badge".into())
        .spawn(move || {
            let state = worker_app.state::<crate::HostState>();
            struct Busy<'a>(&'a AtomicBool);
            impl Drop for Busy<'_> {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::Release);
                }
            }
            let _busy = Busy(&state.floating_presentation.busy);
            if let Err(error) = present(&worker_app, generation, animate) {
                crate::record_log(
                    &state,
                    "Warning",
                    "Window",
                    &format!("悬浮窗切换未完成：{error}"),
                );
            }
        })
    {
        app.state::<crate::HostState>()
            .floating_presentation
            .busy
            .store(false, Ordering::Release);
        return Err(format!("无法开始悬浮窗切换：{error}"));
    }
    Ok(())
}

fn present<R: Runtime>(
    app: &tauri::AppHandle<R>,
    generation: u64,
    animate: bool,
) -> Result<(), String> {
    let state = app.state::<crate::HostState>();
    let presentation = &state.floating_presentation;
    let current = || presentation.current(generation);
    let deadline = Instant::now() + Duration::from_millis(1800);
    while !presentation.ready.load(Ordering::Acquire) {
        if !current() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("悬浮窗尚未就绪，主窗口保持显示。".into());
        }
        thread::sleep(Duration::from_millis(16));
    }
    let badge = app.get_webview_window(BADGE).ok_or("悬浮窗已关闭。")?;
    let main = app.get_webview_window("main").ok_or("主窗口不可用。")?;
    if !current() {
        return Ok(());
    }
    ensure_reachable(&badge)?;
    badge
        .show()
        .and_then(|_| badge.unminimize())
        .map_err(|e| e.to_string())?;
    badge
        .emit(
            PREPARE_EVENT,
            serde_json::json!({ "generation": generation }),
        )
        .map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_millis(1500);
    while presentation.painted.load(Ordering::Acquire) != generation {
        if !current() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("悬浮窗未确认显示，主窗口保持显示。".into());
        }
        thread::sleep(Duration::from_millis(8));
    }
    if !current() {
        return Ok(());
    }
    // Commit on the UI queue. A restore/cancel queued first invalidates the
    // generation, so an old animation cannot hide a newly restored window.
    let finish = || -> Result<bool, String> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let app_for_commit = app.clone();
        app.run_on_main_thread(move || {
            let state = app_for_commit.state::<crate::HostState>();
            let result = if state.floating_presentation.current(generation) {
                let badge_visible = app_for_commit
                    .get_webview_window(BADGE)
                    .is_some_and(|badge| {
                        badge.is_visible().unwrap_or(false) && !badge.is_minimized().unwrap_or(true)
                    });
                if badge_visible {
                    app_for_commit
                        .get_webview_window("main")
                        .ok_or("主窗口不可用。".into())
                        .and_then(|window| window.hide().map(|_| true).map_err(|e| e.to_string()))
                } else {
                    Err("悬浮窗不再可见，主窗口保持显示。".into())
                }
            } else {
                Ok(false)
            };
            let _ = tx.send(result);
        })
        .map_err(|e| e.to_string())?;
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(result) => result,
            Err(error) => {
                // Invalidate a queued commit which might otherwise run after
                // its waiter timed out and the original window was restored.
                let _ = presentation.generation.compare_exchange(
                    generation,
                    generation.wrapping_add(1),
                    Ordering::AcqRel,
                    Ordering::Acquire,
                );
                Err(error.to_string())
            }
        }
    };
    let use_motion = animate
        && presentation.motion.load(Ordering::Acquire)
        && main.is_visible().unwrap_or(false)
        && !main.is_minimized().unwrap_or(true);
    #[cfg(windows)]
    let use_motion = use_motion && native::animation_enabled();
    #[cfg(windows)]
    let completed = if use_motion {
        match (main.hwnd(), badge.hwnd()) {
            (Ok(source), Ok(target)) => {
                match native::animate(source.0 as usize, target.0 as usize, &current, &finish) {
                    Ok(completed) => completed,
                    Err(error) => {
                        crate::record_log(
                            &state,
                            "Information",
                            "Window",
                            &format!("窗口收起动画已降级为直接切换：{error}"),
                        );
                        finish()?
                    }
                }
            }
            _ => finish()?,
        }
    } else {
        finish()?
    };
    #[cfg(not(windows))]
    let completed = {
        let _ = use_motion;
        finish()?
    };
    if completed && current() {
        let _ = badge.emit(
            ARRIVED_EVENT,
            serde_json::json!({ "generation": generation, "animate": use_motion }),
        );
    }
    Ok(())
}

fn ensure_reachable<R: Runtime>(badge: &tauri::WebviewWindow<R>) -> Result<(), String> {
    let monitors = badge.available_monitors().map_err(|e| e.to_string())?;
    let position = badge.outer_position().map_err(|e| e.to_string())?;
    let size = badge.outer_size().map_err(|e| e.to_string())?;
    let reachable = monitors.iter().any(|m| {
        let area = m.work_area();
        position.x >= area.position.x
            && position.y >= area.position.y
            && position.x as i64 + size.width as i64
                <= area.position.x as i64 + area.size.width as i64
            && position.y as i64 + size.height as i64
                <= area.position.y as i64 + area.size.height as i64
    });
    if !reachable {
        let monitor = badge
            .primary_monitor()
            .map_err(|e| e.to_string())?
            .ok_or("无法找到可显示悬浮窗的屏幕。")?;
        let area = monitor.work_area();
        let margin = (16.0 * monitor.scale_factor()).round() as i32;
        badge
            .set_position(tauri::PhysicalPosition::new(
                area.position.x + (area.size.width as i32 - size.width as i32 - margin).max(0),
                area.position.y + margin,
            ))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}
fn frame(source: Rect, badge: Rect, progress: f64) -> (Rect, u8) {
    let t = progress.clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - t).powi(3);
    let scale = (badge.w / source.w).min(badge.h / source.h).min(1.0) * 0.88;
    let w = source.w * (1.0 + (scale - 1.0) * eased);
    let h = source.h * (1.0 + (scale - 1.0) * eased);
    let cx = source.x
        + source.w / 2.0
        + ((badge.x + badge.w / 2.0) - (source.x + source.w / 2.0)) * eased;
    let cy = source.y
        + source.h / 2.0
        + ((badge.y + badge.h / 2.0) - (source.y + source.h / 2.0)) * eased;
    (
        Rect {
            x: cx - w / 2.0,
            y: cy - h / 2.0,
            w,
            h,
        },
        (255.0 * (1.0 - t * t)).round() as u8,
    )
}

#[cfg(windows)]
mod native {
    use super::{frame, Rect};
    use std::{
        mem, ptr, thread,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{
        Foundation::{HWND, RECT},
        Graphics::Dwm::*,
        UI::WindowsAndMessaging::*,
    };

    pub unsafe fn uncloak(hwnd: usize) {
        let value: i32 = 0;
        DwmSetWindowAttribute(
            hwnd as HWND,
            DWMWA_CLOAK as _,
            (&value as *const i32).cast(),
            4,
        );
    }
    fn check(result: i32, action: &str) -> Result<(), String> {
        if result < 0 {
            Err(format!("{action} (HRESULT {result:#x})"))
        } else {
            Ok(())
        }
    }
    unsafe fn bounds(hwnd: HWND) -> Result<Rect, String> {
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect) == 0 || rect.right <= rect.left || rect.bottom <= rect.top
        {
            return Err("窗口坐标不可用。".into());
        }
        Ok(Rect {
            x: rect.left as f64,
            y: rect.top as f64,
            w: (rect.right - rect.left) as f64,
            h: (rect.bottom - rect.top) as f64,
        })
    }
    struct Ghost {
        hwnd: HWND,
        thumbnail: isize,
        source: HWND,
        cloaked: bool,
    }
    impl Drop for Ghost {
        fn drop(&mut self) {
            unsafe {
                if self.thumbnail != 0 {
                    DwmUnregisterThumbnail(self.thumbnail);
                }
                if !self.hwnd.is_null() {
                    DestroyWindow(self.hwnd);
                }
                if self.cloaked {
                    uncloak(self.source as usize);
                }
            }
        }
    }
    impl Ghost {
        unsafe fn update(&self, rect: Rect, alpha: u8) -> Result<(), String> {
            let (w, h) = (
                rect.w.round().max(1.0) as i32,
                rect.h.round().max(1.0) as i32,
            );
            if SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                rect.x.round() as i32,
                rect.y.round() as i32,
                w,
                h,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            ) == 0
            {
                return Err("动画窗口移动失败。".into());
            }
            let properties = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                },
                fVisible: 1,
                fSourceClientAreaOnly: 0,
                ..mem::zeroed()
            };
            check(
                DwmUpdateThumbnailProperties(self.thumbnail, &properties),
                "更新窗口投影失败",
            )?;
            if SetLayeredWindowAttributes(self.hwnd, 0, alpha, LWA_ALPHA) == 0 {
                return Err("窗口淡出失败。".into());
            }
            Ok(())
        }
    }

    pub fn animation_enabled() -> bool {
        unsafe {
            let mut enabled: i32 = 1;
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                (&mut enabled as *mut i32).cast(),
                0,
            );
            enabled != 0
        }
    }

    pub fn animate(
        source: usize,
        target: usize,
        current: &impl Fn() -> bool,
        finish: &impl Fn() -> Result<bool, String>,
    ) -> Result<bool, String> {
        unsafe {
            let mut enabled = 0;
            check(DwmIsCompositionEnabled(&mut enabled), "DWM 不可用")?;
            if enabled == 0 || !animation_enabled() {
                return finish();
            }
            let from = bounds(source as HWND)?;
            let to = bounds(target as HWND)?;
            let class = "STATIC\0".encode_utf16().collect::<Vec<_>>();
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED,
                class.as_ptr(),
                ptr::null(),
                WS_POPUP,
                from.x as i32,
                from.y as i32,
                from.w as i32,
                from.h as i32,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            );
            if hwnd.is_null() {
                return Err("无法创建窗口动画投影。".into());
            }
            let mut ghost = Ghost {
                hwnd,
                thumbnail: 0,
                source: source as HWND,
                cloaked: false,
            };
            check(
                DwmRegisterThumbnail(hwnd, source as HWND, &mut ghost.thumbnail),
                "无法创建窗口投影",
            )?;
            ghost.update(from, 255)?;
            if !current() {
                return Ok(false);
            }
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            raise_badge(target as HWND);
            check(DwmFlush(), "窗口投影尚未显示")?;
            // Cloak only the on-screen representation. Its DWM content stays
            // composed and available to the live thumbnail during the motion.
            let cloak: i32 = 1;
            check(
                DwmSetWindowAttribute(
                    source as HWND,
                    DWMWA_CLOAK as _,
                    (&cloak as *const i32).cast(),
                    4,
                ),
                "无法切换窗口投影",
            )?;
            ghost.cloaked = true;
            let start = Instant::now();
            loop {
                if !current() {
                    return Ok(false);
                }
                let t = (start.elapsed().as_secs_f64() / 0.25).min(1.0);
                let (rect, alpha) = frame(from, to, t);
                ghost.update(rect, alpha)?;
                raise_badge(target as HWND);
                let mut message: MSG = mem::zeroed();
                while PeekMessageW(&mut message, hwnd, 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
                if t >= 1.0 {
                    break;
                }
                thread::sleep(Duration::from_millis(8));
            }
            finish()
        }
    }

    unsafe fn raise_badge(target: HWND) {
        // The destination must stay visible/clickable even if the user placed
        // it over the original main window or over the animation's path.
        SetWindowPos(
            target,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        #[ignore = "Briefly shows two synthetic native test surfaces; run explicitly on a Windows desktop"]
        fn dwm_representation_remains_visible_when_its_source_is_cloaked() {
            use windows_sys::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC, UpdateWindow};
            unsafe {
                let class = "STATIC\0".encode_utf16().collect::<Vec<_>>();
                let source = CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    class.as_ptr(),
                    ptr::null(),
                    WS_POPUP | 6, /* SS_WHITERECT */
                    20,
                    20,
                    100,
                    80,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null(),
                );
                assert!(!source.is_null());
                let _source_guard = Ghost {
                    hwnd: source,
                    thumbnail: 0,
                    source,
                    cloaked: false,
                };
                ShowWindow(source, SW_SHOWNOACTIVATE);
                UpdateWindow(source);
                DwmFlush();
                let hwnd = CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED,
                    class.as_ptr(),
                    ptr::null(),
                    WS_POPUP,
                    300,
                    20,
                    100,
                    80,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null(),
                );
                assert!(!hwnd.is_null());
                let mut ghost = Ghost {
                    hwnd,
                    thumbnail: 0,
                    source,
                    cloaked: false,
                };
                assert!(DwmRegisterThumbnail(hwnd, source, &mut ghost.thumbnail) >= 0);
                ghost
                    .update(
                        Rect {
                            x: 300.0,
                            y: 20.0,
                            w: 100.0,
                            h: 80.0,
                        },
                        255,
                    )
                    .unwrap();
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                DwmFlush();
                let cloak: i32 = 1;
                assert!(
                    DwmSetWindowAttribute(
                        source,
                        DWMWA_CLOAK as _,
                        (&cloak as *const i32).cast(),
                        4
                    ) >= 0
                );
                ghost.cloaked = true;
                DwmFlush();
                thread::sleep(Duration::from_millis(80));
                let dc = GetDC(ptr::null_mut());
                let color = GetPixel(dc, 350, 60);
                ReleaseDC(ptr::null_mut(), dc);
                assert_eq!(
                    color, 0x00ffffff,
                    "DWM thumbnail must show the synthetic white source, not a blank/black overlay"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn animation_preserves_aspect_and_arrives_at_badge_on_negative_coordinate_monitor() {
        let from = Rect {
            x: -1300.0,
            y: 90.0,
            w: 1100.0,
            h: 720.0,
        };
        let badge = Rect {
            x: 1800.0,
            y: -900.0,
            w: 68.0,
            h: 68.0,
        };
        assert_eq!(frame(from, badge, 0.0), (from, 255));
        let (end, alpha) = frame(from, badge, 1.0);
        assert_eq!(alpha, 0);
        assert!((end.x + end.w / 2.0 - (badge.x + 34.0)).abs() < 0.001);
        assert!((end.y + end.h / 2.0 - (badge.y + 34.0)).abs() < 0.001);
        for i in 0..=100 {
            let (rect, _) = frame(from, badge, i as f64 / 100.0);
            assert!((rect.w / rect.h - from.w / from.h).abs() < 0.001);
        }
    }
    #[test]
    fn stale_paint_acknowledgments_and_cancelled_generations_cannot_commit() {
        let state = Presentation::default();
        state.generation.store(2, Ordering::Release);
        state.acknowledge(1, true);
        assert_eq!(state.painted.load(Ordering::Acquire), 0);
        state.acknowledge(2, true);
        assert_eq!(state.painted.load(Ordering::Acquire), 2);
        state.generation.fetch_add(1, Ordering::AcqRel);
        assert!(!state.current(2));
    }
}
