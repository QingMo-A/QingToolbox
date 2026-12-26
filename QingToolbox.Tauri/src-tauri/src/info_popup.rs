//! Screen-corner notification stack. One transparent, non-activating window
//! holds every card, so the page draws all motion at the display's own rate
//! while the native window stays put. Only the cards take the pointer: the
//! rest of the window is click-through, kept in step by a light cursor poll.
use crate::{device_diagnostics as diag, device_pairing::ForwardedNotification, HostState};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};
use tauri::{Emitter, EventTarget, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

pub(crate) const WINDOW_LABEL: &str = "info-popup";
const EVENT: &str = "qing:info-popup-changed";
const QUEUE_LIMIT: usize = 16;
const HIT_LIMIT: usize = 32;
const COPY_LIMIT: usize = 8192;
// Logical pixels. Cards keep `MARGIN` from the work area. On the anchored side
// the window reaches the monitor edge, so a card can slide in from beyond it;
// elsewhere it leaves `SHADOW` of room for the card's shadow.
const CARD_WIDTH: f64 = 360.0;
const MARGIN: f64 = 16.0;
const SHADOW: f64 = 36.0;
const MAX_HEIGHT: f64 = 760.0;
static TRACKING: AtomicBool = AtomicBool::new(false);

/// Where the stack window sits, in physical pixels, and where the page puts
/// the cards inside it, in CSS pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placement {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    scale: f64,
    inset_x: f64,
    inset_y: f64,
    card_width: f64,
}

#[derive(Clone, Copy, Debug)]
struct Area {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

/// A rectangle of the page that takes the pointer, in CSS pixels.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
pub(crate) struct HitRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Default)]
pub(crate) struct InfoPopupQueue {
    filters: crate::notification_rules::Filters,
    items: VecDeque<ForwardedNotification>, // Oldest first.
    announced: Vec<String>,
    placed: Option<Placement>,
    hit: Vec<HitRect>,
    capture: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Snapshot {
    items: Vec<ForwardedNotification>,
    corner: String,
    dismiss_seconds: u32,
    animation: bool,
    duration_ms: u32,
    inset_x: f64,
    inset_y: f64,
    card_width: f64,
}

impl InfoPopupQueue {
    pub(crate) fn load() -> Self {
        Self { filters: crate::notification_rules::Filters::load(), ..Self::default() }
    }

    fn prune_filtered(&mut self) {
        self.items.retain(|item| !self.filters.blocks(item));
        self.announced.retain(|id| self.items.iter().any(|item| item.id == *id));
    }

    pub(crate) fn enqueue(&mut self, item: ForwardedNotification) -> bool {
        if self.filters.blocks(&item) {
            return false;
        }
        if self.items.iter().any(|queued| queued.id == item.id) {
            return false;
        }
        if self.items.len() >= QUEUE_LIMIT {
            if let Some(dropped) = self.items.pop_front() {
                self.announced.retain(|id| *id != dropped.id);
            }
        }
        self.items.push_back(item);
        true
    }

    pub(crate) fn remove(&mut self, id: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|item| item.id != id);
        self.announced.retain(|announced| announced != id);
        self.items.len() != before
    }

    fn item(&self, id: &str) -> Option<&ForwardedNotification> {
        self.items.iter().find(|item| item.id == id)
    }

    /// The page reports what it draws; anything else stays click-through.
    pub(crate) fn set_hit_region(&mut self, rects: Vec<HitRect>, capture: bool) -> bool {
        let valid = |value: f64| value.is_finite() && value.abs() <= 100_000.0;
        if rects.len() > HIT_LIMIT
            || rects.iter().any(|rect| {
                ![rect.x, rect.y, rect.width, rect.height]
                    .into_iter()
                    .all(valid)
                    || rect.width < 0.0
                    || rect.height < 0.0
            })
        {
            return false;
        }
        self.hit = rects;
        self.capture = capture;
        true
    }

    /// Physical cursor position against the reported rectangles.
    fn takes_pointer(&self, x: f64, y: f64) -> bool {
        let Some(placed) = self.placed else {
            return false;
        };
        let (x, y) = (
            (x - f64::from(placed.x)) / placed.scale,
            (y - f64::from(placed.y)) / placed.scale,
        );
        let inside_window = x >= 0.0
            && y >= 0.0
            && x < f64::from(placed.width) / placed.scale
            && y < f64::from(placed.height) / placed.scale;
        inside_window
            && (self.capture
                || self.hit.iter().any(|rect| {
                    x >= rect.x
                        && y >= rect.y
                        && x < rect.x + rect.width
                        && y < rect.y + rect.height
                }))
    }

    fn unannounced(&mut self) -> Vec<String> {
        let fresh: Vec<String> = self
            .items
            .iter()
            .filter(|item| !self.announced.contains(&item.id))
            .map(|item| item.id.clone())
            .collect();
        self.announced.extend(fresh.iter().cloned());
        fresh
    }
}

#[tauri::command]
pub(crate) fn filter_popup(
    window: WebviewWindow,
    state: tauri::State<'_, HostState>,
    id: String,
    mode: String,
) -> Result<(), &'static str> {
    crate::ensure_info_popup_window(&window).map_err(|_| "denied")?;
    {
        let mut queue = state.info_popup.lock().map_err(|_| "busy")?;
        let item = queue.item(&id).ok_or("expired")?.clone();
        queue.filters.add(&item, &mode)?;
        queue.prune_filtered();
    }
    present(window.app_handle().clone());
    Ok(())
}

#[tauri::command]
pub(crate) fn notification_rules(
    window: WebviewWindow,
    state: tauri::State<'_, HostState>,
    peer_id: String,
    remove: Option<crate::notification_rules::Rule>,
) -> Result<Vec<crate::notification_rules::Rule>, &'static str> {
    crate::ensure_main_window(&window).map_err(|_| "denied")?;
    let mut queue = state.info_popup.lock().map_err(|_| "busy")?;
    queue.filters.manage(&peer_id, remove)
}

pub(crate) fn is_popup_label(label: &str) -> bool {
    label == WINDOW_LABEL
}

/// Cards hang from the screen edge they are anchored to: a "…Bottom" corner
/// puts the newest card at the bottom, a "…Top" corner at the top.
pub(crate) fn anchors_to_bottom(corner: &str) -> bool {
    corner.ends_with("Bottom")
}

fn place(monitor: Area, work: Area, scale: f64, corner: &str) -> Placement {
    let scale = scale.clamp(0.5, 4.0);
    let px = |logical: f64| (logical * scale).round() as i32;
    let margin = px(MARGIN).min(work.width / 8).min(work.height / 8).max(0);
    let card = px(CARD_WIDTH).min(work.width - 2 * margin).max(1);
    let shadow = px(SHADOW);
    let (x, right, inset) = if corner.starts_with("left") {
        let card_left = work.x + margin;
        let left = monitor.x.min(card_left);
        (left, card_left + card + shadow, card_left - left)
    } else {
        let card_right = work.x + work.width - margin;
        let right = (monitor.x + monitor.width).max(card_right);
        (card_right - card - shadow, right, right - card_right)
    };
    let height = px(MAX_HEIGHT).min(work.height).max(1);
    let y = if anchors_to_bottom(corner) {
        work.y + work.height - height
    } else {
        work.y
    };
    Placement {
        x,
        y,
        width: (right - x).max(1) as u32,
        height: height as u32,
        scale,
        inset_x: f64::from(inset) / scale,
        inset_y: f64::from(margin) / scale,
        card_width: f64::from(card) / scale,
    }
}

fn placement(window: &WebviewWindow, corner: &str) -> Option<Placement> {
    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten())?;
    let work = monitor.work_area();
    let area = |position: &PhysicalPosition<i32>, size: &PhysicalSize<u32>| Area {
        x: position.x,
        y: position.y,
        width: size.width.min(i32::MAX as u32) as i32,
        height: size.height.min(i32::MAX as u32) as i32,
    };
    Some(place(
        area(monitor.position(), monitor.size()),
        area(&work.position, &work.size),
        monitor.scale_factor(),
        corner,
    ))
}

pub(crate) fn snapshot(state: &HostState) -> Option<Snapshot> {
    let settings = state.settings.lock().ok()?.snapshot();
    let queue = state.info_popup.lock().ok()?;
    let placed = queue.placed?;
    Some(Snapshot {
        items: queue.items.iter().cloned().collect(),
        corner: settings.info_popup_corner,
        dismiss_seconds: settings.info_popup_dismiss_seconds.clamp(3, 60),
        animation: settings.info_popup_animation,
        duration_ms: settings.info_popup_duration_ms.clamp(100, 2000),
        inset_x: placed.inset_x,
        inset_y: placed.inset_y,
        card_width: placed.card_width,
    })
}

fn raise(window: &WebviewWindow) {
    // Shown topmost windows do not always land above newer topmost ones.
    // Raise explicitly, without activating or taking keyboard focus.
    #[cfg(windows)]
    if let Ok(hwnd) = window.hwnd() {
        let hwnd = hwnd.0 as isize;
        let _ = window.run_on_main_thread(move || {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
                SWP_NOSIZE,
            };
            unsafe {
                SetWindowPos(
                    hwnd as _,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                );
            }
        });
    }
    #[cfg(not(windows))]
    let _ = window;
}

// Window work happens on a detached worker, never inside an invoke handler;
// the gate keeps placement and visibility changes in order.
pub(crate) fn present(app: tauri::AppHandle) {
    thread::spawn(move || {
        let state = app.state::<HostState>();
        let Ok(_gate) = state.info_popup_layout_gate.lock() else {
            return;
        };
        let Some(window) = app.get_webview_window(WINDOW_LABEL) else {
            return;
        };
        let Ok(settings) = state.settings.lock().map(|store| store.snapshot()) else {
            return;
        };
        if state
            .info_popup
            .lock()
            .map_or(true, |queue| queue.items.is_empty())
        {
            if let Ok(mut queue) = state.info_popup.lock() {
                queue.placed = None;
                queue.hit.clear();
                queue.capture = false;
            }
            let _ = window.hide();
            let _ = app.emit_to(EventTarget::webview_window(WINDOW_LABEL), EVENT, ());
            return;
        }
        // Anchor to the host's monitor, not to wherever the hidden stack last was.
        let anchor = app
            .get_webview_window("main")
            .unwrap_or_else(|| window.clone());
        let Some(target) = placement(&anchor, &settings.info_popup_corner) else {
            return;
        };
        let visible = window.is_visible().unwrap_or(false);
        let placed = state.info_popup.lock().ok().and_then(|queue| queue.placed);
        if !visible || placed != Some(target) {
            // Position first: crossing monitors may rescale the window before it is sized.
            let position = PhysicalPosition::new(target.x, target.y);
            let _ = window.set_position(position);
            let _ = window.set_size(PhysicalSize::new(target.width, target.height));
            let _ = window.set_position(position);
            if let Ok(mut queue) = state.info_popup.lock() {
                queue.placed = Some(target);
                if !visible {
                    queue.hit.clear();
                    queue.capture = false;
                }
            }
        }
        if !visible {
            let _ = window.set_ignore_cursor_events(true);
            if window.show().is_err() {
                let newest = state
                    .info_popup
                    .lock()
                    .ok()
                    .and_then(|queue| queue.items.back().map(|item| item.id.clone()));
                diag::record(
                    diag::Level::Error,
                    diag::Event::NotificationPopupFailed,
                    diag::Reason::Unexpected,
                    None,
                    newest.as_deref(),
                    true,
                );
                return;
            }
            raise(&window);
        }
        let fresh = state
            .info_popup
            .lock()
            .map(|mut queue| queue.unannounced())
            .unwrap_or_default();
        for id in fresh {
            diag::record(
                diag::Level::Information,
                diag::Event::NotificationPopupShown,
                diag::Reason::None,
                None,
                Some(&id),
                false,
            );
        }
        let _ = app.emit_to(EventTarget::webview_window(WINDOW_LABEL), EVENT, ());
        track_pointer(app.clone());
    });
}

/// The page has already played the card's exit.
pub(crate) fn dismiss(app: &tauri::AppHandle, id: &str) {
    let removed = app
        .state::<HostState>()
        .info_popup
        .lock()
        .is_ok_and(|mut queue| queue.remove(id));
    if removed {
        present(app.clone());
    }
}

#[cfg(windows)]
fn cursor() -> Option<(f64, f64)> {
    use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};
    let mut point = POINT { x: 0, y: 0 };
    (unsafe { GetCursorPos(&mut point) } != 0).then(|| (f64::from(point.x), f64::from(point.y)))
}
#[cfg(not(windows))]
fn cursor() -> Option<(f64, f64)> {
    None
}

/// While the stack is shown, let the pointer through everywhere except the
/// cards. One poll per frame is a cursor read and a few rectangle tests.
fn track_pointer(app: tauri::AppHandle) {
    if TRACKING.swap(true, Ordering::AcqRel) {
        return;
    }
    thread::spawn(move || {
        let mut through = None;
        loop {
            let state = app.state::<HostState>();
            let Some(window) = app.get_webview_window(WINDOW_LABEL) else {
                break;
            };
            let Ok(queue) = state.info_popup.lock() else {
                break;
            };
            if queue.placed.is_none() {
                break;
            }
            let takes = cursor().is_some_and(|(x, y)| queue.takes_pointer(x, y));
            drop(queue);
            if through != Some(!takes) && window.set_ignore_cursor_events(!takes).is_ok() {
                through = Some(!takes);
            }
            thread::sleep(Duration::from_millis(12));
        }
        TRACKING.store(false, Ordering::Release);
        // A stack shown again between the last check and the reset above
        // found the flag still set; pick it up rather than leave it inert.
        let shown = app
            .state::<HostState>()
            .info_popup
            .lock()
            .is_ok_and(|queue| queue.placed.is_some());
        if shown {
            track_pointer(app);
        }
    });
}

/// Copy text the card shows: the whole message or a piece of it.
pub(crate) fn copy(state: &HostState, id: &str, text: &str) -> bool {
    if text.trim().is_empty() || text.chars().count() > COPY_LIMIT {
        return false;
    }
    let shown = state.info_popup.lock().is_ok_and(|queue| {
        queue.item(id).is_some_and(|item| {
            let whole = format!("{}\n{}", item.title, item.body);
            text == whole || item.title.contains(text) || item.body.contains(text)
        })
    });
    shown && write_clipboard(text)
}

#[cfg(windows)]
fn write_clipboard(text: &str) -> bool {
    use windows_sys::Win32::{
        Foundation::GlobalFree,
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
        },
    };
    const CF_UNICODETEXT: u32 = 13;
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return false;
        }
        let written = EmptyClipboard() != 0 && {
            let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
            let target = if memory.is_null() {
                std::ptr::null_mut()
            } else {
                GlobalLock(memory).cast::<u16>()
            };
            if target.is_null() {
                if !memory.is_null() {
                    GlobalFree(memory);
                }
                false
            } else {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
                GlobalUnlock(memory);
                // On success the clipboard owns the memory.
                let set = !SetClipboardData(CF_UNICODETEXT, memory).is_null();
                if !set {
                    GlobalFree(memory);
                }
                set
            }
        };
        CloseClipboard();
        written
    }
}
#[cfg(not(windows))]
fn write_clipboard(_: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(id: &str) -> ForwardedNotification {
        ForwardedNotification {
            source_device: None,
            id: id.into(),
            device_name: "Phone".into(),
            app_name: "Messages".into(),
            title: "Title".into(),
            body: "Your code is 482913".into(),
        }
    }
    fn area(x: i32, y: i32, width: i32, height: i32) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn queue_keeps_order_drops_the_oldest_and_ignores_repeats() {
        let mut queue = InfoPopupQueue::default();
        for index in 0..QUEUE_LIMIT + 2 {
            assert!(queue.enqueue(item(&index.to_string())));
        }
        assert!(!queue.enqueue(item("5")));
        assert_eq!(queue.items.len(), QUEUE_LIMIT);
        assert_eq!(queue.items.front().unwrap().id, "2");
        assert_eq!(queue.unannounced().len(), QUEUE_LIMIT);
        assert!(queue.unannounced().is_empty());
        assert!(queue.remove("7"));
        assert!(!queue.remove("7"));
        assert!(!queue.announced.contains(&"7".to_string()));
        assert!(queue.item("8").is_some());
    }

    #[test]
    fn stack_window_reaches_the_anchored_screen_edge_on_every_corner() {
        let monitor = area(-1920, 0, 1920, 1080);
        let work = area(-1920, 0, 1920, 1040);
        for corner in ["rightTop", "rightBottom", "leftTop", "leftBottom"] {
            let placed = place(monitor, work, 1.0, corner);
            let right = placed.x + placed.width as i32;
            if corner.starts_with("left") {
                assert_eq!(placed.x, -1920);
                assert_eq!(right, -1920 + 16 + 360 + 36);
            } else {
                assert_eq!(right, 0);
                assert_eq!(placed.x, -16 - 360 - 36);
            }
            assert_eq!(placed.inset_x, 16.0);
            assert_eq!(placed.inset_y, 16.0);
            assert_eq!(placed.card_width, 360.0);
            assert!(placed.y >= 0 && placed.y + placed.height as i32 <= 1040);
            if anchors_to_bottom(corner) {
                assert_eq!(placed.y + placed.height as i32, 1040);
            } else {
                assert_eq!(placed.y, 0);
            }
        }
    }

    #[test]
    fn a_side_taskbar_is_crossed_and_high_dpi_stays_in_css_pixels() {
        // Taskbar on the right: cards keep clear of it, but slide in across it.
        let placed = place(
            area(0, 0, 2560, 1440),
            area(0, 0, 2460, 1440),
            2.0,
            "rightTop",
        );
        assert_eq!(placed.x + placed.width as i32, 2560);
        assert_eq!(placed.inset_x, (100.0 + 32.0) / 2.0);
        assert_eq!(placed.card_width, 360.0);
        assert_eq!(placed.height, 1440);
        // A small work area still fits a card.
        let tiny = place(
            area(0, 0, 320, 240),
            area(0, 0, 320, 240),
            1.0,
            "leftBottom",
        );
        assert!(tiny.card_width <= 320.0 && tiny.card_width > 0.0);
        assert!(tiny.height <= 240);
    }

    #[test]
    fn only_reported_card_rectangles_take_the_pointer() {
        let mut queue = InfoPopupQueue::default();
        assert!(!queue.takes_pointer(10.0, 10.0));
        queue.placed = Some(place(
            area(0, 0, 1920, 1080),
            area(0, 0, 1920, 1040),
            1.5,
            "rightTop",
        ));
        let placed = queue.placed.unwrap();
        let at = |x: f64, y: f64| {
            (
                f64::from(placed.x) + x * placed.scale,
                f64::from(placed.y) + y * placed.scale,
            )
        };
        assert!(queue.set_hit_region(
            vec![HitRect {
                x: 20.0,
                y: 16.0,
                width: 200.0,
                height: 90.0
            }],
            false
        ));
        let (x, y) = at(30.0, 20.0);
        assert!(queue.takes_pointer(x, y));
        let (x, y) = at(30.0, 200.0);
        assert!(!queue.takes_pointer(x, y));
        // A drag keeps the pointer anywhere in the window, but not outside it.
        assert!(queue.set_hit_region(Vec::new(), true));
        assert!(queue.takes_pointer(x, y));
        assert!(!queue.takes_pointer(-5.0, -5.0));
        for bad in [f64::NAN, f64::INFINITY, 1e9] {
            assert!(!queue.set_hit_region(
                vec![HitRect {
                    x: bad,
                    y: 0.0,
                    width: 1.0,
                    height: 1.0
                }],
                false
            ));
        }
        assert!(!queue.set_hit_region(
            vec![
                HitRect {
                    x: 0.0,
                    y: 0.0,
                    width: 1.0,
                    height: 1.0
                };
                HIT_LIMIT + 1
            ],
            false
        ));
    }

    #[test]
    fn window_authorization_accepts_only_the_stack_window() {
        assert!(is_popup_label(WINDOW_LABEL));
        for label in ["main", "info-popup-1", "info-popup-", "module-launcher"] {
            assert!(!is_popup_label(label));
        }
    }
}
