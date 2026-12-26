use std::{
    collections::BTreeSet,
    fs,
    path::PathBuf,
    process::Command,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{
    menu::MenuBuilder, tray::TrayIconBuilder, webview::WebviewWindow, DragDropEvent, Emitter,
    EventTarget, Manager, State, WindowEvent,
};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

mod device_diagnostics;
#[cfg(windows)]
mod badge_drop;

#[derive(Default)]
struct BuiltinIsland {
    theme: Mutex<Option<Value>>,
    instance: Mutex<Option<qing_island::Island>>,
    stopping: AtomicBool,
}

impl BuiltinIsland {
    fn access(&self, app: &tauri::AppHandle, request: Option<(String, Value)>) -> Result<Value, String> {
        let path = paths::module_data_directory("qing.liveactivity")
            .map_err(|_| "无法读取灵动岛配置目录")?
            .join("settings.json");
        let mut instance = self.instance.lock().map_err(|_| "灵动岛不可用")?;
        if self.stopping.load(Ordering::Acquire) {
            return Err("工具箱正在退出".into());
        }
        if let Some((method, payload)) = &request {
            if method == "syncBorderTheme" {
                *self.theme.lock().map_err(|_| "主题不可用")? = Some(payload.clone());
                if instance.is_none() { return Ok(Value::Null); }
            }
        }
        if request.is_none() && (instance.is_some() || !qing_island::Island::enabled(&path)) {
            return Ok(Value::Null);
        }
        let island = instance.get_or_insert_with(|| {
            let source = app.clone();
            let target = app.clone();
            let logs = app.state::<HostState>().module_logs.clone();
            let runtime = qing_island::Island::start(
                path, app.state::<HostState>().module_activity.clone(),
                Box::new(move || source.state::<HostState>().devices.island_values()),
                Box::new(move |warning, code, summary| {
                    use module_diagnostics::Level;
                    logs.record(if warning { Level::Warning } else { Level::Information },
                        "qing.liveactivity", None, "Codex", Some(code), summary);
                }),
                Box::new(move || {
                    let handle = target.clone();
                    let _ = target.run_on_main_thread(move || {
                        show_main_window(&handle);
                        let _ = handle.emit_to("main", "island-open-devices", ());
                    });
                }),
            );
            if let Some(theme) = self.theme.lock().ok().and_then(|v| v.clone()) {
                let _ = runtime.invoke("syncBorderTheme", &theme);
            }
            runtime
        });
        match request {
            Some((method, payload)) => island.invoke(&method, &payload),
            None => Ok(Value::Null),
        }
    }

    fn shutdown(&self) {
        self.stopping.store(true, Ordering::Release);
        self.instance.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

#[tauri::command]
async fn island_command(
    app: tauri::AppHandle,
    window: WebviewWindow,
    method: String,
    payload: Value,
) -> Result<Value, String> {
    ensure_main_window(&window).map_err(|_| "仅主窗口可管理灵动岛")?;
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<BuiltinIsland>().access(&app, Some((method, payload)))
    }).await.map_err(|_| "灵动岛任务中断")?
}
mod device_commands;
mod device_recovery;
mod device_pairing;
mod device_transfer;
mod devices;
mod external_links;
mod fonts;
mod floating_transition;
mod host_update;
mod companion;
mod importer;
mod info_popup;
mod notification_rules;
mod launcher_keyboard;
mod launcher_outside_click;
mod launcher_overlay;
mod module_api;
mod module_diagnostics;
mod module_files;
mod module_popups;
mod module_repository;
mod module_services;
mod module_updates;
mod modules;
mod paths;
pub mod protocol;
mod runtime;
mod settings;
mod web;

use host_update::HostUpdateSnapshot;
use importer::{
    import_qmod_confirmed, preview_qmod, update_qmod_confirmed, ModuleImportResult,
    ModulePackagePreview,
};
use info_popup::{present as present_info_popup, InfoPopupQueue};
use modules::{discover_modules, ModuleListPayload};
use paths::{resolve_module_roots, user_modules_root, ModuleRoot, ModuleSource};
use protocol::ProtocolEnvelope;
use runtime::{ModuleRuntimeManager, ModuleRuntimeSnapshot, ModuleRuntimeState, RuntimeError};
use settings::{SettingsSnapshot, SettingsStore, SettingsUpdate};
use web::{
    open_module_window, serve_font_asset, serve_module_asset, serve_screenpin_asset,
    ScreenPinWindowRecord,
};

const MAX_EXTERNAL_DROP_PATHS: usize = 32;
const MAX_EXTERNAL_DROP_PATH_LENGTH: usize = 32 * 1024;
const MAX_SESSION_LOG_ENTRIES: usize = 256;
const MODULE_STATE_CHANGED_EVENT: &str = "qmod:module-state-changed";
const DEFAULT_LAUNCHER_HOTKEY: &str = "Ctrl+Alt+L";
const FLOATING_BADGE_WINDOW_LABEL: &str = "floating-badge";
const INFO_POPUP_WINDOW_LABEL: &str = "info-popup";

/// Process-wide state owned by the Rust host. Paths and module records stay on
/// this side of the IPC boundary; the Vue layer only receives stable ids and
/// display metadata.
pub struct HostState {
    roots: Vec<ModuleRoot>,
    module_index: Mutex<std::collections::BTreeMap<String, modules::ModuleRecord>>,
    scan_gate: Mutex<()>,
    module_install_gate: Mutex<()>,
    runtime: Mutex<ModuleRuntimeManager>,
    module_activity: Arc<Mutex<std::collections::BTreeSet<String>>>,
    host_update: Mutex<host_update::HostUpdateState>,
    host_update_cancel: Mutex<Option<Arc<AtomicBool>>>,
    module_repository: Mutex<module_repository::RepositoryState>,
    module_updates: Mutex<module_updates::UpdateState>,
    host_update_check_gate: Mutex<()>,
    update_workers_stopping: AtomicBool,
    update_handoff_token: Option<String>,
    update_shutdown_requested: AtomicBool,
    settings: Mutex<SettingsStore>,
    module_hotkeys: Mutex<std::collections::BTreeMap<String, String>>,
    screenpin_windows: Mutex<std::collections::BTreeMap<String, ScreenPinWindowRecord>>,
    session_logs: Mutex<Vec<SessionLogEntry>>,
    module_logs: Arc<module_diagnostics::Diagnostics>,
    module_file_dialogs: module_files::DialogGate,
    module_popups: module_popups::Popups,
    close_prompt_active: AtomicBool,
    floating_badge_move_generation: AtomicU64,
    floating_presentation: floating_transition::Presentation,
    info_popup_layout_gate: Mutex<()>,
    info_popup_preview_sequence: AtomicU64,
    info_popup: Mutex<InfoPopupQueue>,
    launcher_drop_protection: Mutex<launcher_overlay::DropProtection>,
    launcher_keyboard: Mutex<launcher_keyboard::Recording>,
    launcher_outside_click: Mutex<Option<launcher_outside_click::Observer>>,
    devices: devices::DeviceManager,
    device_transfer: Arc<device_transfer::TransferEngine>,
}

impl HostState {
    pub fn new() -> Self {
        let profile = paths::user_data_root();
        let module_logs = Arc::new(module_diagnostics::Diagnostics::new(profile.as_deref()));
        let runtime = ModuleRuntimeManager::with_diagnostics(Arc::clone(&module_logs));
        let module_activity = Arc::clone(&runtime.active_modules);
        let generated_at = now_rfc3339();
        device_diagnostics::initialize(profile.as_deref());
        let devices = devices::DeviceManager::new(profile.as_deref());
        let (name, identity) = devices.transfer_identity();
        let transfer_directory = profile
            .unwrap_or_else(|| std::env::temp_dir().join("qingtoolbox-unavailable-profile"))
            .join("Devices")
            .join("Transfer");
        let legacy_directory = paths::module_data_directory("qing.qingtransfer").ok();
        let device_transfer = Arc::new(device_transfer::TransferEngine::new(
            transfer_directory,
            legacy_directory.as_deref(),
            name,
            identity,
        ));
        let host_update = if host_update_network_enabled() {
            host_update::HostUpdateState::new(env!("CARGO_PKG_VERSION"), generated_at)
        } else {
            host_update::HostUpdateState::disabled(env!("CARGO_PKG_VERSION"), generated_at)
        };
        Self {
            roots: resolve_module_roots(),
            module_index: Mutex::new(std::collections::BTreeMap::new()),
            scan_gate: Mutex::new(()),
            module_install_gate: Mutex::new(()),
            runtime: Mutex::new(runtime),
            module_activity,
            host_update: Mutex::new(host_update),
            host_update_cancel: Mutex::new(None),
            module_repository: Mutex::new(module_repository::RepositoryState::default()),
            module_updates: Mutex::new(module_updates::UpdateState::default()),
            host_update_check_gate: Mutex::new(()),
            update_workers_stopping: AtomicBool::new(false),
            update_handoff_token: host_update::new_update_handoff_token(),
            update_shutdown_requested: AtomicBool::new(false),
            settings: Mutex::new(SettingsStore::new()),
            module_hotkeys: Mutex::new(std::collections::BTreeMap::new()),
            screenpin_windows: Mutex::new(std::collections::BTreeMap::new()),
            session_logs: Mutex::new(Vec::new()),
            module_logs,
            module_file_dialogs: module_files::DialogGate::default(),
            module_popups: module_popups::Popups::default(),
            close_prompt_active: AtomicBool::new(false),
            floating_badge_move_generation: AtomicU64::new(0),
            floating_presentation: floating_transition::Presentation::default(),
            info_popup_layout_gate: Mutex::new(()),
            info_popup_preview_sequence: AtomicU64::new(0),
            info_popup: Mutex::new(InfoPopupQueue::load()),
            launcher_drop_protection: Mutex::new(launcher_overlay::DropProtection::default()),
            launcher_keyboard: Mutex::new(launcher_keyboard::Recording::default()),
            launcher_outside_click: Mutex::new(None),
            devices,
            device_transfer,
        }
    }
}

impl Default for HostState {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HostInfo {
    product_name: &'static str,
    version: &'static str,
    device_name: Option<String>,
    backend: &'static str,
    protocol_version: &'static str,
    api_version: u32,
    environment_kind: &'static str,
    environment_display_name: &'static str,
    background_update_checks: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct StartupRegistrationSnapshot {
    can_configure: bool,
    registered: bool,
    can_repair: bool,
    status: String,
    message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionLogEntry {
    timestamp: String,
    level: String,
    category: String,
    message: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionLogSnapshot {
    generated_at: String,
    entries: Vec<SessionLogEntry>,
}

fn record_log(state: &HostState, level: &str, category: &str, message: impl Into<String>) {
    let Ok(mut entries) = state.session_logs.lock() else {
        return;
    };
    entries.push(SessionLogEntry {
        timestamp: now_rfc3339(),
        level: level.to_string(),
        category: category.to_string(),
        message: message.into(),
    });
    let excess = entries.len().saturating_sub(MAX_SESSION_LOG_ENTRIES);
    if excess > 0 {
        entries.drain(..excess);
    }
}

fn log_module_failure<T>(
    state: &HostState,
    module_id: &str,
    operation: &str,
    result: Result<T, CommandError>,
) -> Result<T, CommandError> {
    if let Err(error) = &result {
        let generation = state
            .runtime
            .try_lock()
            .ok()
            .and_then(|runtime| runtime.generation(module_id));
        state.module_logs.record(
            module_diagnostics::Level::Error,
            module_id,
            generation,
            operation,
            Some(error.code),
            &error.message,
        );
    }
    result
}

/// Keep the log contract independent from a third-party time crate. This is
/// UTC with millisecond precision, which is directly consumable by Date.parse
/// in the existing Vue log store.
fn now_rfc3339() -> String {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let total_seconds = elapsed.as_secs() as i64;
    let days = total_seconds.div_euclid(86_400);
    let day_seconds = total_seconds.rem_euclid(86_400);
    let (year, month, day) = civil_date_from_days(days);
    let hour = day_seconds / 3_600;
    let minute = day_seconds.rem_euclid(3_600) / 60;
    let second = day_seconds.rem_euclid(60);
    let millis = elapsed.subsec_millis();
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

fn civil_date_from_days(days_since_unix_epoch: i64) -> (i64, i64, i64) {
    // Howard Hinnant's proleptic Gregorian conversion, valid for the range
    // relevant to system timestamps and avoiding locale/time-zone APIs.
    let z = days_since_unix_epoch + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }).div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096).div_euclid(365);
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let month_part = (5 * doy + 2).div_euclid(153);
    let day = doy - (153 * month_part + 2).div_euclid(5) + 1;
    let month = month_part + if month_part < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    (year, month, day)
}

/// The first command in the new host contract. Keep commands narrow and typed;
/// filesystem/process operations will be added behind explicit capabilities.
#[tauri::command]
fn get_host_info() -> HostInfo {
    HostInfo {
        product_name: "QingToolbox",
        background_update_checks: true,
        version: env!("CARGO_PKG_VERSION"),
        device_name: std::env::var("COMPUTERNAME").ok().and_then(|value| {
            let name = value.trim();
            (!name.is_empty() && name.chars().count() <= 255).then(|| name.to_owned())
        }),
        backend: "rust",
        protocol_version: "1",
        api_version: module_api::API_VERSION,
        environment_kind: if paths::is_development() {
            "Development"
        } else {
            "Production"
        },
        environment_display_name: if paths::is_development() {
            "QingToolbox [Dev]"
        } else {
            "QingToolbox"
        },
    }
}

const PROJECT_REPOSITORY_URL: &str = "https://github.com/QingMo-A/QingToolbox";

#[tauri::command]
fn qing_player(window: WebviewWindow, launch: bool) -> Result<bool, CommandError> {
    ensure_main_window(&window)?;
    let Some(exe) = window.app_handle().path().local_data_dir().ok()
        .map(|dir| dir.join("Programs/QingPlayer/QingPlayer.exe"))
        .filter(|path| path.is_file()) else { return Ok(false) };
    if launch {
        std::process::Command::new(&exe).current_dir(exe.parent().unwrap()).spawn()
            .map_err(|_| CommandError { code: "playerLaunchFailed", message: "无法启动 Qing Player。".into() })?;
    }
    Ok(true)
}

#[tauri::command]
fn open_project_repository(window: WebviewWindow) -> Result<(), CommandError> {
    ensure_main_window(&window)?;
    open_project_repository_in_browser().map_err(|_| CommandError {
        code: "repositoryOpenFailed",
        message: "无法在浏览器中打开项目仓库。".to_string(),
    })
}

#[tauri::command]
fn open_external_url(window: WebviewWindow, url: String) -> Result<(), CommandError> {
    ensure_main_window(&window)?;
    if external_links::validated_url(&url).is_none() {
        return Err(CommandError {
            code: "externalLinkInvalid",
            message: "仅支持不含登录凭据的 HTTP/HTTPS 链接。".into(),
        });
    }
    external_links::open(&url).map_err(|_| CommandError {
        code: "externalLinkOpenFailed",
        message: "无法在系统浏览器中打开链接。".into(),
    })
}

#[cfg(windows)]
fn open_project_repository_in_browser() -> Result<(), ()> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb = "open\0".encode_utf16().collect::<Vec<_>>();
    let url = format!("{PROJECT_REPOSITORY_URL}\0")
        .encode_utf16()
        .collect::<Vec<_>>();
    // ShellExecute uses the user's default HTTPS association. No caller URL
    // is accepted: this command can open only the project's fixed repository.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            url.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (result as isize) > 32 {
        Ok(())
    } else {
        Err(())
    }
}

#[cfg(not(windows))]
fn open_project_repository_in_browser() -> Result<(), ()> {
    Err(())
}

#[tauri::command]
fn get_host_update_snapshot(
    state: State<'_, HostState>,
    window: WebviewWindow,
) -> Result<HostUpdateSnapshot, CommandError> {
    ensure_main_window(&window)?;
    state
        .host_update
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "宿主更新状态不可用。".to_string(),
        })
        .map(|snapshot| snapshot.snapshot())
}

#[tauri::command]
async fn check_host_update(window: WebviewWindow) -> Result<HostUpdateSnapshot, CommandError> {
    ensure_main_window(&window)?;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || check_host_update_blocking(&app))
        .await
        .map_err(|_| repository_error("StateUnavailable"))?
}

fn check_host_update_blocking(app: &tauri::AppHandle) -> Result<HostUpdateSnapshot, CommandError> {
    let state = app.state::<HostState>();
    if !host_update_network_enabled() {
        return state
            .host_update
            .lock()
            .map_err(|_| CommandError {
                code: "stateUnavailable",
                message: "宿主更新状态不可用。".to_string(),
            })
            .map(|snapshot| snapshot.snapshot());
    }
    let _check_guard = state
        .host_update_check_gate
        .try_lock()
        .map_err(|_| repository_error("Busy"))?;
    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let started_at = now_rfc3339();
    let generation = {
        let mut update = state.host_update.lock().map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "宿主更新状态不可用。".to_string(),
        })?;
        if update.is_installing()
            || matches!(
                update.snapshot().download_state.as_str(),
                "Downloading" | "Verifying"
            )
        {
            return Err(CommandError {
                code: "updateBusy",
                message: "宿主更新安装正在进行。".to_string(),
            });
        }
        update.begin_check(started_at.clone())
    };
    let _ = app.emit_to(
        EventTarget::webview_window("main"),
        "qmod:host-update-changed",
        (),
    );
    let result = host_update::check_official_release(&current_version, started_at);
    let checked_at = result
        .as_ref()
        .ok()
        .map(|value| value.checked_at.clone())
        .unwrap_or_else(now_rfc3339);
    let check_result = match result {
        Ok(value) => Ok(value.release),
        Err(_) => Err("official update check failed".to_string()),
    };
    let mut snapshot = state.host_update.lock().map_err(|_| CommandError {
        code: "stateUnavailable",
        message: "宿主更新状态不可用。".to_string(),
    })?;
    let result = snapshot.finish_check(
        generation,
        env!("CARGO_PKG_VERSION"),
        checked_at,
        check_result,
    );
    drop(snapshot);
    let _ = app.emit_to(
        EventTarget::webview_window("main"),
        "qmod:host-update-changed",
        (),
    );
    Ok(result)
}

/// Start a backend-owned installer download. The command returns immediately;
/// the settings page polls the bounded snapshot for progress.
#[tauri::command]
fn download_host_update(
    state: State<'_, HostState>,
    window: WebviewWindow,
) -> Result<HostUpdateSnapshot, CommandError> {
    ensure_main_window(&window)?;
    if !host_update_network_enabled() {
        return state
            .host_update
            .lock()
            .map_err(|_| CommandError {
                code: "stateUnavailable",
                message: "宿主更新状态不可用。".to_string(),
            })
            .map(|snapshot| snapshot.snapshot());
    }
    let cache_root = paths::user_data_root()
        .ok_or_else(|| CommandError {
            code: "storageUnavailable",
            message: "宿主更新缓存目录不可用。".to_string(),
        })?
        .join("Updates")
        .join("Host");
    let (generation, release) = state
        .host_update
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "宿主更新状态不可用。".to_string(),
        })?
        .begin_download()
        .ok_or_else(|| CommandError {
            code: "updateUnavailable",
            message: "没有可下载的宿主更新。".to_string(),
        })?;
    let cancel = Arc::new(AtomicBool::new(false));
    *state.host_update_cancel.lock().map_err(|_| CommandError {
        code: "stateUnavailable",
        message: "宿主更新状态不可用。".to_string(),
    })? = Some(cancel.clone());
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let outcome = host_update::download_official_release(
            &release,
            &cache_root,
            &cancel,
            |bytes| {
                if let Some(host_state) = app.try_state::<HostState>() {
                    if let Ok(mut update) = host_state.host_update.lock() {
                        update.report_download_progress(generation, bytes);
                    }
                }
            },
            || {
                if let Some(host_state) = app.try_state::<HostState>() {
                    if let Ok(mut update) = host_state.host_update.lock() {
                        update.mark_download_verifying(generation);
                    }
                }
            },
        );
        let installation_supported =
            outcome.is_ok() && host_update::is_supported_tauri_production_installation();
        let outcome = outcome.map(|_| ());
        if let Some(host_state) = app.try_state::<HostState>() {
            if let Ok(mut update) = host_state.host_update.lock() {
                update.finish_download(generation, outcome, installation_supported);
            }
            if let Ok(mut active) = host_state.host_update_cancel.lock() {
                if active
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &cancel))
                {
                    *active = None;
                }
            }
            record_log(
                &host_state,
                "Information",
                "Updates",
                "Host update download completed.".to_string(),
            );
        }
    });
    state
        .host_update
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "宿主更新状态不可用。".to_string(),
        })
        .map(|snapshot| snapshot.snapshot())
}

/// Revalidate the installed Tauri Production identity and the backend-owned
/// cache, then hand the installer to Inno Setup. Vue submits no path or URL;
/// both the release metadata and cache location come from Rust state.
#[tauri::command]
async fn install_host_update(
    state: State<'_, HostState>,
    window: WebviewWindow,
) -> Result<HostUpdateSnapshot, CommandError> {
    ensure_main_window(&window)?;
    let cache_root = paths::user_data_root()
        .ok_or_else(|| CommandError {
            code: "storageUnavailable",
            message: "宿主更新缓存目录不可用。".to_string(),
        })?
        .join("Updates")
        .join("Host");
    let (generation, release) = state
        .host_update
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "宿主更新状态不可用。".to_string(),
        })?
        .begin_install()
        .ok_or_else(|| CommandError {
            code: "updateUnavailable",
            message: "当前没有可交接的宿主更新。".to_string(),
        })?;
    let verified = tauri::async_runtime::spawn_blocking(move || {
        if !host_update::is_supported_tauri_production_installation() {
            return Err(host_update::InstallFailure::UnsupportedInstallation);
        }
        host_update::prepare_installer_for_handoff(&release, &cache_root)
    })
    .await
    .map_err(|_| host_update::InstallFailure::CacheUnavailable)
    .and_then(|result| result);

    let app = window.app_handle().clone();
    let installer = match verified {
        Ok(path) => path,
        Err(error) => {
            let snapshot = state
                .host_update
                .lock()
                .map_err(|_| CommandError {
                    code: "stateUnavailable",
                    message: "宿主更新状态不可用。".to_string(),
                })?
                .finish_install(generation, Err(error));
            return Ok(snapshot);
        }
    };
    if let Err(error) = host_update::launch_installer(&installer) {
        let snapshot = state
            .host_update
            .lock()
            .map_err(|_| CommandError {
                code: "stateUnavailable",
                message: "宿主更新状态不可用。".to_string(),
            })?
            .finish_install(generation, Err(error));
        return Ok(snapshot);
    }

    let snapshot = state
        .host_update
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "宿主更新状态不可用。".to_string(),
        })?
        .finish_install(generation, Ok(()));
    // Inno Setup waits for this exact host PID before it replaces files and
    // relaunches the new version. Close every host-owned runtime first.
    shutdown_for_update(&app);
    Ok(snapshot)
}

#[tauri::command]
fn cancel_host_update(
    state: State<'_, HostState>,
    window: WebviewWindow,
) -> Result<HostUpdateSnapshot, CommandError> {
    ensure_main_window(&window)?;
    if let Ok(active) = state.host_update_cancel.lock() {
        if let Some(cancel) = active.as_ref() {
            cancel.store(true, Ordering::Relaxed);
        }
    }
    state
        .host_update
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "宿主更新状态不可用。".to_string(),
        })
        .map(|snapshot| snapshot.snapshot())
}

#[tauri::command]
fn hide_to_tray(window: WebviewWindow) -> Result<(), CommandError> {
    ensure_main_window(&window)?;
    window.hide().map_err(|error| CommandError {
        code: "windowUnavailable",
        message: format!("无法隐藏工具箱窗口：{error}"),
    })
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
enum MainWindowAction {
    Minimize,
    ToggleMaximize,
    Close,
    Drag,
    FloatingBadge,
}

#[tauri::command]
fn control_main_window(
    window: WebviewWindow,
    action: MainWindowAction,
) -> Result<(), CommandError> {
    ensure_main_window(&window)?;
    let result = match action {
        MainWindowAction::Minimize => window.minimize(),
        MainWindowAction::ToggleMaximize if window.is_fullscreen().unwrap_or(false) => {
            window.set_fullscreen(false)
        }
        MainWindowAction::ToggleMaximize => window.is_maximized().and_then(|maximized| {
            if maximized {
                window.unmaximize()
            } else {
                window.maximize()
            }
        }),
        MainWindowAction::Close => window.close(),
        MainWindowAction::Drag => window.start_dragging(),
        MainWindowAction::FloatingBadge => {
            floating_transition::request(window.app_handle(), true).map_err(|message| CommandError {
                code: "windowUnavailable", message,
            })?;
            Ok(())
        }
    };
    result.map_err(|error| CommandError {
        code: "windowUnavailable",
        message: format!("无法操作工具箱窗口：{error}"),
    })
}

fn ensure_floating_badge_window(window: &WebviewWindow) -> Result<(), CommandError> {
    if window.label() == FLOATING_BADGE_WINDOW_LABEL {
        Ok(())
    } else {
        Err(CommandError {
            code: "floatingBadgeUnauthorized",
            message: "该操作只能由工具箱悬浮窗发起。".to_string(),
        })
    }
}

#[tauri::command]
fn quick_transfer_feedback(window: WebviewWindow, phase: String, index:Option<u8>, total:Option<u8>, percent:Option<u8>) -> Result<(), CommandError> {
    ensure_main_window(&window)?;
    if phase=="progress" {
        if let (Some(i),Some(n))=(index,total){qing_island::file_drop::progress(i,n,percent);}
        return Ok(())
    }
    qing_island::file_drop::feedback(&phase);
    let app = window.app_handle();
    if phase == "attention" {
        show_main_window(app);
    }
    if let Some(badge) = app.get_webview_window(FLOATING_BADGE_WINDOW_LABEL) {
        let visible = badge.is_visible().unwrap_or(false);
        let status = match phase.as_str() {
            "sending" | "success" if visible => phase.as_str(),
            _ => "idle",
        };
        let _ = app.emit_to(FLOATING_BADGE_WINDOW_LABEL, "badge:transfer", status);
    }
    Ok(())
}

#[tauri::command]
fn show_main_from_floating_badge(window: WebviewWindow) -> Result<(), CommandError> {
    ensure_floating_badge_window(&window)?;
    show_main_window(window.app_handle());
    Ok(())
}

#[tauri::command]
fn start_floating_badge_drag(window: WebviewWindow) -> Result<(), CommandError> {
    ensure_floating_badge_window(&window)?;
    #[cfg(windows)]
    badge_drop::begin_drag();
    window.start_dragging().map_err(|error| CommandError {
        code: "windowUnavailable",
        message: format!("无法拖动悬浮窗：{error}"),
    })
}

fn badge_extent<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> f64 {
    app.try_state::<HostState>().and_then(|s| s.settings.lock().ok().map(|v| v.snapshot().floating_badge_size))
        .unwrap_or(60) as f64 + 8.
}

#[tauri::command]
fn prepare_floating_badge_window(window: WebviewWindow) -> Result<(), CommandError> {
    ensure_floating_badge_window(&window)?;
    let extent = badge_extent(window.app_handle());
    window
        .set_decorations(false)
        .and_then(|_| window.set_shadow(false))
        .and_then(|_| window.set_resizable(false))
        .and_then(|_| window.set_size(tauri::LogicalSize::new(extent, extent)))
        .map_err(|error| CommandError {
            code: "windowUnavailable",
            message: format!("无法初始化悬浮窗：{error}"),
        })?;
    window.app_handle().state::<HostState>().floating_presentation.ready.store(true, Ordering::Release);
    Ok(())
}

#[tauri::command]
fn acknowledge_floating_badge_presentation(window: WebviewWindow, generation: u64, animate: bool) -> Result<(), CommandError> {
    ensure_floating_badge_window(&window)?;
    window.app_handle().state::<HostState>().floating_presentation.acknowledge(generation, animate);
    Ok(())
}

fn persist_floating_badge_position<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    window: &WebviewWindow<R>,
) -> Result<(), CommandError> {
    let position = window.outer_position().map_err(|error| CommandError {
        code: "windowUnavailable",
        message: format!("无法读取悬浮窗位置：{error}"),
    })?;
    let scale = window.scale_factor().map_err(|error| CommandError {
        code: "windowUnavailable",
        message: format!("无法读取悬浮窗缩放比例：{error}"),
    })?;
    app.try_state::<HostState>()
        .ok_or_else(|| CommandError {
            code: "stateUnavailable",
            message: "工具箱设置状态不可用。".to_string(),
        })?
        .settings
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "工具箱设置状态不可用。".to_string(),
        })?
        .set_floating_badge_position(position.x as f64 / scale, position.y as f64 / scale)
        .map_err(|error| CommandError {
            code: error.code,
            message: error.message,
        })
}

#[tauri::command]
fn get_settings(
    state: State<'_, HostState>,
    window: WebviewWindow,
) -> Result<SettingsSnapshot, CommandError> {
    ensure_main_window(&window)?;
    let settings = state.settings.lock().map_err(|_| CommandError {
        code: "stateUnavailable",
        message: "工具箱设置状态不可用。".to_string(),
    })?;
    Ok(settings.snapshot())
}

/// Read the actual Tauri autostart registration without exposing an OS
/// registry path, executable path, or third-party error detail to Vue.
#[tauri::command]
fn get_startup_registration_status(
    state: State<'_, HostState>,
    window: WebviewWindow,
) -> Result<StartupRegistrationSnapshot, CommandError> {
    ensure_main_window(&window)?;
    let desired = state
        .settings
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "工具箱设置状态不可用。".to_string(),
        })?
        .snapshot()
        .launch_at_login;
    Ok(startup_registration_status(window.app_handle(), desired))
}

/// Reconcile the persisted launch-at-login preference with the Tauri
/// autostart registration. The frontend can request this repair, but it never
/// receives a registry path or gets to choose the executable being registered.
#[tauri::command]
fn repair_startup_registration(
    state: State<'_, HostState>,
    window: WebviewWindow,
) -> Result<SettingsSnapshot, CommandError> {
    ensure_main_window(&window)?;
    if !autostart_sync_enabled() {
        return Err(CommandError {
            code: "autostartUnavailable",
            message: "当前开发/烟测环境已禁用登录启动同步。".to_string(),
        });
    }
    let enabled = state
        .settings
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "工具箱设置状态不可用。".to_string(),
        })?
        .snapshot()
        .launch_at_login;
    sync_launch_at_login(window.app_handle(), enabled).map_err(|message| CommandError {
        code: "autostartUnavailable",
        message,
    })?;
    record_log(
        &state,
        "Information",
        "Settings",
        "Repaired launch-at-login registration.".to_string(),
    );
    let settings = state.settings.lock().map_err(|_| CommandError {
        code: "stateUnavailable",
        message: "工具箱设置状态不可用。".to_string(),
    })?;
    Ok(settings.snapshot())
}

/// Return bounded host-session events and the retained device diagnostic metadata.
/// Paths and process handles are never exposed through this DTO.
#[tauri::command]
fn get_session_logs(
    state: State<'_, HostState>,
    window: WebviewWindow,
) -> Result<SessionLogSnapshot, CommandError> {
    ensure_main_window(&window)?;
    let entries = state.session_logs.lock().map_err(|_| CommandError {
        code: "stateUnavailable",
        message: "会话日志状态不可用。".to_string(),
    })?;
    let mut combined = entries.clone();
    combined.extend(device_diagnostics::snapshot());
    combined.extend(state.module_logs.snapshot());
    combined.sort_by(|a, b| a.timestamp.cmp(&b.timestamp));
    Ok(SessionLogSnapshot {
        generated_at: now_rfc3339(),
        entries: combined,
    })
}

#[tauri::command]
fn set_font(
    state: State<'_, HostState>,
    window: WebviewWindow,
    font_id: String,
) -> Result<SettingsSnapshot, CommandError> {
    ensure_main_window(&window)?;
    let Some(font) = fonts::option_for_id(&font_id) else {
        return Err(CommandError {
            code: "fontInvalid",
            message: "所选字体不在当前字体目录中。".to_string(),
        });
    };
    let mut settings = state.settings.lock().map_err(|_| CommandError {
        code: "stateUnavailable",
        message: "工具箱设置状态不可用。".to_string(),
    })?;
    let snapshot = settings
        .update(SettingsUpdate {
            font_id: Some(font.id.clone()),
            ..SettingsUpdate::default()
        })
        .map_err(|error| CommandError {
            code: error.code,
            message: error.message,
        })?;
    drop(settings);
    record_log(
        &state,
        "Information",
        "Settings",
        format!("Selected font {}.", font.display_name),
    );
    module_popups::refresh_appearance(window.app_handle());
    Ok(snapshot)
}

#[tauri::command]
fn import_font(
    state: State<'_, HostState>,
    window: WebviewWindow,
    source_path: String,
) -> Result<SettingsSnapshot, CommandError> {
    ensure_main_window(&window)?;
    let imported = fonts::import_from_path(&source_path).map_err(|error| CommandError {
        code: error.code,
        message: error.message,
    })?;
    let mut settings = state.settings.lock().map_err(|_| CommandError {
        code: "stateUnavailable",
        message: "工具箱设置状态不可用。".to_string(),
    })?;
    let snapshot = settings
        .update(SettingsUpdate {
            font_id: Some(imported.id.clone()),
            ..SettingsUpdate::default()
        })
        .map_err(|error| CommandError {
            code: error.code,
            message: error.message,
        })?;
    drop(settings);
    record_log(
        &state,
        "Information",
        "Settings",
        format!("Imported font {}.", imported.display_name),
    );
    module_popups::refresh_appearance(window.app_handle());
    Ok(snapshot)
}

/// Apply a bounded, typed settings patch. The frontend cannot provide a
/// destination path or arbitrary JSON document; Rust keeps the canonical file
/// location and performs an atomic replacement.
#[tauri::command]
fn update_settings(
    state: State<'_, HostState>,
    window: WebviewWindow,
    update: SettingsUpdate,
) -> Result<SettingsSnapshot, CommandError> {
    ensure_main_window(&window)?;
    if update.launch_at_login.is_some() && !autostart_sync_enabled() {
        return Err(CommandError {
            code: "autostartUnavailable",
            message: "当前开发/候选环境已禁用登录启动设置。".to_string(),
        });
    }
    let mut settings = state.settings.lock().map_err(|_| CommandError {
        code: "stateUnavailable",
        message: "工具箱设置状态不可用。".to_string(),
    })?;
    let previous = settings.snapshot();
    let requested_launch_at_login = update.launch_at_login.unwrap_or(previous.launch_at_login);
    let launch_at_login_changed = requested_launch_at_login != previous.launch_at_login;

    // Register the OS startup entry before committing the preference. If the
    // registration fails, the JSON document remains truthful and the user can
    // keep using the rest of the host. Debug builds intentionally skip this
    // side effect unless explicitly enabled for an integration test.
    if launch_at_login_changed && autostart_sync_enabled() {
        sync_launch_at_login(window.app_handle(), requested_launch_at_login).map_err(
            |message| CommandError {
                code: "autostartUnavailable",
                message,
            },
        )?;
    }

    match settings.update(update) {
        Ok(snapshot) => {
            record_log(&state, "Information", "Settings", "Settings updated.");
            let changed = snapshot.appearance_preset_id != previous.appearance_preset_id
                || snapshot.theme_mode != previous.theme_mode;
            // Released before any window is touched. Repainting a module must
            // not happen with the settings lock held: the eval could reach a
            // module that reads its own context, which needs the same lock.
            drop(settings);
            if previous.floating_badge_size != snapshot.floating_badge_size {
                if let Some(badge) = window.app_handle().get_webview_window(FLOATING_BADGE_WINDOW_LABEL) {
                    #[cfg(windows)]
                    let expanded = badge_drop::expanded();
                    #[cfg(not(windows))]
                    let expanded = false;
                    if !expanded {
                        let extent = snapshot.floating_badge_size as f64 + 8.;
                        let _ = badge.set_size(tauri::LogicalSize::new(extent, extent));
                        if let (Ok(pos), Ok(Some(m))) = (badge.outer_position(), badge.current_monitor()) {
                            let area = m.work_area();
                            let edge = (extent * m.scale_factor()).round() as i32;
                            let x = pos.x.clamp(area.position.x, area.position.x + (area.size.width as i32 - edge).max(0));
                            let y = pos.y.clamp(area.position.y, area.position.y + (area.size.height as i32 - edge).max(0));
                            if (x,y) != (pos.x,pos.y) { let _ = badge.set_position(tauri::PhysicalPosition::new(x,y)); }
                        }
                    }
                }
            }
            if changed {
                let (preset, theme) = settings::module_appearance(
                    &snapshot.appearance_preset_id,
                    &snapshot.theme_mode,
                );
                web::refresh_module_appearance(window.app_handle(), preset, theme);
                module_popups::refresh_appearance(window.app_handle());
            }
            // Cards on screen follow a new corner or timing right away.
            if snapshot.info_popup_corner != previous.info_popup_corner
                || snapshot.info_popup_animation != previous.info_popup_animation
                || snapshot.info_popup_duration_ms != previous.info_popup_duration_ms
                || snapshot.info_popup_dismiss_seconds != previous.info_popup_dismiss_seconds
            {
                present_info_popup(window.app_handle().clone());
            }
            Ok(snapshot)
        }
        Err(error) => {
            // The settings write can still fail after an OS registration. Try
            // to restore the previous registration so a retry is safe.
            if launch_at_login_changed && autostart_sync_enabled() {
                let _ = sync_launch_at_login(window.app_handle(), previous.launch_at_login);
            }
            Err(CommandError {
                code: error.code,
                message: error.message,
            })
        }
    }
}

/// Resize only the main window to the persisted windowed dimensions. A user
/// explicitly applying them also leaves maximized/fullscreen mode.
#[tauri::command]
fn apply_saved_window_size(
    state: State<'_, HostState>,
    window: WebviewWindow,
) -> Result<(), CommandError> {
    ensure_main_window(&window)?;
    let snapshot = state
        .settings
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "工具箱设置状态不可用。".to_string(),
        })?
        .snapshot();
    window
        .set_fullscreen(false)
        .and_then(|_| window.unmaximize())
        .and_then(|_| {
            window.set_size(tauri::LogicalSize::new(
                snapshot.window_width as f64,
                snapshot.window_height as f64,
            ))
        })
        .map_err(|error| CommandError {
            code: "windowUnavailable",
            message: format!("无法调整工具箱窗口：{error}"),
        })
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MainWindowSize {
    width: u32,
    height: u32,
}

/// Return logical (DPI-independent) inner dimensions, matching Tauri's
/// window configuration and the saved startup size.
#[tauri::command]
fn get_main_window_size(window: WebviewWindow) -> Result<MainWindowSize, CommandError> {
    ensure_main_window(&window)?;
    let physical = window.inner_size().map_err(|error| CommandError {
        code: "windowUnavailable",
        message: format!("无法读取工具箱窗口尺寸：{error}"),
    })?;
    let scale = window.scale_factor().map_err(|error| CommandError {
        code: "windowUnavailable",
        message: format!("无法读取窗口缩放比例：{error}"),
    })?;
    let logical = physical.to_logical::<f64>(scale);
    Ok(MainWindowSize {
        width: logical.width.round() as u32,
        height: logical.height.round() as u32,
    })
}

/// Toggle whether a discovered module may be started with the host. The
/// setting is persisted by Rust and the frontend can only submit a validated
/// module id plus a boolean preference.
#[tauri::command]
fn set_module_startup_authorization(
    state: State<'_, HostState>,
    window: WebviewWindow,
    module_id: String,
    enabled: bool,
) -> Result<SettingsSnapshot, CommandError> {
    ensure_main_window(&window)?;
    if !valid_module_id(&module_id) {
        return Err(CommandError {
            code: "moduleIdInvalid",
            message: "模块 id 无效。".to_string(),
        });
    }
    let known = state
        .module_index
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "模块索引状态不可用。".to_string(),
        })?
        .get(&module_id)
        .is_some_and(|record| {
            record.source == ModuleSource::User || record.source == ModuleSource::Bundled
        });
    if !known {
        return Err(CommandError {
            code: "moduleNotFound",
            message: "模块尚未发现或清单无效，请先刷新模块。".to_string(),
        });
    }
    let mut settings = state.settings.lock().map_err(|_| CommandError {
        code: "stateUnavailable",
        message: "工具箱设置状态不可用。".to_string(),
    })?;
    let mut ids = settings.snapshot().startup_module_ids;
    ids.retain(|value| value != &module_id);
    if enabled {
        ids.push(module_id.clone());
    }
    let snapshot = settings
        .update(SettingsUpdate {
            startup_module_ids: Some(ids),
            ..SettingsUpdate::default()
        })
        .map_err(|error| CommandError {
            code: error.code,
            message: error.message,
        })?;
    drop(settings);
    record_log(
        &state,
        "Information",
        "Modules",
        format!(
            "Startup authorization {} for {module_id}.",
            if enabled { "enabled" } else { "disabled" }
        ),
    );
    Ok(snapshot)
}

/// Import a user-selected `.qmod` package. The path is accepted only for this
/// explicit file-import operation; the importer validates the archive and
/// publishes a new process-profile module without executing it. Module launch
/// commands continue to use manifest-owned records and opaque ids.
#[tauri::command]
fn inspect_module_package(
    window: WebviewWindow,
    source_path: String,
) -> Result<ModulePackagePreview, CommandError> {
    ensure_main_window(&window)?;
    preview_qmod(&source_path).map_err(|error| CommandError {
        code: error.code,
        message: error.message,
    })
}

#[tauri::command]
fn import_module(
    state: State<'_, HostState>,
    window: WebviewWindow,
    source_path: String,
    expected_sha256: Option<String>,
    allow_incompatible_api: Option<bool>,
) -> Result<ModuleImportResult, CommandError> {
    ensure_main_window(&window)?;
    let _install_guard = state
        .module_install_gate
        .try_lock()
        .map_err(|_| repository_error("Busy"))?;
    import_module_package(
        &state,
        &source_path,
        expected_sha256.as_deref(),
        allow_incompatible_api.unwrap_or(false),
    )
}

fn import_module_package(
    state: &HostState,
    source_path: &str,
    expected_sha256: Option<&str>,
    allow: bool,
) -> Result<ModuleImportResult, CommandError> {
    if allow && expected_sha256.is_none() {
        return Err(CommandError {
            code: "packageConfirmationMissing",
            message: "请重新选择并确认模块包。".to_string(),
        });
    }
    let result = import_qmod_confirmed(source_path, expected_sha256, allow).map_err(|error| {
        CommandError {
            code: error.code,
            message: error.message,
        }
    })?;
    // Refresh the in-memory discovery index so the newly imported module is
    // immediately visible. A successful package publication remains valid even
    // if this best-effort UI index refresh cannot acquire its mutex.
    let discovery = discover_modules(&state.roots);
    if let Ok(mut index) = state.module_index.lock() {
        *index = discovery.records;
    }
    record_log(
        &state,
        "Information",
        "Modules",
        format!("Imported module {} v{}.", result.name, result.version),
    );
    Ok(result)
}

/// Open a discovered module directory using Explorer. The frontend supplies
/// only the validated module id; the directory itself remains backend-owned.
#[tauri::command]
fn open_module_directory(
    state: State<'_, HostState>,
    window: WebviewWindow,
    module_id: String,
) -> Result<(), CommandError> {
    ensure_main_window(&window)?;
    if !valid_module_id(&module_id) {
        return Err(CommandError {
            code: "moduleIdInvalid",
            message: "模块 id 无效。".to_string(),
        });
    }
    let indexed_directory = state
        .module_index
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "模块索引状态不可用。".to_string(),
        })?
        .get(&module_id)
        .map(|record| record.directory.clone());
    // A confirmed API-incompatible installation is visible in discovery, but
    // intentionally has no executable runtime record. It must still be
    // manageable from the Modules page.
    let directory = match indexed_directory {
        Some(directory) => directory,
        None => resolve_user_module_directory(&module_id)?,
    };
    if !directory.is_dir() {
        return Err(CommandError {
            code: "moduleDirectoryMissing",
            message: "模块目录不存在。".to_string(),
        });
    }
    Command::new("explorer.exe")
        .arg(&directory)
        .spawn()
        .map(|_| {
            record_log(
                &state,
                "Information",
                "Modules",
                format!("Opened module directory for {module_id}."),
            );
        })
        .map_err(|error| CommandError {
            code: "openDirectoryFailed",
            message: format!("无法打开模块目录：{error}"),
        })
}

/// Remove a user-installed module after stopping its process and closing its
/// window. Bundled modules are immutable and can never be removed here.
#[tauri::command]
fn remove_module(
    app: tauri::AppHandle,
    state: State<'_, HostState>,
    window: WebviewWindow,
    module_id: String,
) -> Result<(), CommandError> {
    ensure_main_window(&window)?;
    let _install_guard = state
        .module_install_gate
        .try_lock()
        .map_err(|_| repository_error("Busy"))?;
    if !valid_module_id(&module_id) {
        return Err(CommandError {
            code: "moduleIdInvalid",
            message: "模块 id 无效。".to_string(),
        });
    }
    let canonical_directory = resolve_user_module_directory(&module_id)?;
    let user_runtime = state
        .module_index
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "模块索引状态不可用。".to_string(),
        })?
        .get(&module_id)
        .is_some_and(|record| record.source == ModuleSource::User);
    if user_runtime {
        let label = module_window_label(&module_id);
        if let Some(module_window) = app.get_webview_window(&label) {
            if module_id == launcher_overlay::MODULE_ID {
                let _ = launcher_keyboard::stop(window.app_handle());
                let _ = module_window.destroy();
            } else {
                let _ = module_window.close();
            }
        }
        if let Ok(mut runtime) = state.runtime.lock() {
            let _ = runtime.stop(&module_id);
        }
        let _ = clear_module_hotkey_binding(&app, &state, &module_id);
        if module_id == "qing.screenpin" {
            close_screenpin_windows(&app, &state);
        }
    }
    fs::remove_dir_all(&canonical_directory).map_err(|error| CommandError {
        code: "moduleRemoveFailed",
        message: format!("无法删除模块目录：{error}"),
    })?;
    let discovery = discover_modules(&state.roots);
    if let Ok(mut index) = state.module_index.lock() {
        *index = discovery.records;
    }
    record_log(
        &state,
        "Information",
        "Modules",
        format!("Removed module {module_id}."),
    );
    Ok(())
}

/// Replace one installed user module from an explicitly selected `.qmod`.
/// The selected path is used only by the native file-picker flow; the module
/// id, destination root and executable remain backend-owned. A running module
/// is stopped and its Web window is closed before the atomic package swap.
#[tauri::command]
fn update_module(
    app: tauri::AppHandle,
    state: State<'_, HostState>,
    window: WebviewWindow,
    module_id: String,
    source_path: String,
    expected_sha256: Option<String>,
    allow_incompatible_api: Option<bool>,
) -> Result<ModuleImportResult, CommandError> {
    ensure_main_window(&window)?;
    let _install_guard = state
        .module_install_gate
        .try_lock()
        .map_err(|_| repository_error("Busy"))?;
    update_module_package(
        &app,
        &state,
        &module_id,
        &source_path,
        expected_sha256.as_deref(),
        allow_incompatible_api.unwrap_or(false),
    )
}

fn update_module_package(
    app: &tauri::AppHandle,
    state: &HostState,
    module_id: &str,
    source_path: &str,
    expected_sha256: Option<&str>,
    allow: bool,
) -> Result<ModuleImportResult, CommandError> {
    if allow && expected_sha256.is_none() {
        return Err(CommandError {
            code: "packageConfirmationMissing",
            message: "请重新选择并确认模块包。".to_string(),
        });
    }
    if !valid_module_id(&module_id) {
        return Err(CommandError {
            code: "moduleIdInvalid",
            message: "模块 id 无效。".to_string(),
        });
    }
    let _installed_user_directory = resolve_user_module_directory(&module_id)?;
    let record = state
        .module_index
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "模块索引状态不可用。".to_string(),
        })?
        .get(module_id)
        .filter(|record| record.source == ModuleSource::User)
        .cloned();

    let previous_state = if record.is_some() {
        state
            .runtime
            .lock()
            .ok()
            .map(|mut runtime| runtime.snapshot(&module_id).state)
            .unwrap_or(ModuleRuntimeState::NotStarted)
    } else {
        ModuleRuntimeState::NotStarted
    };
    let was_running = matches!(
        previous_state,
        ModuleRuntimeState::Starting
            | ModuleRuntimeState::Loaded
            | ModuleRuntimeState::Running
            | ModuleRuntimeState::Deactivated
    );

    // Closing a Web window first releases WebView2 file handles and prevents
    // an old qmod asset tree from remaining visible while it is replaced.
    if record.is_some() {
        let label = module_window_label(&module_id);
        if let Some(module_window) = app.get_webview_window(&label) {
            if module_id == launcher_overlay::MODULE_ID {
                let _ = launcher_keyboard::stop(app);
                let _ = module_window.destroy();
            } else {
                let _ = module_window.close();
            }
        }
        if let Ok(mut runtime) = state.runtime.lock() {
            let _ = runtime.stop(&module_id);
        }
        let _ = clear_module_hotkey_binding(&app, &state, &module_id);
        if module_id == "qing.screenpin" {
            close_screenpin_windows(app, state);
        }
    }

    let result = match update_qmod_confirmed(source_path, module_id, expected_sha256, allow) {
        Ok(result) => result,
        Err(error) => {
            // An invalid package should not leave a previously running user
            // module stopped. The old record is still valid whenever the
            // atomic replacement has not committed; a best-effort restart is
            // harmless after a committed replacement as well because the
            // directory identity remains the same.
            if was_running {
                if let (Some(record), Ok(mut runtime)) = (record.as_ref(), state.runtime.lock()) {
                    let _ = runtime.start(&module_id, record);
                    if previous_state == ModuleRuntimeState::Running {
                        let _ = runtime.set_active(&module_id, true);
                    }
                }
            }
            return Err(CommandError {
                code: error.code,
                message: error.message,
            });
        }
    };
    let discovery = discover_modules(&state.roots);
    if let Ok(mut index) = state.module_index.lock() {
        *index = discovery.records;
    }
    record_log(
        &state,
        "Information",
        "Modules",
        format!("Updated module {} to v{}.", result.id, result.version),
    );
    Ok(result)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CommandError {
    code: &'static str,
    message: String,
}

fn resolve_user_module_directory(module_id: &str) -> Result<PathBuf, CommandError> {
    if !valid_module_id(module_id) {
        return Err(CommandError {
            code: "moduleIdInvalid",
            message: "模块 id 无效。".to_string(),
        });
    }
    let root = user_modules_root().ok_or_else(|| CommandError {
        code: "moduleDirectoryMissing",
        message: "用户模块目录不可用。".to_string(),
    })?;
    let canonical_root = fs::canonicalize(&root).map_err(|_| CommandError {
        code: "moduleDirectoryMissing",
        message: "用户模块目录不存在。".to_string(),
    })?;
    let candidate = canonical_root.join(module_id);
    let metadata = fs::symlink_metadata(&candidate).map_err(|_| CommandError {
        code: "moduleNotFound",
        message: "未找到已安装的用户模块。".to_string(),
    })?;
    if !metadata.is_dir() || importer::is_reparse_point(&metadata) {
        return Err(CommandError {
            code: "moduleDirectoryInvalid",
            message: "模块目录不安全。".to_string(),
        });
    }
    let canonical_directory = fs::canonicalize(&candidate).map_err(|_| CommandError {
        code: "moduleDirectoryInvalid",
        message: "无法解析模块目录。".to_string(),
    })?;
    if canonical_directory.parent() != Some(canonical_root.as_path()) {
        return Err(CommandError {
            code: "moduleDirectoryInvalid",
            message: "模块目录超出用户模块位置。".to_string(),
        });
    }
    Ok(canonical_directory)
}

fn ensure_main_window(window: &WebviewWindow) -> Result<(), CommandError> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err(CommandError {
            code: "mainWindowUnauthorized",
            message: "该操作只能由工具箱主窗口发起。".to_string(),
        })
    }
}

fn repository_error(code: &'static str) -> CommandError {
    CommandError {
        code,
        message: code.to_string(),
    }
}

fn install_official_package(
    app: &tauri::AppHandle,
    state: &HostState,
    candidate: &module_repository::Candidate,
    package: &std::path::Path,
) -> Result<module_repository::Installation, &'static str> {
    use module_repository::Installation;
    // Local import/update/removal share this gate. Native commands use
    // try_lock so the main thread never waits for a worker closing WebViews.
    let _install_guard = state
        .module_install_gate
        .lock()
        .map_err(|_| "InstallFailed")?;
    let root = user_modules_root().ok_or("InstallFailed")?;
    let action = module_repository::installation(candidate, package, &root)?;
    let discovery = discover_modules(&state.roots);
    if let Some(record) = discovery.records.get(&candidate.item.id) {
        if record.source != ModuleSource::User {
            // Development staged modules are immutable here. Do not shadow a
            // newer development build with an older published package.
            let installed =
                host_update::parse_version(&record.version).map_err(|_| "InstallFailed")?;
            let incoming = candidate
                .item
                .version
                .as_deref()
                .and_then(|v| host_update::parse_version(v).ok())
                .ok_or("InvalidCatalog")?;
            return if installed >= incoming {
                Ok(Installation::AlreadyInstalled)
            } else {
                Err("InstallFailed")
            };
        }
    }
    let digest = candidate.sha256()?;
    let source = package.to_string_lossy();
    let result = match action {
        Installation::Import => import_module_package(state, &source, Some(digest), false),
        Installation::Update => {
            update_module_package(app, state, &candidate.item.id, &source, Some(digest), false)
        }
        Installation::AlreadyInstalled => return Ok(action),
    };
    if let Err(error) = result {
        record_log(
            state,
            "Error",
            "Modules",
            format!(
                "Official module installation failed ({}): {}",
                error.code, error.message
            ),
        );
        return Err("InstallFailed");
    }
    let _ = app.emit_to(
        EventTarget::webview_window("main"),
        MODULE_STATE_CHANGED_EVENT,
        serde_json::json!({ "reason": "repositoryInstalled", "moduleId": candidate.item.id }),
    );
    Ok(action)
}

#[tauri::command]
async fn get_official_modules(
    window: WebviewWindow,
    state: State<'_, HostState>,
) -> Result<Vec<module_repository::CatalogItem>, CommandError> {
    ensure_main_window(&window)?;
    state
        .module_repository
        .lock()
        .map_err(|_| repository_error("StateUnavailable"))?
        .begin_catalog()
        .map_err(repository_error)?;
    let fetched = tauri::async_runtime::spawn_blocking(module_repository::fetch_catalog)
        .await
        .unwrap_or(Err("NetworkUnavailable"));
    state
        .module_repository
        .lock()
        .map_err(|_| repository_error("StateUnavailable"))?
        .finish_catalog(fetched)
        .map_err(repository_error)
}

#[tauri::command]
fn get_module_repository_download(
    window: WebviewWindow,
    state: State<'_, HostState>,
) -> Result<module_repository::DownloadSnapshot, CommandError> {
    ensure_main_window(&window)?;
    Ok(state
        .module_repository
        .lock()
        .map_err(|_| repository_error("StateUnavailable"))?
        .snapshot
        .clone())
}

#[tauri::command]
fn download_official_module(
    window: WebviewWindow,
    state: State<'_, HostState>,
    module_id: String,
) -> Result<module_repository::DownloadSnapshot, CommandError> {
    ensure_main_window(&window)?;
    start_repository_download(window.app_handle(), &state, &module_id, None)
}

fn start_repository_download(
    app: &tauri::AppHandle,
    state: &HostState,
    module_id: &str,
    update_candidate: Option<module_repository::Candidate>,
) -> Result<module_repository::DownloadSnapshot, CommandError> {
    let downloads = app
        .path()
        .download_dir()
        .map_err(|_| repository_error("StorageUnavailable"))?;
    let locale = state
        .settings
        .lock()
        .map_err(|_| repository_error("StateUnavailable"))?
        .snapshot()
        .language;
    // Match the native information popup's language convention for System.
    let locale = if locale == "en-US" { "en-US" } else { "zh-CN" }.to_string();
    let (job, candidate, snapshot) = {
        let mut repository = state
            .module_repository
            .lock()
            .map_err(|_| repository_error("StateUnavailable"))?;
        let (job, candidate) = match update_candidate {
            Some(candidate) => repository.begin_candidate_download(candidate, &locale),
            None => repository.begin_download(module_id, &locale),
        }
        .map_err(repository_error)?;
        (job, candidate, repository.snapshot.clone())
    };
    emit_repository_state(app, "repositoryDownloadStarted", module_id);
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<HostState>();
        let downloaded =
            module_repository::download(&candidate, &downloads, &mut |received, verifying| {
                if let Ok(mut repository) = state.module_repository.lock() {
                    repository.progress(job, received, verifying);
                }
            });
        let mut installation = None;
        let outcome = downloaded.and_then(|path| {
            let accepted = state
                .module_repository
                .lock()
                .map(|mut repository| repository.begin_installation(job, &path))
                .unwrap_or(false);
            if !accepted {
                return Err("InstallFailed");
            }
            emit_repository_state(&app, "repositoryInstalling", &candidate.item.id);
            installation = Some(install_official_package(&app, &state, &candidate, &path)?);
            Ok(path)
        });
        let completed = if let Ok(mut repository) = state.module_repository.lock() {
            repository.finish(job, outcome);
            if repository.snapshot.job_id == job
                && matches!(
                    repository.snapshot.status.as_str(),
                    "Completed" | "InstallFailed"
                )
            {
                Some(repository.snapshot.clone())
            } else {
                None
            }
        } else {
            None
        };
        emit_repository_state(&app, "repositoryFinished", &candidate.item.id);
        if let Some(completed) = completed {
            let english = locale == "en-US";
            let failed = completed.status == "InstallFailed";
            let verb = match (english, installation) {
                (true, Some(module_repository::Installation::Import)) => "installed",
                (true, Some(module_repository::Installation::Update)) => "updated",
                (true, Some(module_repository::Installation::AlreadyInstalled)) => {
                    "already installed"
                }
                (true, None) => "installation failed",
                (false, Some(module_repository::Installation::Import)) => "安装完成",
                (false, Some(module_repository::Installation::Update)) => "更新完成",
                (false, Some(module_repository::Installation::AlreadyInstalled)) => {
                    "已安装相同或更新版本"
                }
                (false, None) => "安装未完成",
            };
            let item = device_pairing::ForwardedNotification {
                source_device: None,
                id: format!("module-download-{job}"),
                device_name: "QingToolbox".to_string(),
                app_name: if english { "Modules" } else { "模块" }.to_string(),
                title: if english {
                    format!("{} {verb}", completed.name)
                } else {
                    format!("“{}”{verb}", completed.name)
                },
                body: if failed && english {
                    format!(
                        "The downloaded package was kept. You can import it from:\n{}",
                        completed.saved_path
                    )
                } else if failed {
                    format!(
                        "已保留下载的模块包，可从本地导入：\n{}",
                        completed.saved_path
                    )
                } else if english {
                    "Available in Modules. Load and enable it when needed.".to_string()
                } else {
                    "可在模块列表中按需加载和启用。".to_string()
                },
            };
            let show = state
                .info_popup
                .lock()
                .map(|mut queue| queue.enqueue(item))
                .unwrap_or(false);
            if show {
                present_info_popup(app.clone());
            }
        }
    });
    Ok(snapshot)
}

fn emit_repository_state(app: &tauri::AppHandle, reason: &str, module_id: &str) {
    let _ = app.emit_to(
        EventTarget::webview_window("main"),
        "qmod:module-repository-changed",
        (),
    );
    let _ = app.emit_to(
        EventTarget::webview_window("main"),
        MODULE_STATE_CHANGED_EVENT,
        serde_json::json!({ "reason": reason, "moduleId": module_id }),
    );
}

fn module_update_views(state: &HostState) -> Result<Vec<module_updates::UpdateView>, CommandError> {
    let modules = discover_modules(&state.roots).payload.modules;
    let (preferences, locale) = {
        let settings = state
            .settings
            .lock()
            .map_err(|_| repository_error("StateUnavailable"))?;
        (
            settings.update_preferences(),
            if settings.language() == "en-US" {
                "en-US"
            } else {
                "zh-CN"
            },
        )
    };
    let download = state
        .module_repository
        .lock()
        .map_err(|_| repository_error("StateUnavailable"))?
        .snapshot
        .clone();
    let updates = state
        .module_updates
        .lock()
        .map_err(|_| repository_error("StateUnavailable"))?;
    Ok(modules
        .iter()
        .map(|module| {
            updates.view(
                module,
                !preferences.module_update_disabled_ids.contains(&module.id),
                locale,
                &download,
            )
        })
        .collect())
}

#[tauri::command]
fn get_module_updates(
    window: WebviewWindow,
    state: State<'_, HostState>,
) -> Result<Vec<module_updates::UpdateView>, CommandError> {
    ensure_main_window(&window)?;
    module_update_views(&state)
}

/// Returns false only when another check/download owns the work. No network
/// request is ever made while holding the discovery/runtime/settings mutexes.
fn check_module_updates_blocking(
    app: &tauri::AppHandle,
    requested: Option<&str>,
) -> Result<bool, CommandError> {
    let state = app.state::<HostState>();
    if state
        .module_repository
        .lock()
        .map_err(|_| repository_error("StateUnavailable"))?
        .active()
    {
        return Ok(false);
    }
    let modules = discover_modules(&state.roots).payload.modules;
    if requested.is_some_and(|id| !valid_module_id(id) || !modules.iter().any(|m| m.id == id)) {
        return Err(repository_error("SelectionUnavailable"));
    }
    let installed_ids = modules.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
    let tickets = {
        let mut updates = state
            .module_updates
            .lock()
            .map_err(|_| repository_error("StateUnavailable"))?;
        // Use the same lock order as the preference command. A switch-off
        // between selection and begin must not start a new automatic check.
        let disabled = state
            .settings
            .lock()
            .map_err(|_| repository_error("StateUnavailable"))?
            .update_preferences()
            .module_update_disabled_ids;
        let ids = module_updates::selected_ids(&installed_ids, &disabled, requested);
        updates.retain(&installed_ids);
        if ids.is_empty() {
            return Ok(true);
        }
        updates.begin(&ids)
    };
    if tickets.is_empty() {
        return Ok(false);
    }
    emit_repository_state(app, "moduleUpdateChecking", requested.unwrap_or(""));
    let results = module_repository::fetch_installed_updates(
        &tickets.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
    );
    {
        let mut updates = state
            .module_updates
            .lock()
            .map_err(|_| repository_error("StateUnavailable"))?;
        match results {
            Ok(mut results) => {
                for ticket in &tickets {
                    updates.finish(
                        ticket,
                        results.remove(&ticket.id).unwrap_or(Err("InvalidCatalog")),
                    );
                }
            }
            Err(error) => {
                for ticket in &tickets {
                    updates.finish(ticket, Err(error));
                }
            }
        }
    }
    emit_repository_state(app, "moduleUpdateChecked", requested.unwrap_or(""));
    Ok(true)
}

#[tauri::command]
async fn check_module_update(window: WebviewWindow, module_id: String) -> Result<(), CommandError> {
    ensure_main_window(&window)?;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        check_module_updates_blocking(&app, Some(&module_id)).map(|_| ())
    })
    .await
    .map_err(|_| repository_error("StateUnavailable"))?
}

#[tauri::command]
fn set_module_update_check(
    window: WebviewWindow,
    state: State<'_, HostState>,
    module_id: String,
    enabled: bool,
) -> Result<(), CommandError> {
    ensure_main_window(&window)?;
    if !valid_module_id(&module_id)
        || !discover_modules(&state.roots)
            .payload
            .modules
            .iter()
            .any(|m| m.id == module_id)
    {
        return Err(repository_error("SelectionUnavailable"));
    }
    // Hold the update lock through preference persistence/invalidation, so an
    // in-flight check cannot restore metadata after the user switched it off.
    let mut updates = state
        .module_updates
        .lock()
        .map_err(|_| repository_error("StateUnavailable"))?;
    let mut settings = state
        .settings
        .lock()
        .map_err(|_| repository_error("StateUnavailable"))?;
    let mut disabled = settings.update_preferences().module_update_disabled_ids;
    disabled.retain(|id| id != &module_id);
    if !enabled {
        disabled.push(module_id.clone());
    }
    settings
        .update(SettingsUpdate {
            module_update_disabled_ids: Some(disabled),
            ..Default::default()
        })
        .map_err(|e| CommandError {
            code: e.code,
            message: e.message,
        })?;
    updates.set_enabled(&module_id, enabled);
    drop(settings);
    drop(updates);
    emit_repository_state(
        window.app_handle(),
        "moduleUpdatePreferenceChanged",
        &module_id,
    );
    Ok(())
}

#[tauri::command]
async fn download_module_update(
    window: WebviewWindow,
    module_id: String,
) -> Result<module_repository::DownloadSnapshot, CommandError> {
    ensure_main_window(&window)?;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        // Reconfirm current official metadata on every user-triggered download.
        if !check_module_updates_blocking(&app, Some(&module_id))? {
            return Err(repository_error("Busy"));
        }
        let state = app.state::<HostState>();
        let module = discover_modules(&state.roots)
            .payload
            .modules
            .into_iter()
            .find(|m| m.id == module_id)
            .ok_or_else(|| repository_error("SelectionUnavailable"))?;
        let candidate = state
            .module_updates
            .lock()
            .map_err(|_| repository_error("StateUnavailable"))?
            .download_candidate(&module)
            .map_err(repository_error)?;
        start_repository_download(&app, &state, &module_id, Some(candidate))
    })
    .await
    .map_err(|_| repository_error("StateUnavailable"))?
}

fn start_update_workers(app: tauri::AppHandle) {
    for host in [true, false] {
        let app = app.clone();
        thread::spawn(move || {
            let started = std::time::Instant::now();
            let mut schedule = module_updates::Schedule::default();
            loop {
                let state = app.state::<HostState>();
                if state.update_workers_stopping.load(Ordering::Relaxed) {
                    break;
                }
                let preferences = state.settings.lock().ok().map(|s| s.update_preferences());
                if let Some(p) = preferences {
                    let (startup, interval) = if host {
                        (
                            p.check_host_updates_on_startup,
                            p.host_update_interval_minutes,
                        )
                    } else {
                        (
                            p.check_module_updates_on_startup,
                            p.module_update_interval_minutes,
                        )
                    };
                    if schedule.due(started.elapsed(), startup, interval) {
                        let attempted = if host {
                            match check_host_update_blocking(&app) {
                                Err(e) if e.code == "Busy" || e.code == "updateBusy" => false,
                                _ => true,
                            }
                        } else {
                            check_module_updates_blocking(&app, None).unwrap_or(true)
                        };
                        if attempted {
                            schedule.attempted(started.elapsed());
                        }
                    }
                }
                thread::sleep(Duration::from_secs(5));
            }
        });
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ModuleWindowContext {
    module_id: String,
    name: String,
    version: String,
    icon_data_url: Option<String>,
    protocol_version: u16,
    api_version: u32,
    host_capabilities: Vec<module_api::HostCapability>,
    host_api_capabilities: Vec<module_api::HostCapability>,
    /// The palette and light/dark pair the shell is using. A module window is
    /// told these rather than reading them, so following the shell costs a
    /// module no code at all.
    appearance_preset: String,
    theme: String,
    operations: Vec<String>,
}

impl From<RuntimeError> for CommandError {
    fn from(error: RuntimeError) -> Self {
        Self {
            code: error.code,
            message: error.message,
        }
    }
}

/// Discover manifests only. This command never loads a DLL, starts a module,
/// or accepts a path from the frontend.
#[tauri::command]
fn list_modules(
    state: State<'_, HostState>,
    window: WebviewWindow,
) -> Result<ProtocolEnvelope<ModuleListPayload>, CommandError> {
    ensure_main_window(&window)?;
    let _scan_guard = state.scan_gate.lock().map_err(|_| CommandError {
        code: "stateUnavailable",
        message: "模块扫描状态不可用。".to_string(),
    })?;

    let discovery = discover_modules(&state.roots);
    let request_id = format!("scan-{}", discovery.payload.scanned_at_unix_ms);
    let envelope = ProtocolEnvelope::new("modules.list", request_id, discovery.payload);
    envelope.validate().map_err(|error| CommandError {
        code: error.code,
        message: error.message,
    })?;

    let mut index = state.module_index.lock().map_err(|_| CommandError {
        code: "stateUnavailable",
        message: "模块索引状态不可用。".to_string(),
    })?;
    *index = discovery.records;

    Ok(envelope)
}

pub(crate) fn valid_module_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

fn valid_operation_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b':'))
}

/// Start only the executable recorded in a previously discovered manifest.
/// The frontend cannot submit a path or arbitrary command line.
#[tauri::command]
fn start_module(
    state: State<'_, HostState>,
    window: WebviewWindow,
    module_id: String,
) -> Result<ModuleRuntimeSnapshot, CommandError> {
    ensure_main_window(&window)?;
    let result = (|| {
        let _install_guard = state
            .module_install_gate
            .try_lock()
            .map_err(|_| repository_error("Busy"))?;
        if !valid_module_id(&module_id) {
            return Err(CommandError {
                code: "moduleIdInvalid",
                message: "模块 id 无效。".to_string(),
            });
        }
        let record = state
            .module_index
            .lock()
            .map_err(|_| CommandError {
                code: "stateUnavailable",
                message: "模块索引状态不可用。".to_string(),
            })?
            .get(&module_id)
            .cloned()
            .ok_or_else(|| CommandError {
                code: "moduleNotFound",
                message: "模块尚未发现或清单无效，请先刷新模块。".to_string(),
            })?;

        let mut runtime = state.runtime.lock().map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "模块运行状态不可用。".to_string(),
        })?;
        let snapshot = runtime
            .start(&module_id, &record)
            .map_err(CommandError::from)?;
        drop(runtime);
        record_log(
            &state,
            "Information",
            "Runtime",
            format!("Started module {module_id}."),
        );
        Ok(snapshot)
    })();
    log_module_failure(&state, &module_id, "host/load", result)
}

fn module_is_active(state: &HostState, module_id: &str) -> bool {
    state
        .module_activity
        .lock()
        .map(|active| active.contains(module_id))
        .unwrap_or(false)
}

#[tauri::command]
async fn set_module_active(
    window: WebviewWindow,
    module_id: String,
    active: bool,
) -> Result<ModuleRuntimeSnapshot, CommandError> {
    ensure_main_window(&window)?;
    let app = window.app_handle().clone();
    let diagnostics = Arc::clone(&app.state::<HostState>().module_logs);
    let requested_module = module_id.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<HostState>();
        let result = (|| {
            let _install_guard = state
                .module_install_gate
                .try_lock()
                .map_err(|_| repository_error("Busy"))?;
            let snapshot = state
                .runtime
                .lock()
                .map_err(|_| CommandError {
                    code: "stateUnavailable",
                    message: "模块运行状态不可用。".to_string(),
                })?
                .set_active(&module_id, active)
                .map_err(CommandError::from)?;
            if active && module_id == launcher_overlay::MODULE_ID {
                let record = state
                    .module_index
                    .lock()
                    .ok()
                    .and_then(|index| index.get(&module_id).cloned());
                if let Some(record) = record {
                    let requested = launcher_hotkey_from_state(&state, &module_id, &record)
                        .unwrap_or_else(|| DEFAULT_LAUNCHER_HOTKEY.to_string());
                    state.module_logs.record(
                        module_diagnostics::Level::Information,
                        &module_id,
                        Some(snapshot.generation),
                        "hotkey/register",
                        None,
                        &format!("Registering saved shortcut {requested}."),
                    );
                    if let Err(error) =
                        register_module_hotkey_binding(&app, &state, &module_id, &requested)
                    {
                        state.module_logs.record(
                            module_diagnostics::Level::Error,
                            &module_id,
                            Some(snapshot.generation),
                            "hotkey/register",
                            Some(error.code),
                            &format!(
                            "Failed to register shortcut {requested}: {}. Rolling back activation.",
                            error.message
                        ),
                        );
                        if let Ok(mut runtime) = state.runtime.lock() {
                            let _ = runtime.set_active(&module_id, false);
                        }
                        return Err(error);
                    }
                }
            } else if !active {
                if module_id == launcher_overlay::MODULE_ID {
                    let _ = launcher_keyboard::stop(&app);
                }
                clear_module_hotkey_binding(&app, &state, &module_id)?;
            }
            record_log(
                &state,
                "Information",
                "Runtime",
                format!(
                    "{} module {module_id}.",
                    if active { "Activated" } else { "Deactivated" }
                ),
            );
            state.module_logs.record(
                module_diagnostics::Level::Information,
                &module_id,
                Some(snapshot.generation),
                if active { "activate" } else { "deactivate" },
                None,
                "Host lifecycle operation completed.",
            );
            Ok(snapshot)
        })();
        log_module_failure(
            &state,
            &module_id,
            if active {
                "host/activate"
            } else {
                "host/deactivate"
            },
            result,
        )
    })
    .await
    .map_err(|error| {
        diagnostics.record(
            module_diagnostics::Level::Error,
            &requested_module,
            None,
            "lifecycleWorker",
            Some("moduleLifecycleFailed"),
            &error.to_string(),
        );
        CommandError {
            code: "moduleLifecycleFailed",
            message: error.to_string(),
        }
    })?
}

/// Open the Web surface of a resident module, without activating it. The
/// frontend supplies only the module id; it cannot choose a URL or path.
#[tauri::command]
async fn open_module(
    app: tauri::AppHandle,
    state: State<'_, HostState>,
    window: WebviewWindow,
    module_id: String,
) -> Result<(), CommandError> {
    ensure_main_window(&window)?;
    let result = (|| {
        let _install_guard = state
            .module_install_gate
            .try_lock()
            .map_err(|_| repository_error("Busy"))?;
        if !valid_module_id(&module_id) {
            return Err(CommandError {
                code: "moduleIdInvalid",
                message: "模块 id 无效。".to_string(),
            });
        }
        let record = state
            .module_index
            .lock()
            .map_err(|_| CommandError {
                code: "stateUnavailable",
                message: "模块索引状态不可用。".to_string(),
            })?
            .get(&module_id)
            .cloned()
            .ok_or_else(|| CommandError {
                code: "moduleNotFound",
                message: "模块尚未发现或清单无效，请先刷新模块。".to_string(),
            })?;
        if record.web_entry.is_none() {
            return Err(CommandError {
                code: "moduleUiUnavailable",
                message: "该模块没有 Web 界面。".to_string(),
            });
        }
        {
            let mut runtime = state.runtime.lock().map_err(|_| CommandError {
                code: "stateUnavailable",
                message: "模块运行状态不可用。".to_string(),
            })?;
            if !matches!(
                runtime.snapshot(&module_id).state,
                ModuleRuntimeState::Loaded
                    | ModuleRuntimeState::Running
                    | ModuleRuntimeState::Deactivated
            ) {
                return Err(CommandError {
                    code: "moduleNotLoaded",
                    message: "请先加载模块。".to_string(),
                });
            }
        }
        if let Err(message) = open_module_window(&app, &state, &module_id) {
            return Err(CommandError {
                code: "moduleWindowUnavailable",
                message,
            });
        }
        record_log(
            &state,
            "Information",
            "Runtime",
            format!("Opened module {module_id}."),
        );
        Ok(())
    })();
    log_module_failure(&state, &module_id, "host/open", result)
}

#[tauri::command]
async fn stop_module(
    window: WebviewWindow,
    module_id: String,
) -> Result<ModuleRuntimeSnapshot, CommandError> {
    ensure_main_window(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let app = window.app_handle().clone();
        stop_module_blocking(app.state::<HostState>(), window, module_id)
    })
    .await
    .map_err(|error| CommandError {
        code: "moduleUnloadFailed",
        message: error.to_string(),
    })?
}

fn stop_module_blocking(
    state: State<'_, HostState>,
    window: WebviewWindow,
    module_id: String,
) -> Result<ModuleRuntimeSnapshot, CommandError> {
    ensure_main_window(&window)?;
    let result = (|| {
        let _install_guard = state
            .module_install_gate
            .try_lock()
            .map_err(|_| repository_error("Busy"))?;
        if !valid_module_id(&module_id) {
            return Err(CommandError {
                code: "moduleIdInvalid",
                message: "模块 id 无效。".to_string(),
            });
        }
        let mut runtime = state.runtime.lock().map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "模块运行状态不可用。".to_string(),
        })?;
        let snapshot = runtime.stop(&module_id);
        drop(runtime);
        if module_id == launcher_overlay::MODULE_ID {
            let _ = launcher_keyboard::stop(window.app_handle());
        }
        if let Some(surface) = window
            .app_handle()
            .get_webview_window(&module_window_label(&module_id))
        {
            let _ = surface.destroy();
        }
        let _ = clear_module_hotkey_binding(window.app_handle(), &state, &module_id);
        if module_id == "qing.screenpin" {
            close_screenpin_windows(window.app_handle(), &state);
        }
        record_log(
            &state,
            "Information",
            "Runtime",
            format!("Stopped module {module_id}."),
        );
        Ok(snapshot)
    })();
    log_module_failure(&state, &module_id, "host/unload", result)
}

/// Forward a module-specific operation only when the module declared it in
/// `module.json`. The payload is opaque to the host, but the process and
/// operation identity remain backend-owned and the response is correlated by
/// a host-generated request id inside the runtime manager.
#[tauri::command]
fn invoke_module(
    state: State<'_, HostState>,
    window: WebviewWindow,
    module_id: String,
    method: String,
    payload: Value,
) -> Result<Value, CommandError> {
    ensure_main_window(&window)?;
    let mut dispatched = false;
    let result = (|| {
        if !valid_module_id(&module_id) {
            return Err(CommandError {
                code: "moduleIdInvalid",
                message: "模块 id 无效。".to_string(),
            });
        }
        if !valid_operation_name(&method) {
            return Err(CommandError {
                code: "operationInvalid",
                message: "模块操作名无效。".to_string(),
            });
        }
        let record = state
            .module_index
            .lock()
            .map_err(|_| CommandError {
                code: "stateUnavailable",
                message: "模块索引状态不可用。".to_string(),
            })?
            .get(&module_id)
            .cloned()
            .ok_or_else(|| CommandError {
                code: "moduleNotFound",
                message: "模块尚未发现或清单无效，请先刷新模块。".to_string(),
            })?;
        if !record.operations.contains(&method) {
            return Err(CommandError {
                code: "operationNotDeclared",
                message: "该模块未声明此操作。".to_string(),
            });
        }
        let removed_pin = (module_id == "qing.screenpin" && method == "removePin")
            .then(|| {
                payload
                    .get("pinId")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .flatten();
        let clear_pins = module_id == "qing.screenpin" && method == "clearPins";
        let mut runtime = state.runtime.lock().map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "模块运行状态不可用。".to_string(),
        })?;
        dispatched = true;
        let result = runtime
            .invoke(&module_id, &record, &method, payload)
            .map_err(CommandError::from);
        drop(runtime);
        if result.is_ok() {
            if clear_pins {
                close_screenpin_windows(window.app_handle(), &state);
            } else if let Some(pin_id) = removed_pin {
                close_screenpin_pin_window(window.app_handle(), &state, &pin_id);
            }
        }
        result
    })();
    // The runtime already records failures after dispatch. Keep host validation failures.
    if dispatched { result } else {
        log_module_failure(&state, &module_id, &format!("host/invoke/{method}"), result)
    }
}

/// Invoke an operation from a module-owned Web window. The module id is
/// derived from the window label (`module-<id>`) instead of being accepted
/// from the Web UI. This prevents a compromised module page from reaching a
/// different module's process while keeping the payload JSON-only.
#[tauri::command]
async fn invoke_module_window(
    window: WebviewWindow,
    method: String,
    payload: Value,
) -> Result<Value, CommandError> {
    // Shell icon extraction and module pipe round trips must never block the
    // native message loop (including the synchronous WebView key recorder).
    tauri::async_runtime::spawn_blocking(move || {
        let app = window.app_handle().clone();
        invoke_module_window_blocking(app.state::<HostState>(), window, method, payload)
    })
    .await
    .map_err(|error| CommandError {
        code: "moduleInvokeFailed",
        message: error.to_string(),
    })?
}

fn invoke_module_window_blocking(
    state: State<'_, HostState>,
    window: WebviewWindow,
    method: String,
    payload: Value,
) -> Result<Value, CommandError> {
    let module_id = module_id_for_window(&window).ok_or_else(|| CommandError {
        code: "moduleWindowUnauthorized",
        message: "只有模块窗口可以调用模块操作。".to_string(),
    })?;
    let result = (|| {
        if !valid_operation_name(&method) {
            return Err(CommandError {
                code: "operationInvalid",
                message: "模块操作名无效。".to_string(),
            });
        }
        let record = state
            .module_index
            .lock()
            .map_err(|_| CommandError {
                code: "stateUnavailable",
                message: "模块索引状态不可用。".to_string(),
            })?
            .get(&module_id)
            .cloned()
            .ok_or_else(|| CommandError {
                code: "moduleNotFound",
                message: "模块尚未发现或清单无效，请先刷新模块。".to_string(),
            })?;
        if !record.operations.contains(&method) {
            return Err(CommandError {
                code: "operationNotDeclared",
                message: "该模块未声明此操作。".to_string(),
            });
        }
        let removed_pin = (module_id == "qing.screenpin" && method == "removePin")
            .then(|| {
                payload
                    .get("pinId")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .flatten();
        let clear_pins = module_id == "qing.screenpin" && method == "clearPins";
        let mut runtime = state.runtime.lock().map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "模块运行状态不可用。".to_string(),
        })?;
        let result = runtime
            .invoke(&module_id, &record, &method, payload)
            .map_err(CommandError::from);
        drop(runtime);
        if result.is_ok() {
            if clear_pins {
                close_screenpin_windows(window.app_handle(), &state);
            } else if let Some(pin_id) = removed_pin {
                close_screenpin_pin_window(window.app_handle(), &state, &pin_id);
            }
        }
        result
    })();
    log_module_failure(&state, &module_id, &format!("host/invoke/{method}"), result)
}

/// Return the narrow context a module Web surface needs to initialize its
/// bridge. It intentionally contains no module directory, executable path or
/// user-data path; those remain Rust-only values.
#[tauri::command]
fn get_module_window_context(
    state: State<'_, HostState>,
    window: WebviewWindow,
) -> Result<ModuleWindowContext, CommandError> {
    let module_id = module_id_for_window(&window).ok_or_else(|| CommandError {
        code: "moduleWindowUnauthorized",
        message: "只有模块窗口可以读取模块上下文。".to_string(),
    })?;
    let (name, version, icon_data_url, operations, host_capabilities) = state
        .module_index
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "模块索引状态不可用。".to_string(),
        })?
        .get(&module_id)
        .map(|record| {
            (
                record.name.clone(),
                record.version.clone(),
                record.icon_data_url.clone(),
                record.operations.iter().cloned().collect(),
                record.host_capabilities.iter().copied().collect(),
            )
        })
        .ok_or_else(|| CommandError {
            code: "moduleNotFound",
            message: "模块尚未发现或清单无效，请先刷新模块。".to_string(),
        })?;
    let (appearance_preset, theme) = {
        let store = state.settings.lock().map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "工具箱设置状态不可用。".to_string(),
        })?;
        let snapshot = store.snapshot();
        let (preset, theme) =
            settings::module_appearance(&snapshot.appearance_preset_id, &snapshot.theme_mode);
        (preset.to_string(), theme.to_string())
    };
    Ok(ModuleWindowContext {
        module_id,
        name,
        version,
        icon_data_url,
        protocol_version: protocol::PROTOCOL_VERSION,
        api_version: module_api::API_VERSION,
        host_capabilities,
        host_api_capabilities: module_api::HOST_CAPABILITIES.to_vec(),
        appearance_preset,
        theme,
        operations,
    })
}

/// A single manifest-gated dialog API for every module's Web window.
#[tauri::command]
async fn module_file_dialog(
    window: WebviewWindow,
    request: Value,
) -> Result<Option<module_files::Selection>, CommandError> {
    let result = module_files::select(&window, request).await;
    if let Some(id) = module_id_for_window(&window) {
        log_module_failure(
            &window.app_handle().state::<HostState>(),
            &id,
            "host/fileDialog",
            result,
        )
    } else {
        result
    }
}

#[tauri::command]
fn module_show_notification(
    window: WebviewWindow,
    request: Value,
) -> Result<module_popups::NotificationReceipt, CommandError> {
    let result = module_popups::notify(&window, request);
    if let Some(id) = module_id_for_window(&window) {
        log_module_failure(
            &window.app_handle().state::<HostState>(),
            &id,
            "host/notification",
            result,
        )
    } else {
        result
    }
}

#[tauri::command]
async fn module_show_dialog(
    window: WebviewWindow,
    request: Value,
) -> Result<Option<module_popups::DialogResult>, CommandError> {
    let result = module_popups::show_dialog(&window, request).await;
    if let Some(id) = module_id_for_window(&window) {
        log_module_failure(
            &window.app_handle().state::<HostState>(),
            &id,
            "host/dialog",
            result,
        )
    } else {
        result
    }
}

#[tauri::command]
fn get_module_dialog(window: WebviewWindow) -> Result<Value, CommandError> {
    module_popups::snapshot(&window)
}

#[tauri::command]
fn present_module_dialog(window: WebviewWindow) -> Result<(), CommandError> {
    module_popups::present(&window)
}

#[tauri::command]
fn complete_module_dialog(
    window: WebviewWindow,
    id: String,
    result: Value,
) -> Result<(), CommandError> {
    module_popups::complete(&window, &id, result)
}

#[tauri::command]
fn module_dialog_initialization_failed(window: WebviewWindow) -> Result<(), CommandError> {
    module_popups::initialization_failed(&window)
}

/// Hide only the module window that issued the request. This is intentionally
/// narrower than `hide_to_tray`, so a module cannot hide or manipulate the
/// main shell through its page bridge.
#[tauri::command]
fn hide_module_window(window: WebviewWindow) -> Result<(), CommandError> {
    if module_id_for_window(&window).is_none() {
        return Err(CommandError {
            code: "moduleWindowUnauthorized",
            message: "只有模块窗口可以隐藏自身窗口。".to_string(),
        });
    }
    let launcher = module_id_for_window(&window).as_deref() == Some(launcher_overlay::MODULE_ID);
    if launcher && !launcher_overlay::can_dismiss(&window) {
        return Ok(());
    }
    let result = if launcher {
        launcher_overlay::hide(&window)
    } else {
        window.hide()
    };
    result.map_err(|error| CommandError {
        code: "windowUnavailable",
        message: format!("无法隐藏模块窗口：{error}"),
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ModuleHotkeySnapshot {
    module_id: String,
    hotkey: Option<String>,
    status: &'static str,
}

fn launcher_hotkey_from_state(
    state: &HostState,
    module_id: &str,
    record: &modules::ModuleRecord,
) -> Option<String> {
    if !record.operations.contains("getState") {
        return None;
    }
    let value = state
        .runtime
        .lock()
        .ok()?
        .invoke(
            module_id,
            record,
            "getState",
            Value::Object(Default::default()),
        )
        .ok()?;
    let hotkey = value.get("hotkey")?.as_object()?;
    let key = hotkey.get("keyLabel")?.as_str()?.trim();
    if key.is_empty() || key.chars().count() > 32 {
        return None;
    }
    let mut parts = Vec::new();
    for (field, label) in [
        ("ctrl", "Ctrl"),
        ("alt", "Alt"),
        ("shift", "Shift"),
        ("win", "Super"),
    ] {
        if hotkey.get(field).and_then(Value::as_bool).unwrap_or(false) {
            parts.push(label);
        }
    }
    if parts.is_empty() || !key.bytes().all(|byte| !byte.is_ascii_control()) {
        return None;
    }
    parts.push(key);
    Some(parts.join("+"))
}

/// Register a module-owned shortcut through the host's native global-shortcut
/// backend. The module page may request only its own binding (derived from the
/// window label), and an empty value explicitly releases it. No arbitrary
/// callback or window target crosses the WebView boundary.
#[tauri::command]
fn set_module_hotkey(
    app: tauri::AppHandle,
    state: State<'_, HostState>,
    window: WebviewWindow,
    hotkey: String,
) -> Result<ModuleHotkeySnapshot, CommandError> {
    let module_id = module_id_for_window(&window).ok_or_else(|| CommandError {
        code: "moduleWindowUnauthorized",
        message: "只有模块窗口可以设置模块快捷键。".to_string(),
    })?;
    let result = (|| {
        if hotkey.chars().count() > 64 {
            return Err(CommandError {
                code: "hotkeyInvalid",
                message: "快捷键长度超过限制。".to_string(),
            });
        }
        let declared = state
            .module_index
            .lock()
            .map_err(|_| CommandError {
                code: "stateUnavailable",
                message: "模块索引状态不可用。".to_string(),
            })?
            .get(&module_id)
            .is_some_and(|record| record.operations.contains("setHotkey"));
        if !declared {
            return Err(CommandError {
                code: "operationNotDeclared",
                message: "该模块未声明快捷键设置能力。".to_string(),
            });
        }

        let requested = hotkey.trim().to_string();
        if requested.is_empty() {
            clear_module_hotkey_binding(&app, &state, &module_id)?;
            return Ok(ModuleHotkeySnapshot {
                module_id: module_id.clone(),
                hotkey: None,
                status: "inactive",
            });
        }
        register_module_hotkey_binding(&app, &state, &module_id, &requested)?;
        Ok(ModuleHotkeySnapshot {
            module_id: module_id.clone(),
            hotkey: Some(requested),
            status: if module_is_active(&state, &module_id) {
                "registered"
            } else {
                "inactive"
            },
        })
    })();
    log_module_failure(&state, &module_id, "hotkey/set", result)
}

#[tauri::command]
fn set_launcher_hotkey_recording(window: WebviewWindow, active: bool) -> Result<u64, CommandError> {
    if module_id_for_window(&window).as_deref() != Some(launcher_overlay::MODULE_ID) {
        return Err(CommandError {
            code: "moduleWindowUnauthorized",
            message: "只有启动台可以录入此快捷键。".into(),
        });
    }
    let result = if active {
        launcher_keyboard::start(&window)
    } else {
        launcher_keyboard::stop(window.app_handle()).map(|_| 0)
    };
    result.map_err(|message| CommandError {
        code: "hotkeyRecordingFailed",
        message,
    })
}

#[tauri::command]
fn clear_module_hotkey(
    app: tauri::AppHandle,
    state: State<'_, HostState>,
    window: WebviewWindow,
) -> Result<ModuleHotkeySnapshot, CommandError> {
    let module_id = module_id_for_window(&window).ok_or_else(|| CommandError {
        code: "moduleWindowUnauthorized",
        message: "只有模块窗口可以清理模块快捷键。".to_string(),
    })?;
    let result = (|| {
        clear_module_hotkey_binding(&app, &state, &module_id)?;
        Ok(ModuleHotkeySnapshot {
            module_id: module_id.clone(),
            hotkey: None,
            status: "inactive",
        })
    })();
    log_module_failure(&state, &module_id, "hotkey/clear", result)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScreenPinWindowSnapshot {
    pin_id: String,
    window_label: String,
}

#[tauri::command]
async fn select_screenpin_region(
    app: tauri::AppHandle,
    window: WebviewWindow,
) -> Result<Value, CommandError> {
    if module_id_for_window(&window).as_deref() != Some("qing.screenpin") {
        return Err(CommandError {
            code: "moduleWindowUnauthorized",
            message: "只有屏幕贴图模块可以截图。".into(),
        });
    }
    let _ = window.hide();
    let worker_app = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        std::thread::sleep(std::time::Duration::from_millis(150));
        let state = worker_app.state::<HostState>();
        let record = state
            .module_index
            .lock()
            .map_err(|_| CommandError {
                code: "stateUnavailable",
                message: "模块状态不可用。".into(),
            })?
            .get("qing.screenpin")
            .cloned()
            .ok_or_else(|| CommandError {
                code: "moduleNotFound",
                message: "截图模块未加载。".into(),
            })?;
        if !record.operations.contains("selectRegion")
            || !record.operations.contains("getSelectionResult")
        {
            return Err(CommandError {
                code: "operationNotDeclared",
                message: "请更新屏幕贴图模块。".into(),
            });
        }
        let invoke = |method: &str| -> Result<Value, CommandError> {
            state
                .runtime
                .lock()
                .map_err(|_| CommandError {
                    code: "stateUnavailable",
                    message: "模块状态不可用。".into(),
                })?
                .invoke("qing.screenpin", &record, method, serde_json::json!({}))
                .map_err(CommandError::from)
        };
        invoke("selectRegion")?;
        // Selection must not hold the shared runtime lock while the user is
        // choosing a region. Other modules and the host remain responsive.
        for _ in 0..650 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let result = invoke("getSelectionResult")?;
            if result.get("selecting").and_then(Value::as_bool) != Some(true) {
                return Ok(result);
            }
        }
        Err(CommandError {
            code: "selectionTimeout",
            message: "截图选区已超时。".into(),
        })
    })
    .await
    .map_err(|e| CommandError {
        code: "captureFailed",
        message: e.to_string(),
    });
    let _ = window.show();
    let _ = window.set_focus();
    result?
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
enum PinAction {
    Drag,
    Close,
    ToggleTopmost,
    Resize,
    Copy,
}

#[tauri::command]
fn control_screenpin_window(
    app: tauri::AppHandle,
    state: State<'_, HostState>,
    window: WebviewWindow,
    action: PinAction,
    width: Option<u32>,
    height: Option<u32>,
) -> Result<bool, CommandError> {
    let token = window
        .label()
        .strip_prefix("screenpin-")
        .ok_or_else(|| CommandError {
            code: "pinUnauthorized",
            message: "不是贴图窗口。".into(),
        })?;
    let pin = state
        .screenpin_windows
        .lock()
        .ok()
        .and_then(|r| r.get(token).cloned())
        .ok_or_else(|| CommandError {
            code: "pinUnavailable",
            message: "贴图已关闭。".into(),
        })?;
    let result = match action {
        PinAction::Drag => window.start_dragging(),
        PinAction::Close => window.close(),
        PinAction::ToggleTopmost => {
            let topmost = !window.is_always_on_top().unwrap_or(true);
            window
                .set_always_on_top(topmost)
                .map_err(|e| CommandError {
                    code: "windowFailed",
                    message: e.to_string(),
                })?;
            return Ok(topmost);
        }
        PinAction::Resize => {
            let w = width.filter(|v| (64..=4096).contains(v));
            let h = height.filter(|v| (48..=4096).contains(v));
            let (Some(w), Some(h)) = (w, h) else {
                return Err(CommandError {
                    code: "sizeInvalid",
                    message: "贴图尺寸无效。".into(),
                });
            };
            window.set_size(tauri::LogicalSize::new(w as f64, h as f64))
        }
        PinAction::Copy => {
            let record = state
                .module_index
                .lock()
                .ok()
                .and_then(|r| r.get("qing.screenpin").cloned())
                .ok_or_else(|| CommandError {
                    code: "moduleNotFound",
                    message: "截图模块未加载。".into(),
                })?;
            state
                .runtime
                .lock()
                .map_err(|_| CommandError {
                    code: "stateUnavailable",
                    message: "模块状态不可用。".into(),
                })?
                .invoke(
                    "qing.screenpin",
                    &record,
                    "copyPin",
                    serde_json::json!({"pinId":pin.pin_id}),
                )
                .map_err(CommandError::from)?;
            return Ok(true);
        }
    };
    let _ = app;
    result.map(|_| true).map_err(|e| CommandError {
        code: "windowFailed",
        message: e.to_string(),
    })
}

/// Open a Screen Pin as a real top-level, always-on-top Tauri window. The
/// caller supplies only an opaque pin id; the image bytes are fetched from
/// the trusted Screen Pin process and kept in a host-side token map.
#[tauri::command]
fn open_screenpin_pin(
    app: tauri::AppHandle,
    state: State<'_, HostState>,
    window: WebviewWindow,
    pin_id: String,
) -> Result<ScreenPinWindowSnapshot, CommandError> {
    let module_id = module_id_for_window(&window).ok_or_else(|| CommandError {
        code: "moduleWindowUnauthorized",
        message: "只有模块窗口可以打开浮窗。".to_string(),
    })?;
    if module_id != "qing.screenpin" || !valid_screenpin_pin_id(&pin_id) {
        return Err(CommandError {
            code: "pinIdInvalid",
            message: "截图 id 无效。".to_string(),
        });
    }
    let record = state
        .module_index
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "模块索引状态不可用。".to_string(),
        })?
        .get(&module_id)
        .cloned()
        .ok_or_else(|| CommandError {
            code: "moduleNotFound",
            message: "Screen Pin 模块尚未发现。".to_string(),
        })?;
    if !record.operations.contains("getPin") {
        return Err(CommandError {
            code: "operationNotDeclared",
            message: "Screen Pin 模块未声明浮窗读取能力。".to_string(),
        });
    }

    if let Ok(records) = state.screenpin_windows.lock() {
        if let Some((label, _)) = records.iter().find(|(_, value)| value.pin_id == pin_id) {
            if let Some(existing) = app.get_webview_window(&format!("screenpin-{label}")) {
                let _ = existing.show();
                let _ = existing.unminimize();
                let _ = existing.set_focus();
                return Ok(ScreenPinWindowSnapshot {
                    pin_id,
                    window_label: format!("screenpin-{label}"),
                });
            }
        }
    }

    let value = state
        .runtime
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "模块运行状态不可用。".to_string(),
        })?
        .invoke(
            &module_id,
            &record,
            "getPin",
            serde_json::json!({ "pinId": pin_id }),
        )
        .map_err(CommandError::from)?;
    let pin = value.get("pin").unwrap_or(&value);
    let data_url = pin
        .get("dataUrl")
        .and_then(Value::as_str)
        .filter(|value| value.starts_with("data:image/png;base64,"))
        .ok_or_else(|| CommandError {
            code: "pinDataInvalid",
            message: "截图数据不可用。".to_string(),
        })?
        .to_string();
    if data_url.len() > web::MAX_PIN_DATA_URL_BYTES {
        return Err(CommandError {
            code: "pinDataTooLarge",
            message: "截图数据超过浮窗限制。".to_string(),
        });
    }
    let encoded = data_url
        .strip_prefix("data:image/png;base64,")
        .ok_or_else(|| CommandError {
            code: "pinDataInvalid",
            message: "截图编码格式不可用。".to_string(),
        })?;
    use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
    let decoded = BASE64.decode(encoded).map_err(|_| CommandError {
        code: "pinDataInvalid",
        message: "截图编码格式不可用。".to_string(),
    })?;
    if decoded.is_empty() || decoded.len() > 700 * 1024 {
        return Err(CommandError {
            code: "pinDataTooLarge",
            message: "截图数据超过浮窗限制。".to_string(),
        });
    }
    let x = bounded_i32(pin.get("x"), -32_000, 32_000).unwrap_or(0);
    let y = bounded_i32(pin.get("y"), -32_000, 32_000).unwrap_or(0);
    let width = bounded_i32(pin.get("width"), 1, 4_096)
        .unwrap_or(640)
        .max(64);
    let height = bounded_i32(pin.get("height"), 1, 4_096)
        .unwrap_or(360)
        .max(48);
    let token = new_nonce_for_window().map_err(|message| CommandError {
        code: "windowTokenUnavailable",
        message,
    })?;
    let label = format!("screenpin-{token}");
    let pin_record = ScreenPinWindowRecord {
        pin_id: pin_id.clone(),
        data_url,
    };
    state
        .screenpin_windows
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "浮窗状态不可用。".to_string(),
        })?
        .insert(token.clone(), pin_record);
    // Wry/WebView2 can deadlock when a WebviewWindowBuilder is used directly
    // from a synchronous invoke handler. Build the window on a detached
    // worker, as recommended by Tauri's Windows guidance, and return the
    // opaque handle immediately. The token map keeps the image available until
    // the worker finishes creating the window.
    let app_for_window = app.clone();
    let label_for_window = label.clone();
    let token_for_window = token.clone();
    let queued = thread::Builder::new()
        .name("qing-screenpin-window".to_string())
        .spawn(move || {
            let url = match tauri::Url::parse(&format!("qpin://localhost/{token_for_window}")) {
                Ok(url) => url,
                Err(error) => {
                    eprintln!("Screen Pin window URL unavailable: {error}");
                    remove_screenpin_window_record(&app_for_window, &token_for_window);
                    return;
                }
            };
            let built = tauri::WebviewWindowBuilder::new(
                &app_for_window,
                label_for_window.clone(),
                tauri::WebviewUrl::CustomProtocol(url),
            )
            .title("Screen Pin")
            .inner_size(width as f64, height as f64)
            .min_inner_size(64.0, 48.0)
            .position(x as f64, y as f64)
            .resizable(true)
            .decorations(false)
            .shadow(false)
            .skip_taskbar(true)
            .always_on_top(true)
            .build();
            let pin_window = match built {
                Ok(window) => window,
                Err(error) => {
                    eprintln!("Screen Pin window unavailable: {error}");
                    remove_screenpin_window_record(&app_for_window, &token_for_window);
                    return;
                }
            };
            let app_for_close = app_for_window.clone();
            let _ = pin_window.set_size(tauri::PhysicalSize::new(width as u32, height as u32));
            let _ = pin_window.set_position(tauri::PhysicalPosition::new(x, y));
            let token_for_close = token_for_window.clone();
            pin_window.on_window_event(move |event| {
                if matches!(
                    event,
                    tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed
                ) {
                    remove_screenpin_window_record(&app_for_close, &token_for_close);
                }
            });
        });
    if let Err(error) = queued {
        remove_screenpin_window_record(&app, &token);
        return Err(CommandError {
            code: "windowUnavailable",
            message: format!("无法排队打开截图浮窗：{error}"),
        });
    }
    Ok(ScreenPinWindowSnapshot {
        pin_id,
        window_label: label,
    })
}

fn valid_screenpin_pin_id(value: &str) -> bool {
    value.len() >= 5
        && value.len() <= 24
        && value.starts_with("pin-")
        && value[4..].bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn bounded_i32(value: Option<&Value>, minimum: i32, maximum: i32) -> Option<i32> {
    value
        .and_then(Value::as_i64)
        .and_then(|value| i32::try_from(value).ok())
        .map(|value| value.clamp(minimum, maximum))
}

fn new_nonce_for_window() -> Result<String, String> {
    let mut bytes = [0_u8; 12];
    getrandom::fill(&mut bytes).map_err(|error| format!("无法生成浮窗 token：{error}"))?;
    let mut token = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut token, "{byte:02x}");
    }
    Ok(token)
}

fn close_screenpin_windows<R: tauri::Runtime>(app: &tauri::AppHandle<R>, state: &HostState) {
    let labels = state
        .screenpin_windows
        .lock()
        .ok()
        .map(|mut records| {
            let labels = records
                .keys()
                .map(|token| format!("screenpin-{token}"))
                .collect::<Vec<_>>();
            records.clear();
            labels
        })
        .unwrap_or_default();
    for label in labels {
        if let Some(window) = app.get_webview_window(&label) {
            let _ = window.close();
        }
    }
}

fn remove_screenpin_window_record<R: tauri::Runtime>(app: &tauri::AppHandle<R>, token: &str) {
    if let Some(state) = app.try_state::<HostState>() {
        if let Ok(mut records) = state.screenpin_windows.lock() {
            records.remove(token);
        }
    }
}

fn close_screenpin_pin_window<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    state: &HostState,
    pin_id: &str,
) {
    let labels = state
        .screenpin_windows
        .lock()
        .ok()
        .map(|mut records| {
            let labels = records
                .iter()
                .filter(|(_, record)| record.pin_id == pin_id)
                .map(|(token, _)| format!("screenpin-{token}"))
                .collect::<Vec<_>>();
            records.retain(|_, record| record.pin_id != pin_id);
            labels
        })
        .unwrap_or_default();
    for label in labels {
        if let Some(window) = app.get_webview_window(&label) {
            let _ = window.close();
        }
    }
}

#[cfg(desktop)]
fn register_module_hotkey_binding<R: tauri::Runtime + 'static>(
    app: &tauri::AppHandle<R>,
    state: &HostState,
    module_id: &str,
    requested: &str,
) -> Result<(), CommandError> {
    use std::str::FromStr;
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

    if !module_is_active(state, module_id) {
        return Ok(());
    }
    let shortcut = Shortcut::from_str(requested).map_err(|error| CommandError {
        code: "hotkeyInvalid",
        message: format!("快捷键格式无效：{error}"),
    })?;
    let main_hotkey = state
        .settings
        .lock()
        .ok()
        .map(|settings| settings.snapshot().toggle_hotkey);
    if main_hotkey
        .as_deref()
        .and_then(|value| Shortcut::from_str(value).ok())
        .is_some_and(|value| value.id() == shortcut.id())
    {
        return Err(CommandError {
            code: "hotkeyConflict",
            message: "模块快捷键不能与工具箱主窗口快捷键相同。".to_string(),
        });
    }

    let previous = state
        .module_hotkeys
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "模块快捷键状态不可用。".to_string(),
        })?
        .get(module_id)
        .cloned();
    if previous.as_deref() == Some(requested) {
        return Ok(());
    }
    {
        let bindings = state.module_hotkeys.lock().map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "模块快捷键状态不可用。".to_string(),
        })?;
        let duplicate = bindings
            .iter()
            .filter(|(id, _)| id.as_str() != module_id)
            .any(|(_, value)| {
                Shortcut::from_str(value)
                    .ok()
                    .is_some_and(|candidate| candidate.id() == shortcut.id())
            });
        if duplicate {
            return Err(CommandError {
                code: "hotkeyConflict",
                message: "该快捷键已被另一个模块占用。".to_string(),
            });
        }
    }

    // Release the old registration before claiming the new one. If the new
    // registration fails, restore the old binding so the in-memory map and
    // the OS registration never disagree.
    let previous_shortcut = previous
        .as_deref()
        .map(Shortcut::from_str)
        .transpose()
        .map_err(|error| CommandError {
            code: "hotkeyInvalid",
            message: format!("已保存的模块快捷键格式无效：{error}"),
        })?;
    if let Some(old) = previous_shortcut {
        app.global_shortcut()
            .unregister(old)
            .map_err(|error| CommandError {
                code: "hotkeyUnavailable",
                message: format!("无法更新旧模块快捷键：{error}"),
            })?;
    }

    if let Err(error) = register_native_module_shortcut(app, shortcut, module_id) {
        if let Some(old) = previous_shortcut {
            let _ = register_native_module_shortcut(app, old, module_id);
        }
        return Err(error);
    }

    let mut bindings = match state.module_hotkeys.lock() {
        Ok(bindings) => bindings,
        Err(_) => {
            // The OS registration succeeded, but the host state could not be
            // committed. Roll the native registration back so a later retry
            // cannot observe a shortcut that the map does not describe.
            let _ = app.global_shortcut().unregister(shortcut);
            if let Some(old) = previous_shortcut {
                if let Err(error) = register_native_module_shortcut(app, old, module_id) {
                    eprintln!(
                        "QingToolbox could not restore module hotkey after state lock failure: {}",
                        error.message
                    );
                }
            }
            return Err(CommandError {
                code: "stateUnavailable",
                message: "模块快捷键状态不可用。".to_string(),
            });
        }
    };
    bindings.insert(module_id.to_string(), requested.to_string());
    Ok(())
}

#[cfg(desktop)]
fn register_native_module_shortcut<R: tauri::Runtime + 'static>(
    app: &tauri::AppHandle<R>,
    shortcut: tauri_plugin_global_shortcut::Shortcut,
    module_id: &str,
) -> Result<(), CommandError> {
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

    let module_id_for_callback = module_id.to_string();
    app.global_shortcut()
        .on_shortcut(shortcut, move |app, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                toggle_module_window(app, &module_id_for_callback);
            }
        })
        .map_err(|error| CommandError {
            code: "hotkeyUnavailable",
            message: format!("无法注册模块快捷键：{error}"),
        })
}

#[cfg(not(desktop))]
fn register_module_hotkey_binding<R: tauri::Runtime + 'static>(
    _app: &tauri::AppHandle<R>,
    _state: &HostState,
    _module_id: &str,
    _requested: &str,
) -> Result<(), CommandError> {
    Err(CommandError {
        code: "hotkeyUnavailable",
        message: "当前平台不支持全局模块快捷键。".to_string(),
    })
}

#[cfg(desktop)]
fn clear_module_hotkey_binding<R: tauri::Runtime + 'static>(
    app: &tauri::AppHandle<R>,
    state: &HostState,
    module_id: &str,
) -> Result<(), CommandError> {
    use std::str::FromStr;
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

    let previous_value = state
        .module_hotkeys
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "模块快捷键状态不可用。".to_string(),
        })?
        .get(module_id)
        .cloned();
    let previous_shortcut = previous_value
        .as_deref()
        .map(Shortcut::from_str)
        .transpose()
        .map_err(|error| CommandError {
            code: "hotkeyInvalid",
            message: format!("已保存的模块快捷键格式无效：{error}"),
        })?;
    if let Some(previous) = previous_shortcut {
        app.global_shortcut()
            .unregister(previous)
            .map_err(|error| CommandError {
                code: "hotkeyUnavailable",
                message: format!("无法注销模块快捷键：{error}"),
            })?;
    }
    match state.module_hotkeys.lock() {
        Ok(mut bindings) => {
            bindings.remove(module_id);
            Ok(())
        }
        Err(_) => {
            // Keep the native registration and the in-memory map consistent
            // if the map becomes poisoned while clearing a shortcut.
            if let Some(previous) = previous_value {
                if let Ok(previous) = Shortcut::from_str(&previous) {
                    if let Err(error) = register_native_module_shortcut(app, previous, module_id) {
                        eprintln!(
                            "QingToolbox could not restore module hotkey after state lock failure: {}",
                            error.message
                        );
                    }
                }
            }
            Err(CommandError {
                code: "stateUnavailable",
                message: "模块快捷键状态不可用。".to_string(),
            })
        }
    }
}

#[cfg(not(desktop))]
fn clear_module_hotkey_binding<R: tauri::Runtime + 'static>(
    _app: &tauri::AppHandle<R>,
    state: &HostState,
    module_id: &str,
) -> Result<(), CommandError> {
    if let Ok(mut bindings) = state.module_hotkeys.lock() {
        bindings.remove(module_id);
    }
    Ok(())
}

fn module_id_for_window(window: &WebviewWindow) -> Option<String> {
    module_id_from_window_label(window.label())
}

/// Tauri window labels intentionally have a smaller alphabet than manifest
/// ids (for example, `qing.launcher` contains a dot). Encode the id before it
/// becomes a label instead of replacing characters and introducing collisions.
/// Hex keeps the label deterministic, ASCII-only, and reversible without
/// consulting mutable process state from the window command boundary.
fn module_window_label(module_id: &str) -> String {
    let encoded: String = module_id
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("module-{encoded}")
}

pub(crate) fn module_id_from_window_label(label: &str) -> Option<String> {
    let encoded = label.strip_prefix("module-")?;
    if encoded.is_empty()
        || encoded.len() % 2 != 0
        || !encoded.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return None;
    }
    let bytes = (0..encoded.len())
        .step_by(2)
        .map(|offset| u8::from_str_radix(&encoded[offset..offset + 2], 16).ok())
        .collect::<Option<Vec<_>>>()?;
    let id = String::from_utf8(bytes).ok()?;
    valid_module_id(&id).then_some(id)
}

/// Tauri receives OS file drops at the native window boundary. Keep the
/// paths out of Vue entirely: canonicalize and constrain them here, then
/// deliver them as a manifest-declared module event. This is deliberately
/// limited to launcher entries that Windows can execute/open directly.
fn sanitize_launcher_drop_paths(paths: &[PathBuf]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    paths
        .iter()
        .take(MAX_EXTERNAL_DROP_PATHS)
        .filter(|path| path.is_absolute())
        .filter_map(|path| {
            let canonical = fs::canonicalize(path).ok()?;
            if !canonical.is_file() {
                return None;
            }
            let extension = canonical
                .extension()
                .and_then(|value| value.to_str())
                .map(|value| value.to_ascii_lowercase())?;
            if !matches!(extension.as_str(), "exe" | "lnk" | "url") {
                return None;
            }
            let value = canonical.to_string_lossy().to_string();
            if value.chars().count() > MAX_EXTERNAL_DROP_PATH_LENGTH {
                return None;
            }
            let key = value.replace('/', "\\").to_ascii_lowercase();
            seen.insert(key).then_some(value)
        })
        .collect()
}

/// Handle a native drop asynchronously so a slow module or a first-start
/// handshake never stalls Tauri's window event loop. A successful dispatch
/// emits only a path-free invalidation signal; the launcher Web UI then asks
/// its own module for a fresh, backend-projected state snapshot.
fn handle_window_drop<R: tauri::Runtime + 'static>(
    app: &tauri::AppHandle<R>,
    window_label: &str,
    paths: &[PathBuf],
) {
    let Some(module_id) = module_id_from_window_label(window_label) else {
        return;
    };
    if module_id != launcher_overlay::MODULE_ID {
        return;
    }
    let paths = sanitize_launcher_drop_paths(paths);
    if paths.is_empty() {
        launcher_overlay::drag_state(app, window_label, false);
        return;
    }
    let app = app.clone();
    let label = window_label.to_string();
    thread::spawn(move || {
        let result = (|| -> Result<(), String> {
            let state = app.try_state::<HostState>().ok_or("host unavailable")?;
            let record = state
                .module_index
                .lock()
                .ok()
                .and_then(|index| index.get(&module_id).cloned())
                .ok_or("module unavailable")?;
            if !record.events.contains("launcher.externalDrop") {
                return Err("event not declared".into());
            }
            state
                .runtime
                .lock()
                .map_err(|_| "runtime unavailable".to_string())?
                .send_event(
                    &module_id,
                    &record,
                    "launcher.externalDrop",
                    serde_json::json!({ "paths": paths }),
                )
                .map_err(|error| error.message)?;
            let payload = serde_json::json!({ "reason": "externalDrop" });
            let _ = app.emit_to(
                EventTarget::webview_window(label.clone()),
                MODULE_STATE_CHANGED_EVENT,
                payload.clone(),
            );
            let _ = app.emit_to(
                EventTarget::webview_window("main"),
                MODULE_STATE_CHANGED_EVENT,
                payload,
            );
            Ok(())
        })();
        // Also release the dismissal guard on validation/IPC failure.
        launcher_overlay::drag_state(&app, &label, false);
        if let Err(error) = result {
            eprintln!("Qing Launcher external drop was rejected: {error}");
        }
    });
}

#[tauri::command]
fn get_module_runtime(
    state: State<'_, HostState>,
    window: WebviewWindow,
    module_id: String,
) -> Result<ModuleRuntimeSnapshot, CommandError> {
    ensure_main_window(&window)?;
    if !valid_module_id(&module_id) {
        return Err(CommandError {
            code: "moduleIdInvalid",
            message: "模块 id 无效。".to_string(),
        });
    }
    let mut runtime = state.runtime.lock().map_err(|_| CommandError {
        code: "stateUnavailable",
        message: "模块运行状态不可用。".to_string(),
    })?;
    Ok(runtime.snapshot(&module_id))
}

#[tauri::command]
fn get_all_module_runtime(
    state: State<'_, HostState>,
    window: WebviewWindow,
) -> Result<Vec<ModuleRuntimeSnapshot>, CommandError> {
    ensure_main_window(&window)?;
    let mut runtime = state.runtime.lock().map_err(|_| CommandError {
        code: "stateUnavailable",
        message: "模块运行状态不可用。".to_string(),
    })?;
    Ok(runtime.snapshots())
}

#[tauri::command]
fn get_devices_snapshot(
    window: WebviewWindow,
    state: State<'_, HostState>,
) -> Result<devices::DeviceSnapshot, CommandError> {
    ensure_main_window(&window)?;
    Ok(state.devices.snapshot())
}

fn ensure_info_popup_window(window: &WebviewWindow) -> Result<(), CommandError> {
    if info_popup::is_popup_label(window.label()) {
        Ok(())
    } else {
        Err(CommandError {
            code: "infoPopupUnauthorized",
            message: "仅信息弹窗可读取消息。".to_string(),
        })
    }
}

#[tauri::command]
fn get_info_popup_state(
    window: WebviewWindow,
    state: State<'_, HostState>,
) -> Result<Option<info_popup::Snapshot>, CommandError> {
    ensure_info_popup_window(&window)?;
    Ok(info_popup::snapshot(&state))
}

#[tauri::command]
fn get_info_popup_appearance(
    window: WebviewWindow,
    state: State<'_, HostState>,
) -> Result<Value, CommandError> {
    ensure_info_popup_window(&window)?;
    module_popups::appearance(&state)
}

#[tauri::command]
fn show_info_popup_preview(
    window: WebviewWindow,
    state: State<'_, HostState>,
) -> Result<(), CommandError> {
    ensure_main_window(&window)?;
    if window
        .app_handle()
        .get_webview_window(INFO_POPUP_WINDOW_LABEL)
        .is_none()
    {
        return Err(CommandError {
            code: "infoPopupUnavailable",
            message: "信息弹窗窗口不可用。".to_string(),
        });
    }
    let english = state
        .settings
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "信息弹窗设置不可用。".to_string(),
        })?
        .snapshot()
        .language
        == "en-US";
    let item = device_pairing::ForwardedNotification {
        source_device: None,
        id: format!(
            "preview-{}",
            state
                .info_popup_preview_sequence
                .fetch_add(1, Ordering::Relaxed)
        ),
        device_name: "QingToolbox".to_string(),
        app_name: if english { "Preview" } else { "预览" }.to_string(),
        title: if english {
            "Message popup test"
        } else {
            "信息弹窗测试"
        }
        .to_string(),
        body: if english {
            "This is a local test message."
        } else {
            "这是一条本机生成的测试消息。"
        }
        .to_string(),
    };
    let show = state
        .info_popup
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "信息弹窗状态不可用。".to_string(),
        })?
        .enqueue(item);
    if show {
        present_info_popup(window.app_handle().clone());
    }
    Ok(())
}

#[tauri::command]
fn dismiss_info_popup_item(window: WebviewWindow, id: String) -> Result<(), CommandError> {
    ensure_info_popup_window(&window)?;
    info_popup::dismiss(window.app_handle(), &id);
    Ok(())
}

#[tauri::command]
fn set_info_popup_hit_region(
    window: WebviewWindow,
    state: State<'_, HostState>,
    rects: Vec<info_popup::HitRect>,
    capture: bool,
) -> Result<(), CommandError> {
    ensure_info_popup_window(&window)?;
    let accepted = state
        .info_popup
        .lock()
        .map_err(|_| CommandError {
            code: "stateUnavailable",
            message: "信息弹窗状态不可用。".to_string(),
        })?
        .set_hit_region(rects, capture);
    if accepted {
        Ok(())
    } else {
        Err(CommandError {
            code: "infoPopupInvalid",
            message: "信息弹窗区域无效。".to_string(),
        })
    }
}

#[tauri::command]
fn copy_info_popup_text(
    window: WebviewWindow,
    state: State<'_, HostState>,
    id: String,
    text: String,
) -> Result<(), CommandError> {
    ensure_info_popup_window(&window)?;
    if info_popup::copy(&state, &id, &text) {
        Ok(())
    } else {
        Err(CommandError {
            code: "infoPopupCopyFailed",
            message: "未能复制消息内容。".to_string(),
        })
    }
}

fn start_info_popup_pump(app: tauri::AppHandle) {
    thread::spawn(move || loop {
        let state = app.state::<HostState>();
        let mut incoming = state.devices.take_notifications();
        let english = state
            .settings
            .lock()
            .is_ok_and(|settings| settings.snapshot().language == "en-US");
        incoming.extend(
            state
                .device_transfer
                .take_receive_outcomes()
                .into_iter()
                .map(|result| receive_outcome_popup(result, english)),
        );
        if !incoming.is_empty() {
            let mut show = false;
            if let Ok(mut queue) = state.info_popup.lock() {
                for item in incoming {
                    show |= queue.enqueue(item);
                }
            }
            if show {
                present_info_popup(app.clone());
            }
        }
        thread::sleep(Duration::from_millis(250));
    });
}

fn receive_outcome_popup(
    result: device_transfer::ReceiveOutcome,
    english: bool,
) -> device_pairing::ForwardedNotification {
    let title = match (english, result.succeeded) {
        (true, true) => "File received",
        (true, false) => "Auto-receive failed",
        (false, true) => "文件接收成功",
        (false, false) => "自动接收失败",
    };
    let mut body = format!(
        "{} ({})",
        result.file_name,
        device_transfer::format_file_size(result.size)
    );
    if !result.succeeded {
        body.push_str(if english {
            "\nCheck the receive folder permissions and device connection."
        } else {
            "\n请检查接收目录的权限和设备连接。"
        });
    }
    device_pairing::ForwardedNotification {
        source_device: None,
        id: format!("receive-{}", result.id),
        device_name: result.peer_name,
        app_name: if english {
            "File transfer"
        } else {
            "文件传输"
        }
        .to_string(),
        title: title.to_string(),
        body,
    }
}

fn start_device_transfer_pump(app: tauri::AppHandle) {
    thread::spawn(move || {
        let mut pending_offer: Option<(String, String, u64)> = None;
        let mut announced = false;
        let mut last_announcement: Option<std::time::Instant> = None;
        loop {
            thread::sleep(Duration::from_millis(250));
            let state = app.state::<HostState>();
            if state.update_workers_stopping.load(Ordering::Acquire) {
                break;
            }
            if !state.devices.is_enabled() {
                pending_offer = None;
                announced = false;
                last_announcement = None;
                continue;
            }
            let snapshot = state.device_transfer.snapshot();
            let session = &snapshot["session"];
            let platform = session["peer"]["platform"].as_str().unwrap_or_default();
            let device_id = session["peer"]["deviceId"].as_str();
            let addresses = session["peer"]["addresses"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let trusted = state
                .devices
                .paired_transfer_peer(platform, device_id, &addresses);
            if session["state"] == "WaitingApproval" {
                let method = if trusted.is_some() {
                    "acceptIncomingConnection"
                } else {
                    "rejectIncomingConnection"
                };
                let _ = state.device_transfer.invoke(method, &serde_json::json!({}));
                continue;
            }
            let offer = &snapshot["incomingFile"];
            let Some((peer_id, peer_name)) = trusted else {
                if session["state"] == "Connected" {
                    let _ = state
                        .device_transfer
                        .invoke("disconnect", &serde_json::json!({}));
                }
                pending_offer = None;
                announced = false;
                last_announcement = None;
                continue;
            };
            let Some(file_name) = offer["name"].as_str() else {
                pending_offer = None;
                announced = false;
                last_announcement = None;
                continue;
            };
            let size = offer["size"].as_u64().unwrap_or_default();
            let same_offer = pending_offer.as_ref().is_some_and(|(id, name, length)| {
                id == &peer_id && name == file_name && *length == size
            });
            if !same_offer {
                pending_offer = Some((peer_id.clone(), file_name.to_string(), size));
                announced = false;
                last_announcement = None;
            }
            if !announced
                || last_announcement.is_some_and(|at| at.elapsed() >= Duration::from_secs(3))
            {
                if !announced {
                    show_main_window(&app);
                }
                let _ = app.emit_to(
                    EventTarget::webview_window("main"),
                    "qing:incoming-device-file",
                    serde_json::json!({ "id": peer_id, "name": peer_name }),
                );
                announced = true;
                last_announcement = Some(std::time::Instant::now());
            }
        }
    });
}

#[tauri::command]
fn set_devices_discovery_enabled(
    window: WebviewWindow,
    state: State<'_, HostState>,
    enabled: bool,
) -> Result<devices::DeviceSnapshot, CommandError> {
    ensure_main_window(&window)?;
    let snapshot = state.devices.set_enabled(enabled);
    state
        .device_transfer
        .set_enabled(state.devices.is_enabled());
    Ok(snapshot)
}

#[tauri::command]
fn request_device_pairing(
    window: WebviewWindow,
    state: State<'_, HostState>,
    device_id: String,
) -> Result<devices::DeviceSnapshot, CommandError> {
    ensure_main_window(&window)?;
    state
        .devices
        .request_pairing(&device_id)
        .map_err(|message| CommandError {
            code: "devicePairingFailed",
            message,
        })?;
    Ok(state.devices.snapshot())
}

#[tauri::command]
fn desktop_decision(window: WebviewWindow, session: String, mode: String) -> Result<(), String> {
    ensure_main_window(&window).map_err(|_| "仅主窗口可操作")?;
    device_pairing::desktop::decide(&session,&mode)
}

#[tauri::command]
fn remote_pair_input(window: WebviewWindow, session: String, code: String) -> Result<(), CommandError> {
    ensure_main_window(&window)?;
    device_pairing::remote::input(&session, code).map_err(|message|CommandError{code:"remoteFailed",message})
}

#[tauri::command]
fn adb_console_catalog(window: WebviewWindow) -> Result<serde_json::Value, CommandError> {
    ensure_main_window(&window)?;
    Ok(device_pairing::remote::console::catalog())
}

#[tauri::command]
async fn adb_console_run(window: WebviewWindow, session: String, line: String) -> Result<String, CommandError> {
    ensure_main_window(&window)?;
    let error = |message| CommandError { code: "adbConsoleFailed", message };
    tauri::async_runtime::spawn_blocking(move || device_pairing::remote::console::submit(session, line))
        .await.map_err(|join| error(join.to_string()))?.map_err(error)
}

#[tauri::command]
async fn start_android_remote(app: tauri::AppHandle, window: WebviewWindow, peer_id: String, quality: String, progress: tauri::ipc::Channel<serde_json::Value>) -> Result<(), CommandError> {
    ensure_main_window(&window)?;
    let error = |message| CommandError { code: "remoteFailed", message };
    tauri::async_runtime::spawn_blocking(move || {
        let setup = device_pairing::remote::Setup::new(progress)?;
        app.state::<HostState>().devices.remote_control(&peer_id, &quality, &setup)
    })
        .await.map_err(|join| error(join.to_string()))?.map_err(error)
}

#[tauri::command]
async fn query_paired_device_command(
    app: tauri::AppHandle, window: WebviewWindow, peer_id: String, request: device_commands::Request,
) -> Result<device_commands::Response, CommandError> {
    ensure_main_window(&window)?;
    let error = |message| CommandError { code: "deviceCommandFailed", message };
    tauri::async_runtime::spawn_blocking(move || app.state::<HostState>().devices.query_command(&peer_id, &request))
        .await.map_err(|join| error(join.to_string()))?.map_err(error)
}

#[tauri::command]
fn device_command_consent(window: WebviewWindow, enabled: Option<bool>) -> Result<bool, CommandError> {
    ensure_main_window(&window)?;
    let error = |message| CommandError { code: "deviceCommandConsentFailed", message };
    let profile = paths::user_data_root().ok_or_else(|| error("设备数据目录不可用。".into()))?;
    let path = device_commands::consent_path(&profile);
    if let Some(value) = enabled { device_commands::set_enabled(&path, value).map_err(error)?; }
    Ok(device_commands::enabled(&path))
}

pub fn device_command_cli(args: &[String]) -> Result<serde_json::Value, String> {
    devices::command_cli(args)
}

#[tauri::command]
fn get_device_transfer_target(
    window: WebviewWindow,
    state: State<'_, HostState>,
    peer_id: String,
) -> Result<devices::TransferTarget, CommandError> {
    ensure_main_window(&window)?;
    state
        .devices
        .transfer_target(&peer_id)
        .map_err(|message| CommandError {
            code: "deviceTransferUnavailable",
            message,
        })
}

#[tauri::command]
fn get_device_transfer_state(
    window: WebviewWindow,
    state: State<'_, HostState>,
) -> Result<Value, CommandError> {
    ensure_main_window(&window)?;
    let mut snapshot = state.device_transfer.snapshot();
    // A missed UI event must not hide a pending offer. Resolve the request on
    // the host, using the same paired-device boundary as accept/reject.
    snapshot["incomingRequest"] =
        pending_device_file_request(&snapshot, paired_transfer_session(&state, &snapshot));
    Ok(snapshot)
}

fn pending_device_file_request(snapshot: &Value, paired: Option<(String, String)>) -> Value {
    if snapshot["session"]["state"] != "Connected" || !snapshot["incomingFile"].is_object() {
        return Value::Null;
    }
    paired
        .map(|(id, name)| serde_json::json!({ "id": id, "name": name }))
        .unwrap_or(Value::Null)
}

// A closed host API, not an arbitrary module method or client-selected endpoint.
#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum DeviceTransferAction {
    Connect {},
    Disconnect {},
    SendFile { path: String },
    AcceptIncomingFile { destination_path: String },
    AcceptIncomingFileDefault {},
    RejectIncomingFile {},
}

fn transfer_command_error(error: device_transfer::TransferError) -> CommandError {
    CommandError {
        code: error.code,
        message: error.message,
    }
}

fn paired_transfer_session(state: &HostState, snapshot: &Value) -> Option<(String, String)> {
    let peer = &snapshot["session"]["peer"];
    let addresses = peer["addresses"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    state.devices.paired_transfer_peer(
        peer["platform"].as_str().unwrap_or_default(),
        peer["deviceId"].as_str(),
        &addresses,
    )
}

#[tauri::command]
fn invoke_device_transfer(
    window: WebviewWindow,
    state: State<'_, HostState>,
    peer_id: String,
    action: DeviceTransferAction,
) -> Result<Value, CommandError> {
    ensure_main_window(&window)?;
    if matches!(action, DeviceTransferAction::Connect {}) {
        let target = state
            .devices
            .transfer_target(&peer_id)
            .map_err(|message| CommandError {
                code: "deviceTransferUnavailable",
                message,
            })?;
        return state
            .device_transfer
            .connect_target(&target)
            .map_err(transfer_command_error);
    }
    let snapshot = state.device_transfer.snapshot();
    let paired = paired_transfer_session(&state, &snapshot);
    // Disconnect can also cancel a now-offline session. It never alters pairing.
    let cancel_offline = matches!(action, DeviceTransferAction::Disconnect {}) && paired.is_none();
    if !cancel_offline && !paired.is_some_and(|(id, _)| id == peer_id) {
        return Err(CommandError {
            code: "deviceTransferPeerMismatch",
            message: "传输会话与所选的已连接设备不匹配。".to_string(),
        });
    }
    let (method, payload) = match action {
        DeviceTransferAction::Connect {} => unreachable!(),
        DeviceTransferAction::Disconnect {} => ("disconnect", serde_json::json!({})),
        DeviceTransferAction::SendFile { path } => {
            ("sendFile", serde_json::json!({ "path": path }))
        }
        DeviceTransferAction::AcceptIncomingFile { destination_path } => (
            "acceptIncomingFile",
            serde_json::json!({ "destinationPath": destination_path }),
        ),
        DeviceTransferAction::AcceptIncomingFileDefault {} => {
            ("acceptIncomingFileDefault", serde_json::json!({}))
        }
        DeviceTransferAction::RejectIncomingFile {} => {
            ("rejectIncomingFile", serde_json::json!({}))
        }
    };
    state
        .device_transfer
        .invoke(method, &payload)
        .map_err(transfer_command_error)
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DeviceReceivePreferences {
    #[serde(skip_serializing_if = "Option::is_none")]
    default_directory: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    use_default_directory: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    auto_accept: Option<bool>,
}

#[tauri::command]
fn update_device_receive_preferences(
    window: WebviewWindow,
    state: State<'_, HostState>,
    preferences: DeviceReceivePreferences,
) -> Result<Value, CommandError> {
    ensure_main_window(&window)?;
    let payload = serde_json::to_value(preferences).map_err(|error| CommandError {
        code: "invalidPreferences",
        message: error.to_string(),
    })?;
    state
        .device_transfer
        .invoke("setReceivePreferences", &payload)
        .map_err(transfer_command_error)
}

#[tauri::command]
fn decide_device_pairing(
    window: WebviewWindow,
    state: State<'_, HostState>,
    session_id: String,
    approve: bool,
) -> Result<devices::DeviceSnapshot, CommandError> {
    ensure_main_window(&window)?;
    state
        .devices
        .decide_pairing(&session_id, approve)
        .map_err(|message| CommandError {
            code: "devicePairingFailed",
            message,
        })?;
    Ok(state.devices.snapshot())
}

#[tauri::command]
fn acknowledge_device_notice(
    window: WebviewWindow,
    state: State<'_, HostState>,
    notice_id: String,
) -> Result<(), CommandError> {
    ensure_main_window(&window)?;
    state.devices.acknowledge_notice(&notice_id);
    Ok(())
}

#[tauri::command]
fn decide_device_action(
    window: WebviewWindow,
    state: State<'_, HostState>,
    session_id: String,
    approve: bool,
) -> Result<devices::DeviceSnapshot, CommandError> {
    ensure_main_window(&window)?;
    state
        .devices
        .decide_action(&session_id, approve)
        .map_err(|message| CommandError {
            code: "deviceActionFailed",
            message,
        })?;
    Ok(state.devices.snapshot())
}

#[tauri::command]
fn set_clipboard_relay(window: WebviewWindow, state: State<'_, HostState>, peer_id: String, enabled: bool)
    -> Result<devices::DeviceSnapshot, CommandError> {
    ensure_main_window(&window)?;
    state.devices.set_clipboard(&peer_id,enabled)
        .map_err(|message| CommandError {code:"clipboardConsentFailed",message})?;
    Ok(state.devices.snapshot())
}

#[tauri::command]
fn set_auto_desktop(window: WebviewWindow, state: State<'_, HostState>, peer_id: String, enabled: bool)
    -> Result<devices::DeviceSnapshot, CommandError> {
    ensure_main_window(&window)?;
    state.devices.set_auto_desktop(&peer_id,enabled)
        .map_err(|message| CommandError {code:"desktopConsentFailed",message})?;
    Ok(state.devices.snapshot())
}

#[tauri::command]
fn set_device_remark(
    window: WebviewWindow,
    state: State<'_, HostState>,
    peer_id: String,
    remark: String,
) -> Result<devices::DeviceSnapshot, CommandError> {
    ensure_main_window(&window)?;
    state
        .devices
        .set_remark(&peer_id, &remark)
        .map_err(|message| CommandError {
            code: "deviceRemarkFailed",
            message,
        })?;
    Ok(state.devices.snapshot())
}

#[tauri::command]
fn set_device_relationship(
    window: WebviewWindow,
    state: State<'_, HostState>,
    peer_id: String,
    intimate: bool,
) -> Result<devices::DeviceSnapshot, CommandError> {
    ensure_main_window(&window)?;
    state
        .devices
        .set_relationship(&peer_id, intimate)
        .map_err(|message| CommandError {
            code: "deviceRelationshipFailed",
            message,
        })?;
    Ok(state.devices.snapshot())
}

#[tauri::command]
fn revoke_device_pairing(
    window: WebviewWindow,
    state: State<'_, HostState>,
    peer_id: String,
) -> Result<devices::DeviceSnapshot, CommandError> {
    ensure_main_window(&window)?;
    state
        .devices
        .revoke_pairing(&peer_id)
        .map_err(|message| CommandError {
            code: "deviceRelationshipFailed",
            message,
        })?;
    Ok(state.devices.snapshot())
}

pub fn run() {
    let mut builder = tauri::Builder::default();
    builder = builder.plugin(tauri_plugin_dialog::init());
    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_global_shortcut::Builder::new().build());
        builder = builder.plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ));
    }
    // Desktop smoke tests may run alongside the user's installed QingToolbox.
    // Keep the production single-instance behavior by default, while allowing
    // an explicitly opted-in test process to use its own host instance. The
    // environment variable is only set by local/CI smoke tooling; it is not
    // part of the normal user-facing launch path.
    let disable_single_instance = std::env::var_os("QING_TAURI_DISABLE_SINGLE_INSTANCE").is_some();
    if !disable_single_instance {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !try_handle_update_shutdown(app, &args) {
                show_main_window(app);
            }
        }));
    }
    builder
        .on_window_event(|window, event| {
            if matches!(
                event,
                WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed
            ) {
                if let Some(id) = module_id_from_window_label(window.label()) {
                    window
                        .app_handle()
                        .state::<HostState>()
                        .module_popups
                        .cancel_owner(&id);
                }
            }
            if module_id_from_window_label(window.label()).as_deref()
                == Some(launcher_overlay::MODULE_ID)
            {
                match event {
                    WindowEvent::DragDrop(
                        DragDropEvent::Enter { .. } | DragDropEvent::Over { .. },
                    ) => launcher_overlay::drag_state(window.app_handle(), window.label(), true),
                    WindowEvent::DragDrop(DragDropEvent::Leave) => {
                        launcher_overlay::leave(window.app_handle(), window.label())
                    }
                    WindowEvent::DragDrop(DragDropEvent::Drop { .. }) => {
                        launcher_overlay::begin_import(window.app_handle(), window.label())
                    }
                    _ => {}
                }
            }
            if let WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) = event {
                handle_window_drop(window.app_handle(), window.label(), paths);
            }
        })
        .register_uri_scheme_protocol("qmod", |context, request| {
            serve_module_asset(context.app_handle(), request)
        })
        .register_uri_scheme_protocol("qpin", |context, request| {
            serve_screenpin_asset(context.app_handle(), request)
        })
        .register_uri_scheme_protocol("qfont", |context, request| {
            serve_font_asset(context.app_handle(), request)
        })
        .manage(HostState::new())
        .manage(BuiltinIsland::default())
        .invoke_handler(tauri::generate_handler![
            island_command,
            get_host_info,
            get_official_modules,
            get_module_repository_download,
            get_module_updates,
            check_module_update,
            download_module_update,
            set_module_update_check,
            download_official_module,
            get_devices_snapshot,
            get_info_popup_state,
            get_info_popup_appearance,
            show_info_popup_preview,
            dismiss_info_popup_item,
            set_info_popup_hit_region,
            copy_info_popup_text,
            info_popup::filter_popup,
            info_popup::notification_rules,
            set_devices_discovery_enabled,
            request_device_pairing,
            decide_device_pairing,
            decide_device_action,
            acknowledge_device_notice,
            set_device_remark,
            set_auto_desktop,
            set_clipboard_relay,
            set_device_relationship,
            revoke_device_pairing,
            open_project_repository,
            qing_player,
            companion::companion_status,
            companion::companion_action,
            open_external_url,
            get_host_update_snapshot,
            check_host_update,
            download_host_update,
            cancel_host_update,
            install_host_update,
            get_settings,
            get_startup_registration_status,
            repair_startup_registration,
            get_session_logs,
            set_font,
            import_font,
            update_settings,
            apply_saved_window_size,
            get_main_window_size,
            set_module_startup_authorization,
            import_module,
            inspect_module_package,
            update_module,
            open_module_directory,
            remove_module,
            list_modules,
            hide_to_tray,
            control_main_window,
            show_main_from_floating_badge,
            quick_transfer_feedback,
            start_floating_badge_drag,
            prepare_floating_badge_window,
            acknowledge_floating_badge_presentation,
            start_module,
            set_module_active,
            open_module,
            stop_module,
            invoke_module,
            invoke_module_window,
            get_module_window_context,
            module_file_dialog,
            module_show_notification,
            module_show_dialog,
            get_module_dialog,
            present_module_dialog,
            complete_module_dialog,
            module_dialog_initialization_failed,
            hide_module_window,
            set_module_hotkey,
            set_launcher_hotkey_recording,
            clear_module_hotkey,
            open_screenpin_pin,
            select_screenpin_region,
            control_screenpin_window,
            get_module_runtime,
            get_all_module_runtime,
            get_device_transfer_target,
            query_paired_device_command,
            start_android_remote,
            adb_console_catalog,
            adb_console_run,
            desktop_decision,
            remote_pair_input,
            device_command_consent,
            get_device_transfer_state,
            invoke_device_transfer,
            update_device_receive_preferences
        ])
        .setup(|app| {
            if handle_startup_update_shutdown(app.handle()) {
                return Ok(());
            }
            configure_update_handoff(app.handle());
            let devices=app.handle().clone();
            let sender=app.handle().clone();
            qing_island::file_drop::bind(
                || unsafe {badge_drop::shell_drag()},
                move || devices.state::<HostState>().devices.badge_targets(),
                move |device,paths|badge_drop::dispatch(sender.clone(),device,paths)
            );
            let _ = device_pairing::desktop::APP.set(app.handle().clone());
            let host = app.handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                let _ = host.state::<BuiltinIsland>().access(&host, None);
            });
            app.state::<HostState>().devices.restore_enabled();
            if let Some(hwnd) = app.get_webview_window("main").and_then(|w| w.hwnd().ok()) {
                app.state::<HostState>().devices.watch_clipboard(hwnd.0 as usize);
            }
            let state = app.state::<HostState>();
            state
                .device_transfer
                .set_enabled(state.devices.is_enabled());
            start_info_popup_pump(app.handle().clone());
            start_runtime_supervisor(app.handle().clone());
            start_authorized_modules(app.handle(), &app.state::<HostState>());
            start_device_transfer_pump(app.handle().clone());
            start_update_workers(app.handle().clone());
            record_log(
                &app.state::<HostState>(),
                "Information",
                "Application",
                "QingToolbox session started.",
            );

            // The development host must not take the production host's global shortcut.
            if !paths::is_development() {
                register_toggle_hotkey(app);
            }
            sync_persisted_autostart(app);

            let menu = MenuBuilder::new(app)
                .text("open", "打开工具箱")
                .text("floating-badge", "显示悬浮窗")
                .separator()
                .text("quit", "退出 QingToolbox")
                .build()?;
            let icon = app
                .default_window_icon()
                .cloned()
                .ok_or_else(|| "default window icon is unavailable".to_string())?;
            TrayIconBuilder::with_id("main")
                .icon(icon)
                .tooltip(if paths::is_development() {
                    "QingToolbox [Dev]"
                } else {
                    "QingToolbox"
                })
                .menu(&menu)
                .show_menu_on_left_click(true)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "open" => show_main_window(app),
                    "floating-badge" => show_floating_badge(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;

            if let Some(window) = app.get_webview_window("main") {
                if paths::is_development() {
                    window.set_title("QingToolbox [Dev]")?;
                }
                install_close_behavior(&window);
                if let Some(badge) = app.get_webview_window(FLOATING_BADGE_WINDOW_LABEL) {
                    apply_floating_badge_position(app.handle(), &badge);
                    install_floating_badge_close_behavior(&badge);
                    #[cfg(windows)]
                    badge_drop::install(&badge);
                }
                apply_saved_window_defaults(app.handle(), &window);
                apply_startup_presentation(app.handle(), &window);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building QingToolbox Tauri application")
        .run(|app, event| {
            if matches!(
                event,
                tauri::RunEvent::Exit | tauri::RunEvent::ExitRequested { .. }
            ) {
                clear_update_handoff(app);
                app.state::<HostState>()
                    .update_workers_stopping
                    .store(true, Ordering::Relaxed);
                app.state::<BuiltinIsland>().shutdown();
                stop_all_modules(app);
                app.state::<HostState>().device_transfer.shutdown();
                app.state::<HostState>().devices.stop();
            }
        });
}

fn autostart_sync_enabled() -> bool {
    // A normal release build owns its registration. Development and smoke
    // processes must not unexpectedly edit the user's Run key or launch agent;
    // set this switch only when an integration test explicitly opts in.
    if std::env::var("QING_TAURI_DISABLE_AUTOSTART_SYNC")
        .ok()
        .as_deref()
        == Some("1")
    {
        return false;
    }
    !cfg!(debug_assertions)
        || std::env::var("QING_TAURI_ENABLE_AUTOSTART_SYNC")
            .ok()
            .as_deref()
            == Some("1")
}

fn host_update_network_enabled() -> bool {
    if std::env::var("QING_TAURI_DISABLE_UPDATE_CHECK")
        .ok()
        .as_deref()
        == Some("1")
    {
        return false;
    }
    !cfg!(debug_assertions)
        || std::env::var("QING_TAURI_ENABLE_UPDATE_CHECK")
            .ok()
            .as_deref()
            == Some("1")
}

fn startup_status_for(
    sync_enabled: bool,
    desired: bool,
    registered: Result<bool, String>,
) -> StartupRegistrationSnapshot {
    if !sync_enabled {
        return StartupRegistrationSnapshot {
            can_configure: false,
            registered: false,
            can_repair: false,
            status: "Disabled".to_string(),
            message: "当前开发/烟测环境已禁用登录启动同步。".to_string(),
        };
    }

    match registered {
        Ok(actual) if actual == desired => StartupRegistrationSnapshot {
            can_configure: true,
            registered: actual,
            can_repair: false,
            status: "Healthy".to_string(),
            message: if desired {
                "登录启动已注册。".to_string()
            } else {
                "登录启动未启用。".to_string()
            },
        },
        Ok(actual) => StartupRegistrationSnapshot {
            can_configure: true,
            registered: actual,
            can_repair: true,
            status: "Degraded".to_string(),
            message: "登录启动状态与已保存偏好不一致。".to_string(),
        },
        Err(_) => StartupRegistrationSnapshot {
            can_configure: true,
            registered: false,
            can_repair: true,
            status: "Unavailable".to_string(),
            message: "无法读取登录启动注册状态。".to_string(),
        },
    }
}

fn startup_registration_status<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    desired: bool,
) -> StartupRegistrationSnapshot {
    if !autostart_sync_enabled() {
        return startup_status_for(false, desired, Err(String::new()));
    }
    startup_status_for(true, desired, query_startup_registration(app))
}

#[cfg(desktop)]
fn query_startup_registration<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;

    app.autolaunch()
        .is_enabled()
        .map_err(|error| error.to_string())
}

#[cfg(not(desktop))]
fn query_startup_registration<R: tauri::Runtime>(
    _app: &tauri::AppHandle<R>,
) -> Result<bool, String> {
    Err("autostart is unavailable on this target".to_string())
}

#[cfg(desktop)]
fn sync_launch_at_login<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    enabled: bool,
) -> Result<(), String> {
    use tauri_plugin_autostart::ManagerExt;

    let manager = app.autolaunch();
    if enabled {
        manager.enable().map_err(|error| error.to_string())
    } else {
        manager.disable().map_err(|error| error.to_string())
    }
}

#[cfg(not(desktop))]
fn sync_launch_at_login<R: tauri::Runtime>(
    _app: &tauri::AppHandle<R>,
    _enabled: bool,
) -> Result<(), String> {
    Ok(())
}

fn sync_persisted_autostart<R: tauri::Runtime>(app: &mut tauri::App<R>) {
    if !autostart_sync_enabled() {
        return;
    }
    let enabled = app
        .try_state::<HostState>()
        .and_then(|state| {
            state
                .settings
                .lock()
                .ok()
                .map(|settings| settings.snapshot().launch_at_login)
        })
        .unwrap_or(false);
    if let Err(error) = sync_launch_at_login(app.handle(), enabled) {
        eprintln!("QingToolbox autostart synchronization failed: {error}");
    }
}

#[cfg(desktop)]
fn register_toggle_hotkey<R: tauri::Runtime>(app: &mut tauri::App<R>) {
    use std::str::FromStr;
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

    let value = app
        .try_state::<HostState>()
        .and_then(|state| {
            state
                .settings
                .lock()
                .ok()
                .map(|settings| settings.snapshot().toggle_hotkey)
        })
        .unwrap_or_else(|| "Ctrl+Alt+Space".to_string());
    let shortcut = match Shortcut::from_str(&value) {
        Ok(shortcut) => shortcut,
        Err(error) => {
            eprintln!("QingToolbox global hotkey is invalid ({value}): {error}");
            return;
        }
    };
    let result = app
        .handle()
        .global_shortcut()
        .on_shortcut(shortcut, |_app, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                toggle_main_window(_app);
            }
        });
    if let Err(error) = result {
        eprintln!("QingToolbox global hotkey could not be registered ({value}): {error}");
    }
}

#[cfg(not(desktop))]
fn register_toggle_hotkey<R: tauri::Runtime>(_app: &mut tauri::App<R>) {}

/// Enforce process exits and hello deadlines in Rust. Runtime correctness must
/// not depend on the Vue page polling status or remaining responsive.
fn start_runtime_supervisor<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    thread::spawn(move || {
        let mut previous =
            std::collections::BTreeMap::<String, (ModuleRuntimeState, u64, Option<String>)>::new();
        loop {
            thread::sleep(Duration::from_millis(250));
            let Some(state) = app.try_state::<HostState>() else {
                break;
            };
            let snapshots = {
                let Ok(mut runtime) = state.runtime.lock() else {
                    break;
                };
                runtime.snapshots()
            };
            let mut current = std::collections::BTreeMap::new();
            let mut changed = Vec::new();
            for snapshot in snapshots {
                let signature = (
                    snapshot.state,
                    snapshot.generation,
                    snapshot.last_error.clone(),
                );
                if previous.get(&snapshot.module_id) != Some(&signature) {
                    changed.push(snapshot.clone());
                }
                current.insert(snapshot.module_id.clone(), signature);
            }
            previous = current;
            for snapshot in changed {
                if matches!(
                    snapshot.state,
                    ModuleRuntimeState::Stopped | ModuleRuntimeState::Failed
                ) {
                    let _ = clear_module_hotkey_binding(&app, &state, &snapshot.module_id);
                }
                let _ = app.emit_to(
                    EventTarget::webview_window("main"),
                    MODULE_STATE_CHANGED_EVENT,
                    serde_json::json!({
                        "reason": "runtimeStateChanged",
                        "moduleId": snapshot.module_id,
                        "state": snapshot.state,
                    }),
                );
            }
        }
    });
}

fn handle_startup_update_shutdown<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> bool {
    let args = std::env::args().collect::<Vec<_>>();
    let Some(token) = host_update::update_handoff_token_from_args(&args) else {
        return false;
    };
    if !host_update::registered_update_handoff_token_matches(token)
        || !host_update::is_supported_update_shutdown_target()
    {
        return false;
    }
    host_update::clear_update_handoff_token(token);
    app.exit(0);
    true
}

fn configure_update_handoff<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if paths::is_development() || !host_update::is_supported_update_shutdown_target() {
        return;
    }
    let state = app.state::<HostState>();
    let Some(token) = state.update_handoff_token.as_deref() else {
        record_log(
            &state,
            "Warning",
            "Updates",
            "Update shutdown handoff token could not be generated.",
        );
        return;
    };
    let published = host_update::publish_update_handoff_token(token);
    record_log(
        &state,
        if published { "Information" } else { "Warning" },
        "Updates",
        if published {
            "Update shutdown handoff is ready."
        } else {
            "Update shutdown handoff could not be published."
        },
    );
}

fn clear_update_handoff<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(state) = app.try_state::<HostState>() {
        if let Some(token) = state.update_handoff_token.as_deref() {
            host_update::clear_update_handoff_token(token);
        }
    }
}

fn try_handle_update_shutdown<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    args: &[String],
) -> bool {
    let Some(actual) = host_update::update_handoff_token_from_args(args) else {
        return false;
    };
    let Some(state) = app.try_state::<HostState>() else {
        return false;
    };
    let Some(expected) = state.update_handoff_token.as_deref() else {
        return false;
    };
    if !host_update::update_handoff_token_matches(expected, actual)
        || !host_update::registered_update_handoff_token_matches(actual)
        || !host_update::is_supported_update_shutdown_target()
    {
        record_log(
            &state,
            "Warning",
            "Updates",
            "Rejected an invalid update shutdown handoff.",
        );
        return false;
    }
    shutdown_for_update(app);
    true
}

fn shutdown_for_update<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let Some(state) = app.try_state::<HostState>() else {
        app.exit(0);
        return;
    };
    if state.update_shutdown_requested.swap(true, Ordering::AcqRel) {
        return;
    }
    record_log(
        &state,
        "Information",
        "Updates",
        "Update handoff accepted; shutting down the host cleanly.",
    );
    clear_update_handoff(app);
    stop_all_modules(app);
    state.device_transfer.shutdown();
    state.devices.stop();
    app.exit(0);
}

fn show_main_window<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    floating_transition::cancel(app);
    if let Some(window) = app.get_webview_window("main") {
        if window.show().is_err() { return; }
        let _ = window.unminimize();
        let _ = window.set_focus();
        if let Some(badge) = app.get_webview_window(FLOATING_BADGE_WINDOW_LABEL) { let _ = badge.hide(); }
    }
}

fn show_floating_badge<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let _ = floating_transition::request(app, true);
}

fn toggle_main_window<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let visible = window.is_visible().unwrap_or(false);
        if visible {
            let _ = window.hide();
        } else {
            show_main_window(app);
        }
    }
}

fn toggle_module_window<R: tauri::Runtime>(app: &tauri::AppHandle<R>, module_id: &str) {
    if !module_is_active(&app.state::<HostState>(), module_id) {
        return;
    }
    if module_id == launcher_overlay::MODULE_ID
        && app
            .state::<HostState>()
            .launcher_keyboard
            .lock()
            .map(|r| r.active)
            .unwrap_or(false)
    {
        return;
    }
    let label = module_window_label(module_id);
    let Some(window) = app.get_webview_window(&label) else {
        if module_id == launcher_overlay::MODULE_ID {
            let app = app.clone();
            thread::spawn(move || {
                if let Some(state) = app.try_state::<HostState>() {
                    let _ = open_module_window(&app, &state, launcher_overlay::MODULE_ID);
                }
            });
        }
        return;
    };
    if window.is_visible().unwrap_or(false) {
        if module_id == launcher_overlay::MODULE_ID && !launcher_overlay::can_dismiss(&window) {
            return;
        }
        if module_id == launcher_overlay::MODULE_ID {
            let _ = launcher_overlay::hide(&window);
            return;
        }
        let _ = window.hide();
    } else {
        if module_id == launcher_overlay::MODULE_ID {
            let _ = launcher_overlay::show(&window);
            return;
        }
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn start_authorized_modules<R: tauri::Runtime>(app: &tauri::AppHandle<R>, state: &HostState) {
    let discovery = discover_modules(&state.roots);
    if let Ok(mut index) = state.module_index.lock() {
        *index = discovery.records;
    }
    let ids = state
        .settings
        .lock()
        .ok()
        .map(|settings| settings.snapshot().startup_module_ids)
        .unwrap_or_default();
    let Ok(index) = state.module_index.lock() else {
        return;
    };
    let Ok(mut runtime) = state.runtime.lock() else {
        return;
    };
    let mut started = 0_usize;
    let mut failed = 0_usize;
    let mut launcher_record = None;
    for module_id in ids {
        if let Some(record) = index.get(&module_id) {
            if runtime
                .start(&module_id, record)
                .and_then(|_| runtime.set_active(&module_id, true))
                .is_ok()
            {
                started += 1;
                if module_id == launcher_overlay::MODULE_ID {
                    launcher_record = Some(record.clone());
                }
            } else {
                failed += 1;
            }
        }
    }
    drop(runtime);
    drop(index);
    if let Some(record) = launcher_record {
        let requested = launcher_hotkey_from_state(state, launcher_overlay::MODULE_ID, &record)
            .unwrap_or_else(|| DEFAULT_LAUNCHER_HOTKEY.to_string());
        if let Err(error) =
            register_module_hotkey_binding(app, state, launcher_overlay::MODULE_ID, &requested)
        {
            eprintln!("Launcher startup shortcut unavailable: {}", error.message);
        }
    }
    record_log(
        state,
        if failed == 0 {
            "Information"
        } else {
            "Warning"
        },
        "Runtime",
        format!("Startup authorization processed: {started} started, {failed} failed."),
    );
}

fn stop_all_modules<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(state) = app.try_state::<HostState>() {
        let ids = state
            .module_hotkeys
            .lock()
            .ok()
            .map(|bindings| bindings.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        for id in ids {
            let _ = clear_module_hotkey_binding(app, &state, &id);
        }
        close_screenpin_windows(app, &state);
        if let Ok(mut runtime) = state.runtime.lock() {
            runtime.stop_all();
        }
        state.module_logs.flush();
    }
}

fn apply_startup_presentation<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    window: &WebviewWindow<R>,
) {
    let configured = app
        .try_state::<HostState>()
        .and_then(|state| {
            state
                .settings
                .lock()
                .ok()
                .map(|settings| settings.snapshot().startup_presentation)
        })
        .unwrap_or_else(|| "main".to_string());
    // Smoke and local development can request a deterministic visible window
    // without changing the user's persisted preference. Production has no
    // override unless the environment is explicitly set.
    let presentation = std::env::var("QING_TAURI_STARTUP_PRESENTATION")
        .ok()
        .filter(|value| matches!(value.as_str(), "main" | "minimized" | "tray"))
        .unwrap_or(configured);
    match presentation.as_str() {
        "minimized" => {
            let _ = window.show();
            let _ = window.minimize();
        }
        "tray" => {
            let _ = floating_transition::request(app, false);
        }
        _ => show_main_window(app),
    }
}

fn apply_saved_window_defaults<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    window: &WebviewWindow<R>,
) {
    if let Some(snapshot) = app.try_state::<HostState>().and_then(|state| {
        state
            .settings
            .lock()
            .ok()
            .map(|settings| settings.snapshot())
    }) {
        let _ = window.set_size(tauri::LogicalSize::new(
            snapshot.window_width as f64,
            snapshot.window_height as f64,
        ));
        if snapshot.startup_fullscreen {
            let _ = window.set_fullscreen(true);
        }
    }
}

fn apply_floating_badge_position<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    badge: &WebviewWindow<R>,
) {
    let position = app.try_state::<HostState>().and_then(|state| {
        state
            .settings
            .lock()
            .ok()
            .and_then(|settings| settings.floating_badge_position())
    });
    if let Some((left, top)) = position {
        let _ = badge.set_position(tauri::LogicalPosition::new(left, top));
    } else if let Ok(Some(monitor)) = badge.primary_monitor() {
        let monitor_position = monitor.position();
        let monitor_size = monitor.size();
        let badge_size = (badge_extent(app) * monitor.scale_factor()).round() as i32;
        let margin = (16.0 * monitor.scale_factor()).round() as i32;
        let left = monitor_position.x + monitor_size.width as i32 - badge_size - margin;
        let top = monitor_position.y + margin;
        let _ = badge.set_position(tauri::PhysicalPosition::new(left, top));
    }
}

fn install_floating_badge_close_behavior(window: &WebviewWindow) {
    let app = window.app_handle().clone();
    let badge = window.clone();
    window.on_window_event(move |event| match event {
        #[cfg(windows)]
        WindowEvent::DragDrop(drag) => badge_drop::event(&badge, drag),
        #[cfg(windows)]
        WindowEvent::Moved(_) if badge_drop::expanded() => {},
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            show_main_window(&app);
        }
        WindowEvent::Moved(_) => {
            let Some(state) = app.try_state::<HostState>() else {
                return;
            };
            let generation = state
                .floating_badge_move_generation
                .fetch_add(1, Ordering::AcqRel)
                + 1;
            let app_for_save = app.clone();
            let badge_for_save = badge.clone();
            let _ = thread::Builder::new()
                .name("qing-floating-badge-position".to_string())
                .spawn(move || {
                    thread::sleep(Duration::from_millis(250));
                    let Some(state) = app_for_save.try_state::<HostState>() else {
                        return;
                    };
                    #[cfg(windows)]
                    if badge_drop::expanded() { return; }
                    if state.floating_badge_move_generation.load(Ordering::Acquire) == generation {
                        let _ = persist_floating_badge_position(&app_for_save, &badge_for_save);
                    }
                });
        }
        _ => {}
    });
}

fn install_close_behavior(window: &WebviewWindow) {
    let window_for_handler = window.clone();
    let app = window.app_handle().clone();
    window.on_window_event(move |event| {
        let WindowEvent::CloseRequested { api, .. } = event else {
            return;
        };
        let behavior = app
            .try_state::<HostState>()
            .and_then(|state| {
                state
                    .settings
                    .lock()
                    .ok()
                    .map(|settings| settings.snapshot().close_behavior)
            })
            .unwrap_or_else(|| "tray".to_string());
        match behavior.as_str() {
            "exit" => {
                // Prevent the event first and let Tauri's exit path perform
                // the normal module supervisor cleanup exactly once.
                api.prevent_close();
                app.exit(0);
            }
            "ask" => {
                api.prevent_close();
                let Some(state) = app.try_state::<HostState>() else {
                    let _ = window_for_handler.hide();
                    return;
                };
                if state.close_prompt_active.swap(true, Ordering::AcqRel) {
                    return;
                }
                let callback_app = app.clone();
                let callback_window = window_for_handler.clone();
                app.dialog()
                    .message("关闭窗口后要如何处理 QingToolbox？")
                    .title("QingToolbox")
                    .kind(MessageDialogKind::Info)
                    .buttons(MessageDialogButtons::OkCancelCustom(
                        "退出工具箱".to_string(),
                        "最小化到托盘".to_string(),
                    ))
                    .parent(&window_for_handler)
                    .show(move |should_exit| {
                        if let Some(state) = callback_app.try_state::<HostState>() {
                            state.close_prompt_active.store(false, Ordering::Release);
                        }
                        if should_exit {
                            callback_app.exit(0);
                        } else {
                            let _ = callback_window.hide();
                        }
                    });
            }
            _ => {
                api.prevent_close();
                let _ = window_for_handler.hide();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn pending_receive_request_requires_a_connected_offer_and_paired_peer() {
        use super::pending_device_file_request;
        let snapshot = serde_json::json!({
            "session": {"state": "Connected"},
            "incomingFile": {"name": "photo.png", "size": 1024}
        });
        let paired = Some(("paired-id".to_string(), "PHONE".to_string()));
        assert_eq!(
            pending_device_file_request(&snapshot, paired.clone()),
            serde_json::json!({"id": "paired-id", "name": "PHONE"})
        );
        assert!(pending_device_file_request(&snapshot, None).is_null());
        let mut idle = snapshot.clone();
        idle["session"]["state"] = serde_json::json!("Idle");
        assert!(pending_device_file_request(&idle, paired.clone()).is_null());
        let mut completed = snapshot;
        completed["incomingFile"] = serde_json::Value::Null;
        assert!(pending_device_file_request(&completed, paired).is_null());
    }

    #[test]
    fn device_transfer_api_rejects_arbitrary_methods_and_endpoints() {
        use super::{DeviceReceivePreferences, DeviceTransferAction};
        assert!(serde_json::from_value::<DeviceTransferAction>(
            serde_json::json!({"kind":"connect"})
        )
        .is_ok());
        assert!(serde_json::from_value::<DeviceTransferAction>(
            serde_json::json!({"kind":"connect", "serviceName":"untrusted"})
        )
        .is_err());
        assert!(serde_json::from_value::<DeviceTransferAction>(
            serde_json::json!({"kind":"execute", "path":"C:/bad.exe"})
        )
        .is_err());
        assert!(serde_json::from_value::<DeviceReceivePreferences>(
            serde_json::json!({"autoAccept":"true"})
        )
        .is_err());
    }

    use super::{
        civil_date_from_days, module_id_from_window_label, module_window_label, now_rfc3339,
        record_log, sanitize_launcher_drop_paths, startup_status_for, HostState, InfoPopupQueue,
        MAX_SESSION_LOG_ENTRIES,
    };
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn module_command_errors_are_retained_with_their_original_code() {
        let state = HostState::new();
        let result = super::log_module_failure::<()>(
            &state,
            "qing.launcher",
            "host/activate",
            Err(super::CommandError {
                code: "hotkeyUnavailable",
                message: "Shortcut registration failed (1409).".into(),
            }),
        );
        assert_eq!(result.unwrap_err().code, "hotkeyUnavailable");
        let entries = state.module_logs.snapshot();
        assert!(entries
            .iter()
            .any(|entry| entry.category == "Module/qing.launcher"
                && entry.message.contains("host/activate (hotkeyUnavailable)")));
    }

    #[test]
    fn module_window_label_is_the_only_authorized_shape() {
        let label = module_window_label("qing.launcher");
        assert_eq!(label, "module-71696e672e6c61756e63686572");
        assert_eq!(
            module_id_from_window_label(&label).as_deref(),
            Some("qing.launcher")
        );
        assert!(module_id_from_window_label("main").is_none());
        assert!(module_id_from_window_label("module-2e2e2f2f657363617065").is_none());
        assert!(module_id_from_window_label("module-").is_none());
    }

    #[test]
    fn pdf_dialog_permissions_are_scoped_to_the_pdf_window() {
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/pdf.json")).unwrap();
        assert_eq!(
            capability["windows"],
            serde_json::json!([module_window_label("qing.pdf")])
        );
        assert_eq!(
            capability["permissions"],
            serde_json::json!(["dialog:allow-open", "dialog:allow-save"])
        );
        let module: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/module.json")).unwrap();
        assert_eq!(module["permissions"], serde_json::json!(["core:default"]));
        assert!(capability.get("remote").is_none());
    }

    #[test]
    fn generic_module_capability_does_not_grant_raw_dialog_plugin_access() {
        let module: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/module.json")).unwrap();
        assert_eq!(module["permissions"], serde_json::json!(["core:default"]));
        assert!(module.get("remote").is_none());
        assert_eq!(
            module["windows"],
            serde_json::json!(["module-*", "screenpin-*"])
        );
    }

    #[test]
    fn floating_badge_label_is_not_a_main_or_module_window() {
        assert_ne!(super::FLOATING_BADGE_WINDOW_LABEL, "main");
        assert!(module_id_from_window_label(super::FLOATING_BADGE_WINDOW_LABEL).is_none());
    }

    #[test]
    fn preview_popup_uses_the_same_bounded_queue_as_device_messages() {
        let mut queue = InfoPopupQueue::default();
        let make = |id: &str| crate::device_pairing::ForwardedNotification {
            source_device: None,
            id: id.to_string(),
            device_name: "QingToolbox".to_string(),
            app_name: "预览".to_string(),
            title: "测试".to_string(),
            body: "示例".to_string(),
        };
        assert!(queue.enqueue(make("preview-1")));
        assert!(queue.enqueue(make("device-1")));
        assert!(!queue.enqueue(make("preview-1")));
        assert!(!queue.enqueue(make("device-1")));
    }

    #[test]
    fn automatic_receive_results_use_the_message_popup_without_raw_errors_or_paths() {
        for (english, succeeded, title) in [
            (true, true, "File received"),
            (true, false, "Auto-receive failed"),
            (false, true, "文件接收成功"),
            (false, false, "自动接收失败"),
        ] {
            let item = super::receive_outcome_popup(
                crate::device_transfer::ReceiveOutcome {
                    id: "attempt-1".to_string(),
                    peer_name: "Phone".to_string(),
                    file_name: "中文.pdf".to_string(),
                    size: 1536,
                    succeeded,
                },
                english,
            );
            assert_eq!(item.id, "receive-attempt-1");
            assert_eq!(item.device_name, "Phone");
            assert_eq!(item.title, title);
            assert!(item.body.contains("中文.pdf (1.5 KB)"));
            assert_eq!(item.body.contains('\n'), !succeeded);
        }
    }

    #[test]
    fn launcher_drop_boundary_accepts_only_existing_shortcuts_and_executables() {
        let root = std::env::temp_dir().join(format!(
            "qingtoolbox-drop-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        fs::create_dir_all(&root).expect("drop test directory");
        let exe = root.join("Demo.EXE");
        let shortcut = root.join("Demo.lnk");
        let url = root.join("Demo.url");
        let text = root.join("Demo.txt");
        fs::write(&exe, b"exe").expect("exe");
        fs::write(&shortcut, b"shortcut").expect("shortcut");
        fs::write(&url, b"url").expect("url");
        fs::write(&text, b"text").expect("text");

        let accepted = sanitize_launcher_drop_paths(&[
            exe.clone(),
            exe.clone(),
            shortcut.clone(),
            url.clone(),
            text,
            root.join("missing.exe"),
        ]);
        assert_eq!(accepted.len(), 3);
        assert!(accepted
            .iter()
            .any(|value| value.to_ascii_lowercase().ends_with("demo.exe")));
        assert!(accepted
            .iter()
            .any(|value| value.to_ascii_lowercase().ends_with("demo.lnk")));
        assert!(accepted
            .iter()
            .any(|value| value.to_ascii_lowercase().ends_with("demo.url")));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn session_logs_are_timestamped_and_bounded() {
        assert_eq!(civil_date_from_days(0), (1970, 1, 1));
        let timestamp = now_rfc3339();
        assert!(timestamp.ends_with('Z'));
        assert_eq!(timestamp.len(), 24);

        let state = HostState::new();
        for index in 0..(MAX_SESSION_LOG_ENTRIES + 3) {
            record_log(&state, "Information", "Test", format!("event-{index}"));
        }
        let entries = state.session_logs.lock().expect("session logs");
        assert_eq!(entries.len(), MAX_SESSION_LOG_ENTRIES);
        assert_eq!(
            entries.first().map(|entry| entry.message.as_str()),
            Some("event-3")
        );
        assert_eq!(
            entries.last().map(|entry| entry.message.as_str()),
            Some("event-258")
        );
    }

    #[test]
    fn startup_status_reports_registration_health_without_sensitive_details() {
        let healthy = startup_status_for(true, true, Ok(true));
        assert_eq!(healthy.status, "Healthy");
        assert!(healthy.can_configure);
        assert!(!healthy.can_repair);
        assert!(healthy.registered);

        let degraded = startup_status_for(true, true, Ok(false));
        assert_eq!(degraded.status, "Degraded");
        assert!(degraded.can_repair);
        assert!(!degraded.message.contains("HKCU"));

        let unavailable = startup_status_for(true, false, Err("private registry path".to_string()));
        assert_eq!(unavailable.status, "Unavailable");
        assert!(unavailable.can_repair);
        assert_eq!(unavailable.message, "无法读取登录启动注册状态。");

        let disabled = startup_status_for(false, true, Ok(true));
        assert_eq!(disabled.status, "Disabled");
        assert!(!disabled.can_configure);
        assert!(!disabled.can_repair);
        assert!(!disabled.registered);
    }
}
