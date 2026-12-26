//! Only a native file drop on a displayed device row can initiate a transfer.
use super::{HostState, FLOATING_BADGE_WINDOW_LABEL as BADGE};
use std::{
    cell::RefCell,
    sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering::Relaxed},
    time::{Duration, Instant},
};
use tauri::{DragDropEvent, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewWindow};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON},
        WindowsAndMessaging::*,
    },
};
const ROW: usize = 54;
const HEADER: usize = 64;
const WIDTH: usize = 230;
const LIMIT: usize = 4;
static EXPANDED: AtomicBool = AtomicBool::new(false);
static DRAGGING: AtomicBool = AtomicBool::new(false);
pub fn begin_drag() {
    DRAGGING.store(true, Relaxed);
}
static WHEEL: AtomicI32 = AtomicI32::new(0);
static HANDLE: AtomicIsize = AtomicIsize::new(0);
thread_local! {static PANEL:RefCell<Option<Panel>>=const {RefCell::new(None)};}
pub fn expanded() -> bool {
    EXPANDED.load(Relaxed)
}

pub use qing_island::file_drop::Target;
struct Panel {
    targets: Vec<Target>,
    origin: PhysicalPosition<i32>,
    scale: f64,
    up: bool,
    first: usize,
    hover: Option<usize>,
    entered: bool,
    scrolled: Option<Instant>,
    released: Option<Instant>,
    hook: HHOOK,
}
fn row(x: f64, y: f64, up: bool, first: usize, len: usize) -> Option<usize> {
    let top = if up { 4.0 } else { HEADER as f64 };
    if !(6.0..(WIDTH - 6) as f64).contains(&x) || y < top {
        return None;
    }
    let slot = ((y - top) / ROW as f64).floor() as usize;
    (slot < LIMIT && first + slot < len && (y - top) % (ROW as f64) < 51.0).then_some(first + slot)
}
impl Panel {
    fn notify(&self, w: &WebviewWindow) {
        let _=w.emit_to(BADGE,"badge:targets",serde_json::json!({"items":self.targets.iter().skip(self.first).take(LIMIT).collect::<Vec<_>>(),"total":self.targets.len(),"first":self.first,"up":self.up,"hover":self.hover}));
    }
    fn hit(&self, x: f64, y: f64) -> Option<usize> {
        row(
            x / self.scale,
            y / self.scale,
            self.up,
            self.first,
            self.targets.len(),
        )
    }
}
unsafe extern "system" fn wheel(code: i32, msg: WPARAM, data: LPARAM) -> LRESULT {
    if code >= 0 && msg == WM_MOUSEWHEEL as usize && data != 0 {
        let mouse = &*(data as *const MSLLHOOKSTRUCT);
        let mut r = RECT::default();
        if GetWindowRect(HANDLE.load(Relaxed) as HWND, &mut r) != 0
            && mouse.pt.x >= r.left
            && mouse.pt.x < r.right
            && mouse.pt.y >= r.top
            && mouse.pt.y < r.bottom
        {
            WHEEL.fetch_add((mouse.mouseData >> 16) as i16 as i32, Relaxed);
            return 1;
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, msg, data)
}
fn open(w: &WebviewWindow) {
    if expanded() || !w.is_visible().unwrap_or(false) {
        return;
    }
    let (Ok(origin), Ok(scale), Ok(Some(m))) =
        (w.outer_position(), w.scale_factor(), w.current_monitor())
    else {
        return;
    };
    let targets = w.state::<HostState>().devices.badge_targets();
    let height = HEADER + 4 + ROW * targets.len().clamp(1, LIMIT);
    let area = m.work_area();
    let width = (WIDTH as f64 * scale).round() as i32;
    let h = (height as f64 * scale).round() as i32;
    let bottom = area.position.y + area.size.height as i32;
    let up = origin.y + h > bottom;
    let extent = super::badge_extent(w.app_handle());
    let y = if up {
        origin.y + (extent * scale).round() as i32 - h
    } else {
        origin.y
    };
    let x = origin.x - ((WIDTH as f64 - extent) * scale / 2.0).round() as i32;
    let pos = PhysicalPosition::new(
        x.min(area.position.x + area.size.width as i32 - width)
            .max(area.position.x),
        y.min(bottom - h).max(area.position.y),
    );
    EXPANDED.store(true, Relaxed);
    if w.set_size(LogicalSize::new(WIDTH as f64, height as f64))
        .is_err()
    {
        EXPANDED.store(false, Relaxed);
        return;
    }
    let _ = w.set_position(pos);
    WHEEL.store(0, Relaxed);
    let mut hook = std::ptr::null_mut();
    if targets.len() > LIMIT {
        if let Ok(hwnd) = w.hwnd() {
            HANDLE.store(hwnd.0 as isize, Relaxed);
            hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(wheel), std::ptr::null_mut(), 0) };
        }
    }
    let panel = Panel {
        targets,
        origin,
        scale,
        up,
        first: 0,
        entered: false,
        scrolled: None,
        hover: None,
        released: None,
        hook,
    };
    panel.notify(w);
    PANEL.with(|p| p.replace(Some(panel)));
}
fn close(w: &WebviewWindow) {
    let Some(p) = PANEL.with(|p| p.take()) else {
        return;
    };
    if !p.hook.is_null() {
        unsafe {
            UnhookWindowsHookEx(p.hook);
        }
    }
    HANDLE.store(0, Relaxed);
    let _ = w.emit_to(BADGE, "badge:targets", serde_json::Value::Null);
    let extent = super::badge_extent(w.app_handle());
    let _ = w.set_size(LogicalSize::new(extent, extent));
    let _ = w.set_position(p.origin);
    EXPANDED.store(false, Relaxed);
}
fn tick(w: &WebviewWindow, drag: bool, down: bool, cancel: bool) {
    if !expanded() {
        if drag && down && !cancel {
            open(w)
        }
        return;
    }
    if cancel || !w.is_visible().unwrap_or(false) {
        close(w);
        return;
    }
    let end = PANEL.with(|p| {
        let mut panel = p.borrow_mut();
        let Some(p) = panel.as_mut() else { return true };
        if !down {
            return p.released.get_or_insert_with(Instant::now).elapsed()
                > Duration::from_millis(180);
        }
        if !drag && !p.entered {
            return p.released.get_or_insert_with(Instant::now).elapsed()
                > Duration::from_millis(350);
        }
        p.released = None;
        let delta = WHEEL.swap(0, Relaxed);
        if delta != 0 {
            p.scrolled = Some(Instant::now());
            let max = p.targets.len().saturating_sub(LIMIT);
            p.first = (p.first as i32 - delta.signum()).clamp(0, max as i32) as usize;
            p.hover = None;
            if let Ok(pos) = w.outer_position() {
                let mut pt = POINT::default();
                if unsafe { GetCursorPos(&mut pt) } != 0 {
                    p.hover = p.hit((pt.x - pos.x) as f64, (pt.y - pos.y) as f64);
                }
            }
            p.notify(w);
        }
        false
    });
    if end {
        close(w)
    }
}

pub fn event(w: &WebviewWindow, event: &DragDropEvent) {
    match event {
        DragDropEvent::Enter {
            paths, position, ..
        } if !paths.is_empty() => {
            let existing = expanded();
            open(w);
            PANEL.with(|p| {
                if let Some(p) = p.borrow_mut().as_mut() {
                    p.entered = true;
                    if existing {
                        p.hover = p.hit(position.x, position.y);
                        p.notify(w);
                    }
                    p.released = None;
                }
            });
        }
        DragDropEvent::Over { position } => PANEL.with(|p| {
            if let Some(p) = p.borrow_mut().as_mut() {
                let hit = p.hit(position.x, position.y);
                if p.hover != hit {
                    p.hover = hit;
                    p.notify(w);
                }
            }
        }),
        DragDropEvent::Leave => PANEL.with(|p| {
            if let Some(p) = p.borrow_mut().as_mut() {
                p.entered = false;
                p.hover = None;
                p.notify(w);
            }
        }),
        DragDropEvent::Drop { position, paths } => {
            let target = PANEL.with(|p| {
                let panel = p.borrow();
                let p = panel.as_ref()?;
                let index = p.hit(position.x, position.y)?;
                if !p.entered
                    || p.hover != Some(index)
                    || WHEEL.load(Relaxed) != 0
                    || p.scrolled
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(75))
                {
                    return None;
                }
                p.targets.get(index).cloned()
            });
            close(w);
            let Some(device) = target else { return };
            dispatch(w.app_handle().clone(), device, paths.clone());
        }
        _ => {}
    }
}

pub fn dispatch(app: tauri::AppHandle, device: Target, paths: Vec<std::path::PathBuf>) {
    std::thread::spawn(move || {
        let problem = if paths.is_empty()
            || paths.len() > 100
            || paths
                .iter()
                .any(|f| !f.is_absolute() || f.to_str().is_none() || !f.is_file())
        {
            Some("请选择 1 至 100 个普通文件，不支持文件夹。".to_owned())
        } else {
            app.state::<HostState>()
                .devices
                .transfer_target(&device.id)
                .err()
        };
        let paths = if problem.is_some() { Vec::new() } else { paths };
        // The main WebView owns the queue even while the badge is visible.
        if problem.is_some() {
            qing_island::file_drop::feedback("attention");
            super::show_main_window(&app);
        }
        let _ = app.emit_to(
            "main",
            "badge:send",
            serde_json::json!({"device":device,"paths":paths,"problem":problem}),
        );
    });
}

// Shell drag visuals are a hint only. OLE's file drop supplies the actual paths.
pub unsafe fn shell_drag() -> bool {
    let class: Vec<u16> = "SysDragImage\0".encode_utf16().collect();
    let image = FindWindowW(class.as_ptr(), std::ptr::null());
    if !image.is_null() && IsWindowVisible(image) != 0 {
        return true;
    }
    let mut gui = GUITHREADINFO::default();
    gui.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
    if GetGUIThreadInfo(0, &mut gui) == 0 || gui.hwndCapture.is_null() {
        return false;
    }
    let mut name = [0u16; 80];
    let n = GetClassNameW(gui.hwndCapture, name.as_mut_ptr(), 80);
    matches!(
        String::from_utf16_lossy(&name[..n as usize]).as_str(),
        "CLIPBRDWNDCLASS" | "OleDragDropWndClass" | "DragDropWndClass"
    )
}
pub fn install(w: &WebviewWindow) {
    let Ok(hwnd) = w.hwnd() else { return };
    let raw = hwnd.0 as isize;
    let badge = w.clone();
    std::thread::spawn(move || {
        let mut was_down = false;
        let mut sample: Option<(i32, Instant)> = None;
        let mut cancelled = false;
        loop {
            let handle = raw as HWND;
            if unsafe { IsWindow(handle) } == 0 {
                break;
            }
            if !expanded() && unsafe { IsWindowVisible(handle) } == 0 {
                std::thread::sleep(Duration::from_millis(280));
                continue;
            }
            let down = unsafe { GetAsyncKeyState(VK_LBUTTON as i32) < 0 };
            if DRAGGING.load(Relaxed) {
                if down {
                    let mut rect = RECT::default();
                    if unsafe { GetWindowRect(handle, &mut rect) } != 0 {
                        if let Some((x, at)) = sample.replace((rect.left, Instant::now())) {
                            let speed = (rect.left - x) as f64 / at.elapsed().as_secs_f64().max(0.008);
                            let _ = badge.emit_to(BADGE, "badge:motion", (speed / 1600.).clamp(-1., 1.));
                        }
                    }
                    std::thread::sleep(Duration::from_millis(16));
                    continue;
                }
                sample = None;
                DRAGGING.store(false, Relaxed);
                let _ = badge.emit_to(BADGE, "badge:motion", serde_json::Value::Null);
            }
            if !down {
                cancelled = false;
            } else if unsafe { GetAsyncKeyState(VK_ESCAPE as i32) < 0 } {
                cancelled = true;
            }
            if down || expanded() || was_down {
                let drag = down && unsafe { shell_drag() };
                let cancel = cancelled;
                let copy = badge.clone();
                if badge
                    .run_on_main_thread(move || tick(&copy, drag, down, cancel))
                    .is_err()
                {
                    break;
                }
            }
            was_down = down;
            std::thread::sleep(Duration::from_millis(if down || expanded() {
                28
            } else {
                80
            }));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_visible_rows_accept_files() {
        assert_eq!(row(100., 30., false, 0, 6), None);
        assert_eq!(row(100., 65., false, 0, 6), Some(0));
        assert_eq!(row(100., 65., false, 2, 6), Some(2));
        assert_eq!(row(100., 166., true, 2, 6), Some(5));
        assert_eq!(row(100., 220., true, 2, 6), None);
        assert_eq!(row(100., 116., false, 0, 6), None);
        assert_eq!(row(100., 65., false, 0, 0), None);
    }
}
