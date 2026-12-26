//! Host-owned module notifications and structured dialogs. No HTML or scripts.
use crate::{
    module_api::HostCapability,
    module_services::{authorize, error, Ticket},
    CommandError, HostState,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{Manager, PhysicalPosition, PhysicalSize, Url, WebviewWindow};

const PREFIX: &str = "host-module-dialog-";
const EVENT: &str = "qing:module-dialog-appearance";
type Reply = Result<Option<DialogResult>, CommandError>;

#[derive(Default)]
pub(crate) struct Popups {
    sequence: AtomicU64,
    dialogs: Mutex<BTreeMap<String, Pending>>,
    notifications: Mutex<BTreeMap<String, VecDeque<Instant>>>,
}
struct Pending {
    ticket: Ticket,
    request: DialogRequest,
    origin: Url,
    sender: tauri::async_runtime::Sender<Reply>,
    /// Where the calling window shows through the dialog, in CSS pixels.
    owner: Option<OwnerRect>,
}

/// The dialog window covers the window that asked for it. The page dims just
/// that window's area and centres the card on it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
struct OwnerRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Frame {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    owner: OwnerRect,
}

#[derive(Clone, Copy, Debug)]
struct Bounds {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

/// Cover the owner, but never smaller than a dialog needs nor outside the
/// work area; a small owner gets a larger window centred on it.
fn frame(owner: Bounds, work: Bounds, scale: f64) -> Frame {
    let scale = scale.clamp(0.5, 4.0);
    let width = owner
        .width
        .max((480.0 * scale) as i32)
        .min(work.width)
        .max(1);
    let height = owner
        .height
        .max((420.0 * scale) as i32)
        .min(work.height)
        .max(1);
    let x = (owner.x + (owner.width - width) / 2).clamp(work.x, work.x + work.width - width);
    let y = (owner.y + (owner.height - height) / 2).clamp(work.y, work.y + work.height - height);
    Frame {
        x,
        y,
        width: width as u32,
        height: height as u32,
        owner: OwnerRect {
            x: f64::from(owner.x - x) / scale,
            y: f64::from(owner.y - y) / scale,
            width: f64::from(owner.width) / scale,
            height: f64::from(owner.height) / scale,
        },
    }
}

/// The owner as drawn: Windows reports a decorated window's outer size with
/// its invisible resize borders, so ask DWM for the visible frame.
fn visible_bounds(window: &WebviewWindow) -> Option<Bounds> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::RECT,
            Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS},
        };
        if let Ok(hwnd) = window.hwnd() {
            let mut rect = RECT::default();
            let read = unsafe {
                DwmGetWindowAttribute(
                    hwnd.0 as _,
                    DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                    (&mut rect as *mut RECT).cast(),
                    std::mem::size_of::<RECT>() as u32,
                )
            };
            if read == 0 && rect.right > rect.left && rect.bottom > rect.top {
                return Some(Bounds {
                    x: rect.left,
                    y: rect.top,
                    width: rect.right - rect.left,
                    height: rect.bottom - rect.top,
                });
            }
        }
    }
    let position = window.outer_position().ok()?;
    let size = window.outer_size().ok()?;
    Some(Bounds {
        x: position.x,
        y: position.y,
        width: size.width.min(i32::MAX as u32) as i32,
        height: size.height.min(i32::MAX as u32) as i32,
    })
}

fn owner_frame(owner: &WebviewWindow) -> Option<Frame> {
    let bounds = visible_bounds(owner)?;
    let monitor = owner
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| owner.primary_monitor().ok().flatten())?;
    let work = monitor.work_area();
    Some(frame(
        bounds,
        Bounds {
            x: work.position.x,
            y: work.position.y,
            width: work.size.width.min(i32::MAX as u32) as i32,
            height: work.size.height.min(i32::MAX as u32) as i32,
        },
        monitor.scale_factor(),
    ))
}

fn text(value: &str, limit: usize, multiline: bool) -> bool {
    value.chars().count() <= limit
        && !value
            .chars()
            .any(|c| c.is_control() && !(multiline && matches!(c, '\n' | '\r' | '\t')))
}
fn id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}
fn parse<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, CommandError> {
    if serde_json::to_vec(&value).map_or(true, |v| v.len() > 65536) {
        return Err(error("moduleUiInvalid", "弹窗参数超过大小限制。"));
    }
    serde_json::from_value(value)
        .map_err(|_| error("moduleUiInvalid", "弹窗参数无效或包含未知字段。"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NotificationRequest {
    title: String,
    message: String,
}
#[derive(Serialize)]
pub(crate) struct NotificationReceipt {
    id: String,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum InputType {
    #[default]
    Text,
    Password,
}
#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum ButtonVariant {
    Primary,
    #[default]
    Secondary,
    Danger,
    Ghost,
}
fn input_limit() -> usize {
    2048
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Input {
    id: String,
    label: String,
    #[serde(default)]
    value: String,
    #[serde(default)]
    placeholder: String,
    #[serde(default, rename = "type")]
    input_type: InputType,
    #[serde(default = "input_limit")]
    max_length: usize,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Button {
    id: String,
    label: String,
    #[serde(default)]
    variant: ButtonVariant,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DialogRequest {
    title: String,
    #[serde(default)]
    labels: Vec<String>,
    #[serde(default)]
    inputs: Vec<Input>,
    // Required so button IDs have explicit semantics for the caller.
    buttons: Vec<Button>,
}
impl DialogRequest {
    fn validate(&self) -> Result<(), CommandError> {
        let fail = || error("moduleUiInvalid", "弹窗的文本、控件数量或标识无效。");
        if self.title.trim().is_empty()
            || !text(&self.title, 160, false)
            || self.labels.len() > 8
            || self.labels.iter().any(|v| !text(v, 4000, true))
            || self.inputs.len() > 4
            || self.buttons.is_empty()
            || self.buttons.len() > 4
        {
            return Err(fail());
        }
        let mut ids = BTreeSet::new();
        for input in &self.inputs {
            if !id(&input.id)
                || !ids.insert(&input.id)
                || input.label.trim().is_empty()
                || !text(&input.label, 80, false)
                || !text(&input.placeholder, 160, false)
                || input.max_length == 0
                || input.max_length > 4096
                || !text(&input.value, input.max_length, false)
            {
                return Err(fail());
            }
        }
        ids.clear();
        for button in &self.buttons {
            if !id(&button.id)
                || !ids.insert(&button.id)
                || button.label.trim().is_empty()
                || !text(&button.label, 80, false)
            {
                return Err(fail());
            }
        }
        Ok(())
    }
    fn validate_result(&self, result: &DialogResult) -> Result<(), CommandError> {
        if !self.buttons.iter().any(|b| b.id == result.button_id)
            || result.values.len() != self.inputs.len()
            || self.inputs.iter().any(|i| {
                result
                    .values
                    .get(&i.id)
                    .map_or(true, |v| !text(v, i.max_length, false))
            })
        {
            return Err(error(
                "moduleUiResultInvalid",
                "弹窗返回的按钮或输入内容无效。",
            ));
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DialogResult {
    button_id: String,
    values: BTreeMap<String, String>,
}

impl Popups {
    fn allow_notification(&self, owner: &str) -> Result<(), CommandError> {
        let mut all = self
            .notifications
            .lock()
            .map_err(|_| error("stateUnavailable", "信息弹窗状态不可用。"))?;
        let now = Instant::now();
        all.retain(|_, times| {
            while times
                .front()
                .is_some_and(|v| now.duration_since(*v) >= Duration::from_secs(10))
            {
                times.pop_front();
            }
            !times.is_empty()
        });
        let times = all.entry(owner.into()).or_default();
        if times.len() >= 5 {
            return Err(error(
                "moduleNotificationRateLimited",
                "模块信息弹窗发送过于频繁，请稍后重试。",
            ));
        }
        times.push_back(now);
        Ok(())
    }
    fn reserve(
        &self,
        ticket: Ticket,
        request: DialogRequest,
        origin: Url,
    ) -> Result<(String, tauri::async_runtime::Receiver<Reply>), CommandError> {
        let mut dialogs = self
            .dialogs
            .lock()
            .map_err(|_| error("stateUnavailable", "弹窗状态不可用。"))?;
        if dialogs.len() >= 4
            || dialogs
                .values()
                .any(|v| v.ticket.module_id == ticket.module_id)
        {
            return Err(error(
                "moduleDialogBusy",
                "已有模块弹窗正在等待操作，请先完成或关闭。",
            ));
        }
        let label = format!("{PREFIX}{}", self.sequence.fetch_add(1, Ordering::Relaxed));
        let (sender, receiver) = tauri::async_runtime::channel(1);
        dialogs.insert(
            label.clone(),
            Pending {
                ticket,
                request,
                origin,
                sender,
                owner: None,
            },
        );
        Ok((label, receiver))
    }
    fn resolve(&self, label: &str, result: Reply) {
        let pending = self
            .dialogs
            .lock()
            .ok()
            .and_then(|mut all| all.remove(label));
        if let Some(pending) = pending {
            let _ = pending.sender.try_send(result);
        }
    }
    fn set_owner(&self, label: &str, owner: OwnerRect) {
        if let Some(pending) = self
            .dialogs
            .lock()
            .ok()
            .as_mut()
            .and_then(|all| all.get_mut(label))
        {
            pending.owner = Some(owner);
        }
    }
    fn contains(&self, label: &str) -> bool {
        self.dialogs.lock().is_ok_and(|all| all.contains_key(label))
    }
    pub(crate) fn cancel_owner(&self, owner: &str) {
        let labels = self
            .dialogs
            .lock()
            .map(|all| {
                all.iter()
                    .filter(|(_, v)| v.ticket.module_id == owner)
                    .map(|(k, _)| k.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for label in labels {
            self.resolve(&label, Ok(None));
        }
    }
}

/// A receipt means enqueued, not that the user has read the notification.
pub(crate) fn notify(
    window: &WebviewWindow,
    value: Value,
) -> Result<NotificationReceipt, CommandError> {
    let ticket = authorize(window, HostCapability::ShowNotification, false)?;
    let request: NotificationRequest = parse(value)?;
    if request.title.trim().is_empty()
        || !text(&request.title, 160, false)
        || !text(&request.message, 4000, true)
    {
        return Err(error("moduleUiInvalid", "信息弹窗的标题或正文无效。"));
    }
    let state = window.app_handle().state::<HostState>();
    state.module_popups.allow_notification(&ticket.module_id)?;
    let receipt = NotificationReceipt {
        id: format!(
            "module-popup-{}",
            state.module_popups.sequence.fetch_add(1, Ordering::Relaxed)
        ),
    };
    let item = crate::device_pairing::ForwardedNotification {
        source_device: None,
        id: receipt.id.clone(),
        device_name: ticket.record.name.chars().take(160).collect(),
        app_name: format!("模块 · {}", ticket.module_id),
        title: request.title,
        body: request.message,
    };
    state
        .info_popup
        .lock()
        .map_err(|_| error("stateUnavailable", "信息弹窗状态不可用。"))?
        .enqueue(item);
    crate::present_info_popup(window.app_handle().clone());
    Ok(receipt)
}

pub(crate) async fn show_dialog(window: &WebviewWindow, value: Value) -> Reply {
    let ticket = authorize(window, HostCapability::ShowDialog, true)?;
    let request: DialogRequest = parse(value)?;
    request.validate()?;
    let app = window.app_handle();
    let origin = app
        .get_webview_window("main")
        .and_then(|w| w.url().ok())
        .ok_or_else(|| error("moduleDialogUnavailable", "宿主弹窗界面不可用。"))?;
    let (label, mut receiver) =
        app.state::<HostState>()
            .module_popups
            .reserve(ticket.clone(), request, origin.clone())?;
    let owner = window.clone();
    let worker_label = label.clone();
    let worker_ticket = ticket.clone();
    // Creating WebView2 on an invoke/UI thread can deadlock. No state mutex is
    // held across window creation, user interaction or this async receive.
    thread::spawn(move || {
        let app = owner.app_handle();
        let state = app.state::<HostState>();
        let valid = || {
            authorize(&owner, HostCapability::ShowDialog, true)
                .is_ok_and(|v| worker_ticket.same_session(&v))
        };
        if !state.module_popups.contains(&worker_label) || !valid() {
            state.module_popups.resolve(&worker_label, Ok(None));
            return;
        }
        let build = (|| -> tauri::Result<WebviewWindow> {
            let builder = tauri::WebviewWindowBuilder::new(
                app,
                &worker_label,
                tauri::WebviewUrl::App("index.html?surface=module-dialog".into()),
            )
            .title(format!("{} · QingToolbox", worker_ticket.record.name))
            .inner_size(520.0, 600.0)
            .resizable(false)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .skip_taskbar(true)
            .disable_drag_drop_handler()
            .visible(false)
            .on_navigation(move |url| dialog_page(url, &origin));
            let builder = builder.parent(&owner)?;
            builder.center().build()
        })();
        // Cover the calling window and hold it while the dialog is open, so
        // the answer cannot be outrun by more input to the module behind it.
        let release = |owner: &WebviewWindow| {
            let _ = owner.set_enabled(true);
        };
        let dialog = match build {
            Ok(dialog) => dialog,
            Err(_) => {
                state.module_popups.resolve(
                    &worker_label,
                    Err(error("moduleDialogUnavailable", "未能创建宿主弹窗。")),
                );
                return;
            }
        };
        if let Some(frame) = owner_frame(&owner) {
            let position = PhysicalPosition::new(frame.x, frame.y);
            let _ = dialog.set_position(position);
            let _ = dialog.set_size(PhysicalSize::new(frame.width, frame.height));
            let _ = dialog.set_position(position);
            state.module_popups.set_owner(&worker_label, frame.owner);
        }
        let _ = owner.set_enabled(false);
        let close_app = app.clone();
        let close_label = worker_label.clone();
        let close_owner = owner.clone();
        dialog.on_window_event(move |event| {
            if matches!(
                event,
                tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed
            ) {
                release(&close_owner);
                close_app
                    .state::<HostState>()
                    .module_popups
                    .resolve(&close_label, Ok(None));
            }
        });
        let started = Instant::now();
        while state.module_popups.contains(&worker_label) {
            if !valid() {
                state.module_popups.resolve(&worker_label, Ok(None));
                break;
            }
            if started.elapsed() >= Duration::from_secs(300) {
                state.module_popups.resolve(
                    &worker_label,
                    Err(error("moduleDialogExpired", "模块弹窗已超时。")),
                );
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
        // Enable the owner first, so Windows hands activation back to it.
        release(&owner);
        let _ = dialog.close();
    });
    let result = receiver
        .recv()
        .await
        .ok_or_else(|| error("moduleDialogUnavailable", "宿主弹窗未能返回结果。"))??;
    // Never deliver an answer to a replaced/unloaded process generation.
    if result.is_some()
        && !authorize(window, HostCapability::ShowDialog, true)
            .is_ok_and(|v| ticket.same_session(&v))
    {
        return Err(error(
            "moduleUiSessionChanged",
            "模块已关闭、卸载或被更新，弹窗结果已取消。",
        ));
    }
    Ok(result)
}

fn dialog_page(url: &Url, origin: &Url) -> bool {
    url.scheme() == origin.scheme()
        && url.host_str() == origin.host_str()
        && url.port() == origin.port()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/index.html"
        && url.query() == Some("surface=module-dialog")
        // The shared shell imports Vue's hash history, which adds `#/` even
        // on standalone host surfaces. It is not a different document.
        && matches!(url.fragment(), None | Some("/"))
}
fn read_pending(
    window: &WebviewWindow,
) -> Result<(Ticket, DialogRequest, Option<OwnerRect>), CommandError> {
    let state = window.app_handle().state::<HostState>();
    let all = state
        .module_popups
        .dialogs
        .lock()
        .map_err(|_| error("stateUnavailable", "弹窗状态不可用。"))?;
    let pending = all
        .get(window.label())
        .ok_or_else(|| error("moduleDialogUnauthorized", "仅当前宿主弹窗可以访问此请求。"))?;
    if !window
        .url()
        .is_ok_and(|url| dialog_page(&url, &pending.origin))
    {
        return Err(error("moduleDialogUnauthorized", "弹窗页面来源无效。"));
    }
    Ok((
        pending.ticket.clone(),
        pending.request.clone(),
        pending.owner,
    ))
}

/// Only the host-created dialog surface can read its request or return input.
pub(crate) fn snapshot(window: &WebviewWindow) -> Result<Value, CommandError> {
    let (ticket, request, owner) = read_pending(window)?;
    let state = window.app_handle().state::<HostState>();
    let mut value = appearance(&state)?;
    value
        .as_object_mut()
        .unwrap()
        .extend(serde_json::Map::from_iter([
            ("id".into(), json!(window.label())),
            ("moduleId".into(), json!(ticket.module_id)),
            ("moduleName".into(), json!(ticket.record.name)),
            ("request".into(), json!(request)),
            ("ownerRect".into(), json!(owner)),
        ]));
    Ok(value)
}
pub(crate) fn appearance(state: &HostState) -> Result<Value, CommandError> {
    let settings = state
        .settings
        .lock()
        .map_err(|_| error("stateUnavailable", "弹窗外观设置不可用。"))?
        .snapshot();
    let (preset, theme) =
        crate::settings::module_appearance(&settings.appearance_preset_id, &settings.theme_mode);
    let font = settings.fonts.iter().find(|v| v.id == settings.font_id);
    Ok(
        json!({"appearancePreset":preset,"theme":theme,"font":font,"language":settings.language,
        "closeLabel":if settings.language == "en-US" {"Close dialog"} else {"关闭弹窗"}}),
    )
}
pub(crate) fn present(window: &WebviewWindow) -> Result<(), CommandError> {
    read_pending(window)?;
    window
        .show()
        .and_then(|_| window.set_focus())
        .map_err(|_| error("moduleDialogUnavailable", "未能显示宿主弹窗。"))
}
pub(crate) fn complete(
    window: &WebviewWindow,
    request_id: &str,
    value: Value,
) -> Result<(), CommandError> {
    let (_, request, _) = read_pending(window)?;
    if request_id != window.label() {
        return Err(error("moduleDialogUnauthorized", "弹窗请求标识不匹配。"));
    }
    let result: Option<DialogResult> = parse(value)?;
    if let Some(ref result) = result {
        request.validate_result(result)?;
    }
    window
        .app_handle()
        .state::<HostState>()
        .module_popups
        .resolve(window.label(), Ok(result));
    Ok(())
}
pub(crate) fn initialization_failed(window: &WebviewWindow) -> Result<(), CommandError> {
    read_pending(window)?;
    window
        .app_handle()
        .state::<HostState>()
        .module_popups
        .resolve(
            window.label(),
            Err(error("moduleDialogUnavailable", "宿主弹窗界面初始化失败。")),
        );
    Ok(())
}
pub(crate) fn refresh_appearance(app: &tauri::AppHandle) {
    use tauri::Emitter;
    for (label, window) in app.webview_windows() {
        if label.starts_with(PREFIX) {
            let _ = window.emit(EVENT, ());
        } else if crate::info_popup::is_popup_label(&label) {
            let _ = window.emit("qing:info-popup-changed", ());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_structured_controls_and_exact_return_values() {
        let request: DialogRequest = parse(json!({"title":"修改备注","labels":["仅当前模块可获取结果"],"inputs":[{"id":"name","label":"备注","maxLength":80}],"buttons":[{"id":"save","label":"确定","variant":"primary"}]})).unwrap();
        request.validate().unwrap();
        let result = DialogResult {
            button_id: "save".into(),
            values: BTreeMap::from([("name".into(), "中文备注".into())]),
        };
        request.validate_result(&result).unwrap();
        for value in [
            json!({"buttonId":"other","values":{"name":"x"}}),
            json!({"buttonId":"save","values":{"name":"x","extra":"x"}}),
            json!({"buttonId":"save","values":{}}),
            json!({"buttonId":"save","values":{"name":"x".repeat(81)}}),
        ] {
            assert!(request.validate_result(&parse(value).unwrap()).is_err());
        }
    }
    #[test]
    fn rejects_scripts_spoofed_sources_duplicate_ids_and_unbounded_controls() {
        for value in [
            json!({"title":"Test","buttons":[]}),
            json!({"title":"Test","moduleId":"other","buttons":[{"id":"ok","label":"OK"}]}),
            json!({"title":"Test","buttons":[{"id":"ok","label":"OK","onClick":"eval()"}]}),
            json!({"title":"Test","inputs":[{"id":"a","label":"A"},{"id":"a","label":"A"}],"buttons":[{"id":"ok","label":"OK"}]}),
            json!({"title":"Test","labels":["x".repeat(4001)],"buttons":[{"id":"ok","label":"OK"}]}),
        ] {
            assert!(parse::<DialogRequest>(value).map_or(true, |v| v.validate().is_err()));
        }
        assert!(parse::<NotificationRequest>(
            json!({"title":"x","message":"x","deviceName":"QingToolbox"})
        )
        .is_err());
    }
    #[test]
    fn limits_notification_floods_per_module() {
        let popups = Popups::default();
        for _ in 0..5 {
            popups.allow_notification("a").unwrap();
        }
        assert_eq!(
            popups.allow_notification("a").unwrap_err().code,
            "moduleNotificationRateLimited"
        );
        popups.allow_notification("b").unwrap();
    }
    #[test]
    fn dialog_covers_its_owner_and_grows_around_a_small_one() {
        let work = Bounds {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let large = frame(
            Bounds {
                x: 300,
                y: 120,
                width: 960,
                height: 680,
            },
            work,
            1.0,
        );
        assert_eq!(
            (large.x, large.y, large.width, large.height),
            (300, 120, 960, 680)
        );
        assert_eq!(
            large.owner,
            OwnerRect {
                x: 0.0,
                y: 0.0,
                width: 960.0,
                height: 680.0
            }
        );
        // Too small for a dialog: a larger window, centred on the owner and
        // kept on screen; the dimmed area is still exactly the owner.
        let small = frame(
            Bounds {
                x: 10,
                y: 900,
                width: 320,
                height: 240,
            },
            work,
            1.5,
        );
        assert_eq!((small.width, small.height), (720, 630));
        assert_eq!((small.x, small.y), (0, 410));
        assert_eq!(small.owner.x, 10.0 / 1.5);
        assert_eq!(small.owner.y, 490.0 / 1.5);
        assert_eq!(small.owner.width, 320.0 / 1.5);
    }
    #[test]
    fn only_exact_host_document_may_render_dialogs() {
        let origin = Url::parse("http://localhost:1420/").unwrap();
        assert!(dialog_page(
            &Url::parse("http://localhost:1420/index.html?surface=module-dialog").unwrap(),
            &origin
        ));
        assert!(dialog_page(
            &Url::parse("http://localhost:1420/index.html?surface=module-dialog#/").unwrap(),
            &origin
        ));
        for url in [
            "https://evil.com/index.html?surface=module-dialog",
            "http://localhost:1420/index.html?surface=module-dialog&moduleId=a",
            "http://qmod.localhost/index.html?surface=module-dialog",
            "http://localhost:1420/other?surface=module-dialog",
        ] {
            assert!(!dialog_page(&Url::parse(url).unwrap(), &origin));
        }
    }
}
