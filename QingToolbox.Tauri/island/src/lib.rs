//! Built-in island: providers and rendering run on dedicated threads.
#![allow(dead_code)]
mod activity;
mod codex_turns;
mod ambient;
mod blur;
mod broker;
mod diagnostics;
mod display;
mod fullscreen;
mod host_font;
mod overlay;
mod paths;
mod priority;
mod programs;
mod providers;
mod rich_text;
#[cfg(windows)]
mod music;
#[cfg(windows)]
mod performance;
mod settings;
mod quotas;
mod text_template;
mod timers;

#[cfg(windows)]
mod gpu_glass;
#[cfg(windows)]
mod renderer;
#[cfg(windows)]
mod avoid;
#[cfg(windows)]
mod win32;
#[cfg(windows)]
pub mod file_drop;

use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc, Arc, Condvar, Mutex,
    },
    time::{Duration, Instant},
};

use serde_json::{json, Value};

use crate::activity::{ActivityState, LiveActivity, ProviderKind};
use crate::broker::ActivityBroker;
use crate::overlay::{IslandModel, IslandState};
use crate::providers::{mock::MockProvider, Provider, ProviderStatus};
use crate::settings::{Settings, SettingsPatch};


/// How many activities the expanded island lists before collapsing the rest
/// into `+N`. Three fits without scrolling at the expanded size.
const VISIBLE_LIMIT: usize = 3;

/// Upper bound on how long the tick thread will sleep.
///
/// The tick thread normally sleeps according to the broker's own expiry
/// schedule, which on an idle machine is unbounded. This cap exists so that a
/// clock change, a missed wakeup or a state change arriving from another thread
/// is still noticed. One wake per second for an otherwise idle process sits
/// below the threshold where it shows up in Task Manager, and it is *not* a
/// poll: no provider is queried unless its own interval has elapsed.
const MAX_TICK_SLEEP: Duration = Duration::from_secs(1);

/// Logical inset from the work-area edge.
const EDGE_MARGIN_LOGICAL: f64 = 8.0;

// ---------------------------------------------------------------------------
/// A failure that belongs to the caller, not to the process.
#[derive(Debug, Clone)]
struct ModuleError {
    code: &'static str,
    message: String,
}

impl ModuleError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid_payload", message)
    }

    fn unknown_method() -> Self {
        Self::new("unknown_method", "未知的实时活动操作。")
    }
}

// ---------------------------------------------------------------------------
// Overlay commands
// ---------------------------------------------------------------------------

/// One instruction for the overlay thread.
///
/// The tick thread never touches a window: it sends one of these and moves on.
/// If the overlay is busy the message waits in a queue, which is the correct
/// behaviour — dropping a resize would leave the window the wrong size.
enum OverlayCommand {
    Satellite(usize, bool),
    OpenDevices(Box<dyn Fn() + Send>),
    /// Recompute geometry and visibility from this content.
    Sync {
        settings: Settings,
        focus: Option<LiveActivity>,
        stack: Vec<LiveActivity>,
        overflow: usize,
        ambient: Option<ambient::AmbientContent>,
        temporarily_hidden: bool,
        /// Set while a fullscreen application owns the foreground.
        fullscreen: bool,
    },
    /// Show a scripted preview without touching broker state.
    Preview {
        settings: Settings,
        focus: LiveActivity,
        stack: Vec<LiveActivity>,
        ambient: Option<ambient::AmbientContent>,
    },
    /// End a preview and return to whatever the broker says.
    EndPreview,
    /// Leave the message loop and destroy the window.
    Shutdown,
}

/// The channel to the overlay thread, plus the slot recording a creation
/// failure.
///
/// The sender is `Clone` and the failure slot is an `Arc`, so a handler can
/// hold a copy while the owner keeps the joinable thread. That split is what
/// lets the module send commands without owning the thread's lifetime.
#[derive(Clone)]
struct OverlayChannel {
    sender: mpsc::Sender<OverlayCommand>,
    failure: Arc<Mutex<Option<String>>>,
    thread_id: Arc<AtomicU32>,
    report: Arc<Mutex<Value>>,
}

impl OverlayChannel {
    fn send(&self, command: OverlayCommand) {
        // A closed channel means the overlay thread has already exited. That is
        // a normal shutdown race, not an error worth surfacing.
        let _ = self.sender.send(command);
        #[cfg(windows)]
        crate::win32::wake_thread(self.thread_id.load(Ordering::Acquire));
    }

    fn failure(&self) -> Option<String> {
        self.failure
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

/// Owns the overlay thread so shutdown can join it.
struct OverlayRuntime {
    channel: OverlayChannel,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl OverlayRuntime {
    fn start() -> Self {
        let (sender, receiver) = mpsc::channel::<OverlayCommand>();
        let failure = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_id = Arc::new(AtomicU32::new(0));
        let report = Arc::new(Mutex::new(Value::Null));
        let thread = {
            let failure = Arc::clone(&failure);
            let stop = Arc::clone(&stop);
            let thread_id = Arc::clone(&thread_id);
            let report = Arc::clone(&report);
            std::thread::Builder::new()
                .name("qing-island-overlay".to_string())
                .spawn(move || run_overlay_thread(receiver, failure, stop, thread_id, report))
        };
        let thread = match thread {
            Ok(thread) => Some(thread),
            Err(error) => {
                let message = format!("could not start overlay thread: {error}");
                diagnostics::error("overlay", &message);
                *failure.lock().unwrap_or_else(|p| p.into_inner()) = Some(message);
                None
            }
        };
        Self {
            channel: OverlayChannel {
                sender,
                failure,
                thread_id,
                report,
            },
            stop,
            thread,
        }
    }

    /// Signal the overlay to stop and wait for it. Joining is what guarantees
    /// the HWND is destroyed before the process exits.
    fn shutdown(&mut self) {
        self.channel.send(OverlayCommand::Shutdown);
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

// ---------------------------------------------------------------------------
// Module state
// ---------------------------------------------------------------------------

/// Everything the invoke handlers read or write.
pub type DeviceValues = std::collections::BTreeMap<String, Option<String>>;
type DeviceSource = Box<dyn Fn() -> DeviceValues + Send>;
type CodexLog = Box<dyn Fn(bool, &str, &str) + Send>;

// Only emit fixed diagnostic categories. Provider errors can contain private data.
fn codex_report(enabled:bool, running:bool, probe_failed:bool, health:providers::ProviderHealth,
    data:&providers::codex::worker::AccountSnapshot)->(bool,&'static str,&'static str) {
    use providers::ProviderHealth::*;
    if !enabled { return (false,"disabled","灵动岛未启用") }
    if probe_failed { return (true,"probeFailed","Codex 进程检测失败") }
    if !running {return (false,"notRunning","未检测到 Codex 进程")}
    match health {
        Disabled => return (false,"starting","已检测到 Codex，正在启动观察器"),
        Unavailable => return (true,"cliMissing","找不到 Codex CLI，请检查安装位置和 PATH"),
        Disconnected => return (true,"disconnected","Codex app-server 未连接，等待重试"),
        Connected => {}
    }
    match data.error.as_deref() {
        Some("接口未返回 Codex 额度信息") => (true,"limitsEmpty","额度接口未返回可用窗口，请核对登录方式和账号类型"),
        Some("额度读取超时") => (true,"limitsTimeout","额度接口响应超时"),
        Some("额度请求被拒绝") => (true,"limitsRejected","额度请求被拒绝，请检查 CLI 登录和版本"),
        Some("部分额度字段未刷新；保留上次数据") => (true,"limitsPartial","部分额度字段缺失，沿用上次读数"),
        Some(_) => (true,"limitsFailed","额度读取失败"),
        None if data.stale => (true,"limitsStale","额度未及时刷新"),
        None if data.limits.is_none()=> (false,"limitsPending","等待首次额度读数"),
        None => (false,"limitsReady","已获取 Codex 额度"),
    }
}

struct Module {
    codex_log: Option<CodexLog>,
    last_codex_report: Option<(String,Instant)>,
    quotas: quotas::Sources,
    local_count: Option<usize>,
    devices: DeviceSource,
    active_modules: Arc<Mutex<std::collections::BTreeSet<String>>>,
    host_font: host_font::Watcher,
    active: bool,
    wake: Arc<Condvar>,
    settings: Settings,
    broker: ActivityBroker,
    model: IslandModel,
    mock: MockProvider,
    codex: providers::codex::worker::ManagedCodex,
    program: programs::ProgramMonitor,
    timers: timers::Timers,
    hidden_until: Option<Instant>,
    overlay: OverlayChannel,
    /// Set while a preview is on screen, so a broker update does not stomp it.
    preview_active: bool,
    preview_until: Option<Instant>,
    /// Whether the island is currently suppressed, mirroring the overlay's
    /// decision so `getState` answers without a cross-thread round trip.
    suppressed: bool,
    /// The last foreground-fullscreen observation, so the tick thread can tell
    /// a real transition from a repeated observation of the same state.
    last_fullscreen: bool,
    /// Where this module instance persists its settings.
    ///
    /// Carried on the instance rather than recomputed from the environment at
    /// every call site so that tests can point one instance at a private
    /// directory. Reading a process-wide fallback here would make every test in
    /// the binary share a single `settings.json` and pass or fail depending on
    /// the order they happen to run in.
    settings_path: std::path::PathBuf,
    started: Instant,
}

impl Module {
    fn new(overlay: OverlayChannel) -> Self {
        Self::with_settings_path(overlay, paths::settings_path())
    }

    fn with_settings_path(overlay: OverlayChannel, settings_path: std::path::PathBuf) -> Self {
        let mut settings = Settings::load(&settings_path);
        let host_font = host_font::Watcher::new(&settings_path);
        settings.host_font = host_font.selection.clone();
        let mock = MockProvider::new();
        let wake = Arc::new(Condvar::new());
        let codex = providers::codex::worker::ManagedCodex::new(Arc::clone(&wake));
        diagnostics::information("module", "Qing Island loaded (inactive)");
        Self {
            local_count: None,
            codex_log: None,
            last_codex_report: None,
            quotas: Default::default(),
            devices: Box::new(Default::default),
            active_modules: Default::default(),
            host_font,
            active: false,
            wake,
            settings,
            broker: ActivityBroker::new(),
            model: IslandModel::new(),
            mock,
            codex,
            program: programs::ProgramMonitor::new(),
            timers: timers::Timers::default(),
            hidden_until: None,
            overlay,
            preview_active: false,
            preview_until: None,
            suppressed: false,
            last_fullscreen: false,
            settings_path,
            started: Instant::now(),
        }
    }

    fn provider_statuses(&self) -> Vec<ProviderStatus> {
        let mut codex = self.codex.status();
        if self.active && self.settings.enabled {
            if !self.program.state.running {
                codex = providers::disabled_status(
                    ProviderKind::Codex,
                    self.program
                        .state
                        .error
                        .as_deref()
                        .unwrap_or("等待 Codex 程序启动"),
                );
            } else if codex.health == providers::ProviderHealth::Disabled {
                codex.health = providers::ProviderHealth::Disconnected;
                codex.detail = Some("connecting".into());
            }
        }
        vec![self.mock.status(), codex]
    }

    fn set_active(&mut self, active: bool) {
        if self.active == active && !self.preview_active {
            return;
        }
        self.active = active;
        self.preview_active = false;
        self.preview_until = None;
        self.overlay.send(OverlayCommand::EndPreview);
        self.reconcile_providers();
        if !active {
            self.broker.clear(None);
        }
        self.sync_overlay(false);
        self.wake.notify_all();
        diagnostics::information(
            "module",
            if active {
                "module enabled"
            } else {
                "module disabled; resident process retained"
            },
        );
    }

    fn reconcile_providers(&mut self) {
        let running = self.active && self.settings.enabled;
        self.quotas.configure([running && self.settings.quota_claude,
            running && self.settings.quota_gemini, running && self.settings.quota_deepseek]);
        if !running || !self.settings.codex_satellite {
            self.local_count = None;
            self.overlay.send(OverlayCommand::Satellite(0,false));
        }
        if running {
            if self.mock.status().health == providers::ProviderHealth::Disabled {
                self.mock.start();
            }
        } else {
            self.mock.stop();
            self.broker.clear(None);
            self.timers.pause_all();
        }
        if running {
            self.program.update(false);
        } else {
            self.program.clear();
        }
        // Visibility and templates do not control the data source lifetime.
        self.codex
            .configure(running && self.program.state.running, 0);
        self.report_codex();
    }

    fn report_codex(&mut self) {
        let Some(write)=&self.codex_log else {return};
        let status=self.codex.status();
        let data=self.codex.account_snapshot();
        let enabled=self.active && self.settings.enabled;
        let (warning,code,detail)=codex_report(enabled, self.program.state.running,
            self.program.state.error.is_some(),status.health,&data);
        let mode=match data.connection_mode.as_deref() {
            Some("shared")=>"共享会话", Some("accountOnly")=>"仅账号", _=>"未连接"
        };
        let threads=if !self.settings.codex_satellite {"卫星岛关闭"}
            else if self.local_count.is_some() {"本地事件可读"}
            else if data.threads_stale {"线程缓存"}
            else if data.threads_updated_at_ms.is_some() {"会话可读"} else {"未取得线程状态"};
        let summary=format!("{}；通道={}；线程={}；额度显示={}；缓存={}",
            detail,mode,threads,self.settings.show_codex_data && (!self.settings.auto_scenes || self.settings.quota_codex),
            data.stale && data.limits.is_some());
        let signature=format!("{code}:{summary}");
        if self.last_codex_report.as_ref().is_some_and(|(last,time)|
            last==&signature && (!warning || time.elapsed()<Duration::from_secs(900))) {return}
        write(warning,code,&summary);
        self.last_codex_report=Some((signature,Instant::now()));
    }

    fn upsert(&mut self, activity: LiveActivity) -> bool {
        let state = activity.state;
        let mutation = self.broker.upsert(activity);
        // One line per accepted change. Rejections are logged by the broker
        // itself, which is where the validation lives.
        let changed = matches!(
            mutation,
            crate::broker::Mutation::Created | crate::broker::Mutation::Updated
        );
        if changed {
            diagnostics::information(
                "broker",
                &format!("{mutation:?} activity ({})", state.as_str()),
            );
        }
        changed
    }

    fn account_data(&self) -> Option<providers::codex::worker::AccountSnapshot> {
        (self.active && self.settings.enabled)
            .then(|| {
                let mut data = self.codex.account_snapshot();
                if let Some(count) = self.local_count {
                    data.working_threads = count;
                    data.thread_connection_mode = Some("localEvents".into());
                    data.threads_updated_at_ms = Some(activity::now_millis());
                    data.threads_stale = false;
                }
                data
            })
    }

    /// The tasks templates may refer to: the scripted preview while one is
    /// showing, otherwise the broker's ordered view.
    fn task_view(&self) -> (Option<LiveActivity>, Vec<LiveActivity>) {
        if self.preview_active {
            return (self.model.focus().cloned(), self.model.stack().to_vec());
        }
        let snapshot = self.broker.snapshot(VISIBLE_LIMIT);
        (snapshot.focus, snapshot.activities)
    }

    fn running_count(&self) -> Option<String> {
        self.active_modules.lock().ok().map(|ids| ids.len().to_string())
    }

    fn ambient_content(&self) -> Option<ambient::AmbientContent> {
        let (focus, stack) = self.task_view();
        let mut layout;
        let settings = if self.settings.auto_scenes && !self.preview_active {
            layout = self.settings.clone();
            layout.icon_text.clear();
            layout.right_text.clear();
            layout.custom_text = "{icon.clock} **{time}**{space}".into();
            layout.peek_text = "{date}  周{weekday}".into();
            layout.expanded_text = "**{date}**{space}周{weekday}".into();
            let mut cards = String::new();
            for (name, enabled) in [
                ("codex", layout.quota_codex && layout.show_codex_data),
                ("claude", layout.quota_claude),
                ("gemini", layout.quota_gemini),
                ("deepseek", layout.quota_deepseek),
            ] {
                if enabled {
                    layout.custom_text.push_str(&format!("{{ring.{name}.remaining}}"));
                    cards.push_str(&format!("{{card.{name}.remaining}}"));
                }
            }
            if !cards.is_empty() { layout.expanded_text.push_str(&format!("\n{cards}")); }
            if layout.scene_devices {
                layout.custom_text.push_str("{ring.devices.battery|hideEmpty}");
                layout.peek_text.push_str("{space}在线 {devices.online}");
                layout.expanded_text.push_str("\n{devices.list}");
            }
            if layout.quota_codex && layout.show_codex_data {
                layout.expanded_text.push_str("\n{codex.state|}{space}{codex.reset|}");
            }
            &layout
        } else { &self.settings };
        ambient::content_with_runtime(
            settings,
            ambient::local_time(),
            self.account_data().as_ref(),
            Some(&self.timers.snapshot(self.settings.countdown_seconds)),
            Some(&ambient::Tasks {
                devices: {
                    let mut data = if self.settings.auto_scenes && !self.settings.scene_devices {DeviceValues::new()} else {(self.devices)()};
                    data.extend(self.quotas.values.clone());
                    data
                },
                running_modules: self.running_count(),
                focus: focus.as_ref(),
                stack: &stack,
                total: stack.len(),
            }),
        )
    }

    /// Push current truth to the overlay thread.
    ///
    /// The main thread keeps its own copy of the island model so that
    /// `getState` answers with the same state the overlay was told to draw.
    /// Reading the overlay thread's model instead would mean a round trip to a
    /// thread that may be wedged, so the copy is authoritative for reporting and
    /// the overlay thread owns the copy that drives pixels.
    fn sync_overlay(&mut self, fullscreen: bool) {
        self.last_fullscreen = fullscreen;
        let ambient = if (self.active && self.settings.enabled) || self.preview_active {
            self.ambient_content()
        } else {
            None
        };
        self.model.set_ambient(ambient.clone());
        if self.preview_active {
            if let Some(focus) = self.model.focus().cloned() {
                self.overlay.send(OverlayCommand::Preview {
                    settings: self.settings.clone(),
                    focus,
                    stack: self.model.stack().to_vec(),
                    ambient,
                });
            }
            return;
        }
        let snapshot = self.broker.snapshot(VISIBLE_LIMIT);
        self.suppressed = !self.active
            || !self.settings.enabled
            || self.hidden_until.is_some_and(|at| Instant::now() < at)
            || !fullscreen::allows(
                self.settings.fullscreen_policy,
                fullscreen,
                snapshot.focus.as_ref(),
            );
        self.model.set_suppressed(self.suppressed);
        self.model.set_content(
            snapshot.focus.clone(),
            snapshot.activities.clone(),
            snapshot.overflow,
            None,
        );
        self.overlay.send(OverlayCommand::Sync {
            settings: self.settings.clone(),
            focus: snapshot.focus,
            stack: snapshot.activities,
            overflow: snapshot.overflow,
            ambient,
            temporarily_hidden: self.hidden_until.is_some_and(|at| Instant::now() < at),
            fullscreen,
        });
    }

    /// One provider pass plus broker maintenance.
    ///
    /// Returns whether anything visible changed, so the caller can decide
    /// whether the overlay needs telling.
    fn tick(&mut self, now: u64) -> bool {
        self.quotas.poll();
        let mut changed = self.refresh_host_font();
        if !self.active || !self.settings.enabled {
            return changed;
        }
        changed |= self.program.update(false);
        if self.hidden_until.is_some_and(|at| Instant::now() >= at) {
            self.hidden_until = None;
            changed = true;
        }
        if self.timers.tick(self.settings.countdown_seconds) {
            diagnostics::information("timer", "countdown finished");
            changed = true;
        }
        if changed {
            self.codex.configure(self.program.state.running, 0);
        }

        // Each provider is polled exactly once per tick. Polling twice would
        // advance the mock's progress twice as fast and, worse, would make the
        // Codex provider's own interval accounting depend on call order.
        let mock_activities = self.mock.poll();
        for activity in mock_activities {
            changed |= self.upsert(activity);
        }

        let mut codex_activities = self.codex.poll();
        self.report_codex();
        if !self.settings.show_codex_data {
            codex_activities.clear();
        }
        let codex_connected = self.codex.is_connected();
        let live_ids: Vec<String> = codex_activities
            .iter()
            .map(|activity| activity.id.clone())
            .collect();
        for activity in codex_activities {
            changed |= self.upsert(activity);
        }

        // A thread Codex stopped reporting is gone, not frozen. Without this a
        // finished thread would sit on the island forever.
        {
            let stale: Vec<String> = self
                .broker
                .activities()
                .into_iter()
                .filter(|activity| {
                    activity.provider == ProviderKind::Codex
                        && (!codex_connected || !live_ids.contains(&activity.id))
                })
                .map(|activity| activity.id)
                .collect();
            for id in stale {
                self.broker.remove(&id);
                changed = true;
            }
        }

        if self.broker.expire(now) > 0 {
            changed = true;
        }
        // Resolve templates after every provider and expiry change of this
        // tick, so task placeholders never lag one tick behind the broker.
        let ambient = self.ambient_content();
        if self.model.ambient() != ambient.as_ref() {
            self.model.set_ambient(ambient);
            changed = true;
        }
        changed
    }

    /// How long the tick thread may sleep before re-checking.
    ///
    /// Derived from the broker's own expiry schedule rather than a fixed
    /// interval, so a module holding a `Success` wakes exactly when it lapses
    /// and an idle one sleeps the full cap.
    fn tick_sleep(&self, now: u64) -> Duration {
        let clock = self.settings.auto_scenes || self.settings.show_clock
            || [
                &self.settings.icon_text,
                &self.settings.right_text,
                &self.settings.custom_text,
                &self.settings.peek_text,
                &self.settings.expanded_text,
            ]
            .into_iter()
            .any(|text| text_template::uses(text, "time"));
        // Phase-lock to wall-clock seconds; a wake for a provider or settings
        // change must not postpone the next clock update by a whole second.
        let cap_duration = if clock && self.settings.show_seconds {
            Duration::from_millis(1000 - now % 1000)
        } else if clock || self.timers.running()
            || self.hidden_until.is_some()
            || self.program.state.running
            || self.preview_active
            || self.settings.fullscreen_policy != settings::FullscreenPolicy::Always
        {
            MAX_TICK_SLEEP
        } else {
            self.program
                .until_probe()
                .max(Duration::from_millis(16))
                .min(MAX_TICK_SLEEP)
        };
        let cap = cap_duration.as_millis() as u64;
        match self.broker.next_expiry() {
            Some(at) => Duration::from_millis(at.saturating_sub(now).min(cap)),
            None => cap_duration,
        }
    }

    /// Whether the last sync was made while a fullscreen app was foreground.
    ///
    /// Tracked as its own field rather than derived from `suppressed`:
    /// suppression is the *policy* outcome and depends on whether anything
    /// important is showing, so a change of foreground app can be invisible to
    /// a comparison based on it alone.
    fn observed_fullscreen(&self) -> bool {
        self.last_fullscreen
    }
}

// ---------------------------------------------------------------------------
// Overlay thread
// ---------------------------------------------------------------------------

/// Own the island window for the lifetime of the module.
///
/// The window is created lazily — only once there is something to show — and
/// destroyed again when the island goes dormant, so an idle module holds no
/// topmost window at all.
fn run_overlay_thread(
    receiver: mpsc::Receiver<OverlayCommand>,
    failure: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
    thread_id: Arc<AtomicU32>,
    report: Arc<Mutex<Value>>,
) {
    #[cfg(not(windows))]
    {
        let _ = (receiver, failure, stop, thread_id, report);
    }

    #[cfg(windows)]
    {
        run_overlay_thread_windows(receiver, failure, stop, thread_id, report);
    }
}

#[cfg(windows)]
fn run_overlay_thread_windows(
    receiver: mpsc::Receiver<OverlayCommand>,
    failure: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
    thread_id: Arc<AtomicU32>,
    report: Arc<Mutex<Value>>,
) {
    let ole = file_drop::Apartment::new();
    let mut state = OverlayState::default();
    let mut tray = OverlayState::default();
    let tray_failure = Arc::new(Mutex::new(None));
    let mut music_island = OverlayState::default();
    let music_failure = Arc::new(Mutex::new(None));
    let mut open_devices = None;
    let mut satellite = crate::renderer::Satellite::default();
    let mut next_rim = Instant::now();
    let mut next_music = Instant::now();
    let mut hidden_by_key = false;
    let mut media_fade: Option<(Instant,bool)> = None;
    let mut sampler = None;
    const RIM_STEP: Duration = Duration::from_millis(33);
    crate::win32::prepare_thread(&thread_id);

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }

        crate::win32::pump_messages();
        let mut dirty = false;
        while let Ok(command) = receiver.try_recv() {
            dirty = true;
            match command {
                OverlayCommand::Satellite(count, done) => satellite.change(count,done),
                OverlayCommand::OpenDevices(action) => open_devices = Some(action),
                OverlayCommand::Shutdown => {
                    state.release_window();
                    return;
                }
                OverlayCommand::Sync {
                    settings,
                    focus,
                    stack,
                    overflow,
                    ambient,
                    temporarily_hidden,
                    fullscreen,
                } => {
                    state.settings = settings;
                    if state.preview.is_none() {
                        let allowed = state.settings.enabled
                            && !temporarily_hidden
                            && fullscreen::allows(
                                state.settings.fullscreen_policy,
                                fullscreen,
                                focus.as_ref(),
                            );
                        state.model.set_suppressed(!allowed);
                        state.model.set_ambient(ambient);
                        // The main thread already applied the same content to its
                        // own reporting model; this copy drives the window.
                        state.model.set_content(focus, stack, overflow, None);
                    }
                }
                OverlayCommand::Preview {
                    settings,
                    focus,
                    stack,
                    ambient,
                } => {
                    state.settings = settings;
                    state.preview = Some((focus.clone(), stack.clone()));
                    state.model.set_suppressed(false);
                    state.model.set_ambient(ambient);
                    state.model.set_content(Some(focus), stack, 0, None);
                }
                OverlayCommand::EndPreview => {
                    state.preview = None;
                    state.model.set_suppressed(true);
                    state.model.set_ambient(None);
                    state.model.set_content(None, Vec::new(), 0, None);
                }
            }
        }
        let metrics = state.settings.auto_scenes && state.settings.system_scene
            && state.model.state() == IslandState::Expanded && state.preview.is_none();
        if metrics {
            if sampler.is_none() { sampler = performance::Sampler::start(); }
            if let Some(data) = sampler.as_ref().and_then(|s| s.data.try_recv().ok()) {
                dirty |= state.model.stats != data;
                state.model.stats = data;
            }
        } else if sampler.take().is_some() {
            state.model.stats = Default::default();
        }
        let modes = (state.settings.music_scene, state.settings.video_scene);
        if music_island.player.as_ref().is_some_and(|p| p.modes != modes) {
            music_island.player = None;
            next_music = Instant::now();
        }
        let music_enabled = state.settings.enabled && (modes.0 || modes.1)
            && state.preview.is_none() && state.model.state()!=IslandState::Dormant;
        let mut media_dirty = dirty;
        if dirty { music_island.settings = state.settings.clone(); }
        if !music_enabled {
            media_fade=None;
            music_island.renderer.media_alpha=None;
            music_island.player = None;
            if music_island.model.music.take().is_some() {
                music_island.model.set_hovered(false);
                music_island.model.set_ambient(None);
                media_dirty = true;
            }
        } else if Instant::now() >= next_music {
            if music_island.player.is_none() { music_island.player = music::Player::start(modes); }
            let track = music_island.player.as_ref().and_then(music::Player::snapshot);
            let previous=&music_island.model.music;
            if previous != &track && track.is_none() && !state.settings.reduced_motion {
                if !matches!(media_fade,Some((_,false))) {
                    media_fade=Some((Instant::now(),false));
                }
            } else if previous != &track || track.is_some() && matches!(media_fade,Some((_,false))) {
                let changed=previous.as_ref().map(music::Track::identity)!=track.as_ref().map(music::Track::identity);
                if track.is_none() {
                    music_island.model.set_hovered(false);
                    media_fade=None;
                } else if changed || matches!(media_fade,Some((_,false))) {
                    media_fade=(!state.settings.reduced_motion).then(|| (Instant::now(),true));
                }
                music_island.model.music = track;
                music_island.model.set_ambient(None);
                media_dirty = true;
            }
            next_music = Instant::now() + Duration::from_millis(if music_island.model.music.is_some() { 60 } else { 250 });
        }
        if let Some((start,entering))=media_fade {
            let alpha=if state.settings.reduced_motion {if entering {255} else {0}} else {music::fade(start,entering,Instant::now())};
            music_island.renderer.media_alpha=Some(alpha);
            media_dirty=true;
            if entering && alpha==255 || !entering && alpha==0 {
                media_fade=None;
                music_island.renderer.media_alpha=None;
                if !entering {
                    music_island.model.set_hovered(false);
                    music_island.model.music=None;
                    music_island.model.set_ambient(None);
                }
            }
        }
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        let held = state.settings.smart_avoid && avoid::Avoidance::held(&state.settings.avoid_keys,
            |key| unsafe { GetAsyncKeyState(key) < 0 });
        let face=file_drop::tick(state.window.as_ref().is_some_and(|w|w.is_visible()) && overlay::should_create_window(state.model.state()) && !state.settings.click_through,state.settings.reduced_motion);
        let (devices, face) = match face {
            Some(f @ file_drop::Face::Devices(..)) => (Some(f), None),
            other => (None, other),
        };
        let dragging = devices.is_some();
        if dragging && tray.tray_anchor.is_none() {
            state.model.set_hovered(false);
            dirty = true;
        }
        if state.renderer.transfer!=face {
            state.renderer.transfer=face;
            dirty=true;
        }
        let hide = !dragging && held && state.settings.hide_while_held;
        if hide != hidden_by_key {
            hidden_by_key = hide;
            dirty = true;
            media_dirty = true;
            for island in [&mut state, &mut music_island] {
                island.renderer.invalidate_capture();
                if hide {
                    if let Some(window) = &island.window { window.set_visible(false); }
                }
            }
        }
        let ctrl = held && !hide;
        let near = state.settings.smart_avoid && crate::win32::IslandWindow::cursor_position().is_some_and(|point| {
            let pad = (state.settings.avoid_distance as f64 * state.monitor.as_ref().map_or(1.0, |m|m.scale)).round() as i32;
            avoid::Avoidance::near(state.original, point, pad)
                || avoid::Avoidance::near(satellite.original, point, pad)
                || avoid::Avoidance::near(music_island.original, point, pad)
        });
        let expanded = state.model.state()==IslandState::Expanded || music_island.model.state()==IslandState::Expanded;
        let bypass = dragging || expanded || state.settings.hide_while_held;
        dirty |= state.avoid.tick(Instant::now(), near, ctrl, bypass, &state.settings);
        media_dirty |= music_island.avoid.tick(Instant::now(), near, ctrl, bypass, &state.settings);
        if let Some(window)=&music_island.window { window.take_device_click(); }
        media_dirty |= music_island.poll_pointer() || music_island.pointer_moved();
        if !state.avoid.through && state.window.as_ref().is_some_and(|w| w.take_device_click()) {
            if let Some(action) = &open_devices { action(); }
        }
        if !dragging {dirty |= state.poll_pointer();}
        dirty |= state.pointer_moved();
        let layout_changed = state
            .window
            .as_ref()
            .is_some_and(|w| w.take_layout_change());
        dirty |= layout_changed;
        if layout_changed {
            state.renderer.invalidate_capture();
        }
        let glass_active = state.window.as_ref().is_some_and(|w| {
            w.is_visible() && (w.material().samples_backdrop() || state.renderer.pending_retry())
        });
        let flowing = state.settings.flow_border && !state.settings.reduced_motion
            && state.window.as_ref().is_some_and(|w| w.is_visible());
        let rim_due = flowing && Instant::now() >= next_rim;
        if rim_due { next_rim = Instant::now() + RIM_STEP; }
        let beat = music_island.model.music.as_ref().is_some_and(|t|t.playing && (!t.video || t.duration>0.))
            && !state.settings.reduced_motion && !state.avoid.active;
        if beat && music_island.renderer.music_step != music::step() {
            music_island.renderer.music_step = music::step();
            media_dirty = true;
        }
        music_island.renderer.media_elapsed = music_island.model.music.as_ref()
            .filter(|track| track.playing).map_or(0., |track| track.sampled.elapsed().as_secs_f64().min(2.));
        if !hide && (dirty
            || state.transition.as_ref().is_some_and(|t| t.is_active())
            || glass_active && state.renderer.until_refresh().is_zero())
        {
            state.drive(&failure);
        } else if rim_due {
            // No layout, glyph composition or desktop capture is needed for a halo tick.
            if let (Some(window), Some(monitor)) = (&state.window, &state.monitor) {
                state.renderer.update_halo(window, state.anchor_bounds,
                    monitor.scale * state.settings.scale, &state.settings);
            }
        }
        if let Some(window)=state.window.as_ref(){
            ole.register(window);
        }
        // Only the device picker owns a second drop surface. Progress stays on the main island.
        if let Some(monitor) = state.monitor.filter(|_| dragging && !state.anchor_bounds.is_empty()
            && state.window.as_ref().is_some_and(|w| w.is_visible())) {
            let anchor = Some((state.anchor_bounds, monitor));
            if tray.tray_anchor != anchor || tray.renderer.transfer != devices
                || tray.settings != state.settings || tray.transition.as_ref().is_some_and(|t| t.is_active())
                || tray.window.as_ref().is_some_and(|w|
                    (w.material().samples_backdrop() || tray.renderer.pending_retry())
                        && tray.renderer.until_refresh().is_zero()) {
                tray.tray_anchor = anchor;
                tray.settings = state.settings.clone();
                tray.renderer.transfer = devices;
                tray.drive(&tray_failure);
                if let Some(window) = tray.window.as_ref() {
                    ole.register(window);
                    file_drop::layout(tray.anchor_bounds, monitor.scale * state.settings.scale);
                }
            } else if rim_due {
                if let Some(window) = tray.window.as_ref() {
                    tray.renderer.update_halo(window, tray.anchor_bounds, monitor.scale * tray.settings.scale, &tray.settings);
                }
            }
        } else if tray.tray_anchor.is_some() {
            file_drop::layout(Default::default(), 1.);
            tray = OverlayState::default();
        }
        let satellite_delay = satellite.draw(&state.renderer,state.window.as_deref(),state.monitor.as_ref(),state.original,&state.settings);
        let dock = Some((state.original, satellite.original));
        if let Some(t)=&music_island.model.music { music_island.settings.brand=Some(t.tint); }
        media_dirty |= dock != music_island.dock;
        music_island.dock = dock;
        if !hide && (music_island.model.music.is_some() || !music_island.original.is_empty()) {
            if media_dirty || music_island.transition.as_ref().is_some_and(|t| t.is_active())
                || glass_active && music_island.renderer.until_refresh().is_zero() {
                music_island.drive_with_parent(&music_failure,Some(&state.renderer));
            } else if rim_due {
                if let (Some(w),Some(m))=(&music_island.window,&music_island.monitor){
                    music_island.renderer.update_halo(w,music_island.anchor_bounds,m.scale*music_island.settings.scale,&music_island.settings);
                }
            }
        }
        *report.lock().unwrap_or_else(|p| p.into_inner()) = json!({
            "state":state.model.state().as_str(), "visible": state.window.as_ref().is_some_and(|w| w.is_visible()),
            "hwnd":state.window.as_ref().map(|w| w.handle() as usize).unwrap_or(0),
            "bounds":{"x":state.anchor_bounds.x,"y":state.anchor_bounds.y,"width":state.anchor_bounds.width,"height":state.anchor_bounds.height},
            "renderCount":state.render_count,
            "haloStep":state.renderer.halo_step(),
            "reducedMotion":state.settings.reduced_motion,
            "material":state.window.as_ref().map(|w|w.material().as_str()),
            "materialFallback":state.window.as_ref().and_then(|w|w.material_fallback()),
            "clickThrough":state.window.as_ref().is_some_and(|w|w.click_through()),
            "glassSamples":state.renderer.samples,"glassSampleMicros":state.renderer.sample_micros,
            "renderBackend":state.renderer.backend(),
        });
        #[cfg(test)]
        {
            let mut v=report.lock().unwrap_or_else(|p|p.into_inner());
            v["musicVisible"]=json!(music_island.window.as_ref().is_some_and(|w|w.is_visible()));
            v["musicReady"]=json!(music_island.model.music.is_some());
            v["aiVisible"]=json!(!satellite.original.is_empty());
        }
        let animating = media_fade.is_some() || state.transition.as_ref().is_some_and(|t| t.is_active())
            || music_island.transition.as_ref().is_some_and(|t| t.is_active());
        // Animation frames are paced by the display itself: wait for the
        // compositor's next frame, then draw again at once. Only if that is
        // unavailable fall back to a ~60 Hz timer.
        let paced = !hide && animating && crate::win32::wait_for_vblank();
        let delay = if paced {
            Some(Duration::ZERO)
        } else if animating {
            Some(Duration::from_millis(16))
        } else {
            let refresh = glass_active.then(|| state.renderer.until_refresh());
            if state.settings.flow_border && !state.settings.reduced_motion
                && state.window.as_ref().is_some_and(|w| w.is_visible()) {
                let rim = next_rim.saturating_duration_since(Instant::now());
                Some(refresh.map_or(rim, |r| r.min(rim)))
            } else {
                state.window.as_ref().filter(|w| w.is_visible() &&
                    (w.material().samples_backdrop() || state.renderer.pending_retry()))
                    .map(|_| state.renderer.until_refresh())
            }
        };
        let proximity = (state.settings.smart_avoid && (hide || !state.original.is_empty())).then_some(Duration::from_millis(16));
        let media_delay = music_enabled.then(||next_music.saturating_duration_since(Instant::now()));
        let drop_delay=state.window.as_ref().filter(|w|w.is_visible()).map(|_|Duration::from_millis(if dragging {16} else if state.renderer.transfer.is_some(){25}else{75}));
        crate::win32::wait_messages(delay.into_iter().chain(drop_delay).chain(satellite_delay).chain(proximity).chain(media_delay).chain(metrics.then_some(Duration::from_millis(250))).chain(beat.then_some(Duration::from_millis(42))).min());
    }

    // Dropping the window on this thread is required: the HWND belongs here.
    state.release_window();
    diagnostics::information("overlay", "overlay thread stopped");
}

/// The overlay thread's owned state.
///
/// Grouped into a struct because the alternative — a dozen locals threaded
/// through free functions — made every signature unreadable and every field
/// impossible to find.
#[cfg(windows)]
#[derive(Default)]
struct OverlayState {
    tray_anchor: Option<(crate::overlay::Bounds, crate::display::MonitorMetrics)>,
    dock: Option<(crate::overlay::Bounds,crate::overlay::Bounds)>,
    player: Option<music::Player>,
    model: IslandModel,
    settings: Settings,
    window: Option<Box<crate::win32::IslandWindow>>,
    current: Option<IslandState>,
    avoid: avoid::Avoidance,
    original: crate::overlay::Bounds,
    anchor_bounds: crate::overlay::Bounds,
    monitor: Option<crate::display::MonitorMetrics>,
    transition: Option<crate::overlay::Transition>,
    target_bounds: crate::overlay::Bounds,
    last_frame: Option<Instant>,
    render_count: u64,
    /// A preview outranks broker content until it is dismissed.
    preview: Option<(LiveActivity, Vec<LiveActivity>)>,
    renderer: crate::renderer::Renderer,
}

#[cfg(windows)]
impl OverlayState {
    /// The monitor to place the island on, resolved fresh each time so a
    /// dock/undock is picked up without restarting the module.
    fn resolve_monitor(&self) -> crate::display::MonitorMetrics {
        use crate::settings::MonitorStrategy;
        let point = match self.settings.monitor_strategy {
            MonitorStrategy::Primary => {
                return crate::win32::primary_monitor().unwrap_or_else(crate::display::fallback)
            }
            // The cursor's monitor, falling back to the primary when the query
            // fails (a locked workstation returns nothing).
            MonitorStrategy::Active => crate::win32::IslandWindow::cursor_position(),
        };
        point
            .and_then(|(x, y)| crate::win32::monitor_for_point(x, y))
            .unwrap_or_else(crate::display::fallback)
    }

    fn release_window(&mut self) {
        self.renderer.clear();
        self.window = None;
        self.current = None;
        self.transition = None;
    }

    /// Create, place, show or hide the window to match the model.
    fn drive(&mut self, failure: &Arc<Mutex<Option<String>>>) {
        self.drive_with_parent(failure,None);
    }
    fn drive_with_parent(&mut self, failure: &Arc<Mutex<Option<String>>>, parent:Option<&crate::renderer::Renderer>) {
        let state = if self.tray_anchor.is_some() { IslandState::Compact } else { self.model.state() };
        if !crate::overlay::should_create_window(state) {
            self.renderer.clear();
            if let Some(active) = self.window.as_ref() {
                active.set_visible(false);
            }
            // Reuse at most one hidden HWND. The message wait has no timer in
            // this state, and the resource is destroyed on module shutdown.
            self.transition = None;
            self.original = Default::default();
            self.anchor_bounds = Default::default();
            self.target_bounds = Default::default();
            return;
        }

        // A module that cannot draw must say so once, then stay quiet.
        if self
            .window
            .as_ref()
            .is_some_and(|w| w.requested_style() != self.settings.surface_style)
        {
            self.release_window();
        }
        if self.window.is_none() {
            match crate::win32::IslandWindow::create(self.settings.surface_style) {
                Ok(created) => {
                    if let Some(reason) = created.material_fallback() {
                        diagnostics::information("overlay/material", &reason);
                    }
                    self.window = Some(Box::new(created));
                    diagnostics::information("overlay", "island window created");
                    if let Ok(mut guard) = failure.lock() {
                        *guard = None;
                    }
                }
                Err(error) => {
                    diagnostics::error(
                        "overlay",
                        &format!("could not create the island window: {error}"),
                    );
                    if let Ok(mut guard) = failure.lock() {
                        *guard = Some(error);
                    }
                    return;
                }
            }
        }

        let monitor = self.tray_anchor.map_or_else(|| self.resolve_monitor(), |(_, m)| m);
        let mut bounds = geometry(&self.model, &monitor, &self.settings);
        if let Some(face)=&self.renderer.transfer {
            let (w,h)=face.size();
            bounds.width=monitor.to_physical(w*self.settings.scale).min(monitor.width as i32);
            bounds.height=monitor.to_physical(h*self.settings.scale);
            bounds=crate::overlay::position_bounds(bounds,&monitor,&self.settings,EDGE_MARGIN_LOGICAL);
        }
        if let Some((anchor, _)) = self.tray_anchor {
            bounds = file_drop::place(anchor, bounds, monitor, self.settings.scale);
        }
        if bounds != self.target_bounds {
            let from = if self.original.is_empty() {
                if self.tray_anchor.is_some() {
                    (bounds.width as f64, bounds.height as f64 * 0.36)
                } else if self.dock.is_some() && !self.settings.reduced_motion {
                    (bounds.width as f64 * 0.76, bounds.height as f64 * 0.86)
                } else { (bounds.width as f64 * 0.9, bounds.height as f64 * 0.9) }
            } else {
                (
                    self.original.width as f64,
                    self.original.height as f64,
                )
            };
            self.transition = Some(crate::overlay::Transition::begin_with(
                from,
                (bounds.width as f64, bounds.height as f64),
                crate::overlay::Motion::for_material(self.settings.surface_style),
            ));
            self.target_bounds = bounds;
            self.last_frame = Some(Instant::now());
        }
        let mut drawn = bounds;
        if let Some(transition) = &mut self.transition {
            let elapsed = self.last_frame.map(|at| at.elapsed()).unwrap_or_default();
            let (width, height) = if self.settings.reduced_motion { transition.settle() } else { transition.advance(elapsed) };
            drawn.width = width.round().max(1.0) as i32;
            drawn.height = height.round().max(1.0) as i32;
            drawn = crate::overlay::position_bounds(
                drawn,
                &monitor,
                &self.settings,
                EDGE_MARGIN_LOGICAL,
            );
        }
        if let Some((anchor, _)) = self.tray_anchor {
            drawn.x = bounds.x + (bounds.width - drawn.width) / 2;
            drawn.y = if bounds.y < anchor.y { bounds.y + bounds.height - drawn.height } else { bounds.y };
        }
        self.last_frame = Some(Instant::now());

        if let Some(active) = self.window.as_ref() {
            self.original = drawn;
            self.renderer.fold = self.avoid.progress();
            if let Some((anchor, badge)) = self.dock {
                drawn = music::dock(drawn,anchor,badge,&monitor,&self.settings);
                self.original = drawn;
            }
            drawn = avoid::fold(drawn, &monitor, &self.settings, self.renderer.fold, self.dock.is_some());
            if let Some((anchor,badge))=self.dock {
                let p=self.renderer.fold;
                let folded=avoid::fold(anchor,&monitor,&self.settings,1.,false);
                let gap=monitor.to_physical(9.*self.settings.scale);
                let side_left=badge.is_empty() || badge.x>=anchor.x;
                let dest=if side_left{folded.x-gap-drawn.width}else{folded.x+folded.width+gap};
                drawn.x=(drawn.x as f64+(dest-drawn.x) as f64*p).round() as i32;
                drawn.x=drawn.x.clamp(monitor.x,(monitor.x+monitor.width as i32-drawn.width).max(monitor.x));
            }
            let controls = if matches!(self.renderer.transfer,Some(file_drop::Face::Devices(..))) {
                vec![crate::overlay::Bounds{x:0,y:0,width:1024,height:512}]
            } else if self.avoid.through {
                Vec::new()
            } else {
                interactive_regions(state, drawn, monitor.scale * self.settings.scale)
            };
            active.set_click_through(self.avoid.through);
            if let Err(error) = active.apply(
                drawn,
                !self.avoid.through,
                monitor.scale * self.settings.scale,
            ) {
                diagnostics::warning("overlay", &format!("could not place the island: {error}"));
                *failure.lock().unwrap_or_else(|p| p.into_inner()) = Some(error);
                return;
            }
            active.set_controls(controls);
            if let Some(parent)=parent {
                self.renderer.follow_desktop(parent,active,drawn);
            }
            let progress = self
                .transition
                .as_ref()
                .map_or(1.0, crate::overlay::Transition::progress);
            // Liquid glass takes its light from the pointer and bulges towards
            // it, but only while the pointer is actually over the island.
            self.renderer.pointer = self.liquid_pointer(drawn);
            // While the shape changes, glass samples everything the island
            // will pass through (current and target, plus room for overshoot)
            // once, instead of capturing the desktop on every frame.
            let cover = if self.transition.as_ref().is_some_and(|t| t.is_active()) {
                let target = self.target_bounds;
                let left = drawn.x.min(target.x);
                let top = drawn.y.min(target.y);
                let right = (drawn.x + drawn.width).max(target.x + target.width);
                let bottom = (drawn.y + drawn.height).max(target.y + target.height);
                let slack_x = target.width / 6;
                let slack_y = target.height / 6;
                crate::overlay::Bounds {
                    x: left - slack_x,
                    y: top - slack_y,
                    width: right - left + slack_x * 2,
                    height: bottom - top + slack_y * 2,
                }
            } else {
                drawn
            };
            let painted = match crate::renderer::draw(
                &mut self.renderer,
                active,
                crate::renderer::Placement {
                    bounds: drawn,
                    cover,
                    scale: monitor.scale * self.settings.scale,
                },
                &self.model,
                &self.settings,
                progress,
            ) {
                Ok(painted) => painted,
                Err(error) => {
                    if let Ok(mut guard) = failure.lock() {
                        *guard = Some(error);
                    }
                    return;
                }
            };
            self.render_count += u64::from(painted);
            active.set_visible(true);
            self.renderer.update_halo(active, drawn, monitor.scale * self.settings.scale, &self.settings);
            *failure.lock().unwrap_or_else(|p| p.into_inner()) = None;
        }

        self.anchor_bounds = drawn;
        self.monitor = Some(monitor);
        self.current = Some(state);
    }

    /// The pointer in island-local pixels while it hovers liquid glass.
    fn liquid_pointer(&self, drawn: crate::overlay::Bounds) -> Option<(f64, f64)> {
        let window = self.window.as_ref()?;
        if self.settings.surface_style != settings::SurfaceStyle::Liquid
            || self.avoid.through
            || !window.hovered()
        {
            return None;
        }
        crate::win32::IslandWindow::cursor_position()
            .map(|(x, y)| ((x - drawn.x) as f64 + 0.5, (y - drawn.y) as f64 + 0.5))
    }

    /// Whether the pointer moved over liquid glass since the last frame; its
    /// light and bulge follow it, so that alone is worth a redraw.
    fn pointer_moved(&mut self) -> bool {
        let now = self.liquid_pointer(self.anchor_bounds);
        let moved = now != self.renderer.pointer;
        moved && (now.is_some() || self.renderer.pointer.is_some())
    }

    /// Consume flags set by native mouse messages, without a pointer timer.
    fn poll_pointer(&mut self) -> bool {
        if self.model.state() == IslandState::Dormant {
            return false;
        }
        let previous = self.model.state();
        if self.avoid.through {
            self.model.set_hovered(false);
            return self.model.state() != previous;
        }
        if let Some(window) = &self.window {
            if window.take_click() {
                if matches!(previous, IslandState::Peek | IslandState::Expanded) {
                    if let (Some(track),Some(player),Some(monitor)) = (
                        self.model.music.as_ref(),self.player.as_ref(),self.monitor.as_ref()
                    ) {
                        let (x,y) = window.click_position();
                        let b = self.anchor_bounds;
                        let s = monitor.scale*self.settings.scale;
                        let (w,x,y)=(b.width as f64/s,(x-b.x) as f64/s,(y-b.y) as f64/s);
                        if track.seekable {
                            if let Some(fraction)=music::seek_at(w,x,y){
                                if let Some(next) = player.control(track, music::Action::Seek(fraction)) {
                                    self.model.music = Some(next);
                                    return true;
                                }
                                return false;
                            }
                        }
                        if let Some(i) = track.button(w,x,y) {
                            if let Some(next) = player.control(track, music::Action::Button(i)) {
                                self.model.music = Some(next);
                                return true;
                            }
                            return false;
                        }
                    }
                }
                self.model.toggle_expanded();
            } else if self.settings.peek_on_hover || !window.hovered() {
                let over = window.hovered() || (self.settings.smart_avoid && self.settings.peek_on_hover && crate::win32::IslandWindow::cursor_position().is_some_and(|p|avoid::Avoidance::near(self.anchor_bounds,p,0)));
                self.model.set_hovered(over);
            }
        }
        self.model.state() != previous
    }
}

/// Where the island sits for a given state, settings and monitor.
///
/// Split out as a free function so the arithmetic can be read in one place and
/// tested without a window.
#[cfg(windows)]
fn geometry(
    model: &IslandModel,
    monitor: &crate::display::MonitorMetrics,
    settings: &Settings,
) -> crate::overlay::Bounds {
    crate::overlay::model_bounds(model, monitor, settings, EDGE_MARGIN_LOGICAL)
}

/// Which regions of the window accept the mouse.
///
/// Only the drawn pill is interactive. Everything else in the window — the
/// padding around the pill, the gap between stacked rows — is click-through, so
/// the island never behaves like an invisible slab across the screen.
#[cfg(windows)]
fn interactive_regions(
    state: IslandState,
    bounds: crate::overlay::Bounds,
    scale: f64,
) -> Vec<crate::overlay::Bounds> {
    if !state.is_interactive() {
        return Vec::new();
    }
    let scale = scale.max(0.1);
    vec![crate::overlay::Bounds {
        x: 0,
        y: 0,
        width: (bounds.width as f64 / scale).ceil() as i32,
        height: (bounds.height as f64 / scale).ceil() as i32,
    }]
}

fn current_fullscreen() -> bool {
    #[cfg(windows)]
    {
        crate::win32::foreground_is_fullscreen()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

// ---------------------------------------------------------------------------
// Tick thread
// ---------------------------------------------------------------------------

fn spawn_tick_thread(
    module: Arc<Mutex<Module>>,
    stop: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let wake = Arc::clone(&module.lock().unwrap_or_else(|p| p.into_inner()).wake);
        let mut guard = module.lock().unwrap_or_else(|p| p.into_inner());
        while !stop.load(Ordering::Relaxed) {
            if guard.preview_until.is_some_and(|at| Instant::now() >= at) {
                let _ = guard.invoke("dismissPreview", &json!({}));
            }
            let running = guard.active && guard.settings.enabled;
            // Active modules continue a low-frequency presence probe even if
            // the clock/data display are hidden; inactive modules have no timer.
            let work = running || guard.preview_active;
            if work {
                let fullscreen = current_fullscreen();
                let changed = guard.tick(activity::now_millis());
                if changed || fullscreen != guard.observed_fullscreen() {
                    guard.sync_overlay(fullscreen);
                }
            }
            if work || guard.preview_active {
                let sleep = guard
                    .tick_sleep(activity::now_millis())
                    .max(Duration::from_millis(16));
                guard = wake
                    .wait_timeout(guard, sleep)
                    .unwrap_or_else(|p| p.into_inner())
                    .0;
            } else {
                // Loaded/disabled and dormant/no-provider states have no timer.
                guard = wake.wait(guard).unwrap_or_else(|p| p.into_inner());
            }
        }
        diagnostics::information("module", "tick thread stopped");
    })
}

// ---------------------------------------------------------------------------
// Invoke dispatch
// ---------------------------------------------------------------------------

/// Built-in commands accepted by the island dispatcher.
const OPERATIONS: &[&str] = &[
    "getState",
    "setSettings",
    "previewSettings",
    "previewIsland",
    "dismissPreview",
    "emitMockActivity",
    "clearActivities",
    "readDiagnostics",
    "clearDiagnostics",
    "setCodexEnabled",
    "refreshProviders",
    "timerCommand",
    "hideTemporarily",
    "restoreIsland",
    "openGlassReference",
    "syncBorderTheme",
];

impl Module {
    fn invoke(&mut self, method: &str, payload: &Value) -> Result<Value, ModuleError> {
        match method {
            "syncBorderTheme" => {
                let color = payload["color"].as_u64().filter(|c| *c <= 0xffffff)
                    .ok_or_else(|| ModuleError::invalid("主题色无效"))? as u32;
                self.settings.brand = Some(color);
                self.settings.reduced_motion = payload["reduce"].as_bool().unwrap_or(false);
                self.sync_overlay(self.observed_fullscreen());
                Ok(Value::Null)
            }
            "openGlassReference" => {
                let source = payload
                    .get("source")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ModuleError::invalid("借鉴来源无效。"))?;
                #[cfg(windows)]
                crate::win32::open_glass_reference(source)
                    .map_err(|error| ModuleError::new("open_failed", error))?;
                #[cfg(not(windows))]
                return Err(ModuleError::new("unsupported", "仅支持 Windows。"));
                Ok(json!({"opened": true}))
            }
            "getState" => {
                if self.refresh_host_font() {
                    self.sync_overlay(self.last_fullscreen);
                }
                Ok(self.state_payload())
            }
            "setSettings" => self.set_settings(payload),
            "previewSettings" => self.preview_settings(payload),
            "timerCommand" => {
                let command: timers::Command = serde_json::from_value(payload.clone())
                    .map_err(|_| ModuleError::invalid("计时器操作无效。"))?;
                if matches!(command.action, timers::Action::Start)
                    && (!self.active || !self.settings.enabled)
                {
                    return Err(ModuleError::new("inactive", "请先启用灵动岛。"));
                }
                self.timers.tick(self.settings.countdown_seconds);
                self.timers.command(command);
                self.sync_overlay(self.last_fullscreen);
                self.wake.notify_all();
                Ok(self.state_payload())
            }
            "hideTemporarily" => {
                self.preview_active = false;
                self.preview_until = None;
                self.overlay.send(OverlayCommand::EndPreview);
                self.hidden_until = Some(Instant::now() + Duration::from_secs(30));
                self.sync_overlay(self.last_fullscreen);
                self.wake.notify_all();
                Ok(self.state_payload())
            }
            "restoreIsland" => {
                self.hidden_until = None;
                self.sync_overlay(self.last_fullscreen);
                self.wake.notify_all();
                Ok(self.state_payload())
            }
            "previewIsland" => self.preview_island(payload),
            "dismissPreview" => {
                self.preview_active = false;
                self.preview_until = None;
                self.overlay.send(OverlayCommand::EndPreview);
                // Dropping the preview must restore the reporting model to the
                // real stack, otherwise `getState` would keep describing the
                // preview after it was dismissed.
                let fullscreen = self.last_fullscreen;
                self.sync_overlay(fullscreen);
                Ok(self.state_payload())
            }
            "emitMockActivity" => self.emit_mock(payload),
            "clearActivities" => {
                self.mock.stop();
                if self.active && self.settings.enabled {
                    self.mock.start();
                }
                self.broker.clear(None);
                let fullscreen = self.last_fullscreen;
                self.sync_overlay(fullscreen);
                Ok(self.state_payload())
            }
            "readDiagnostics" => Ok(self.diagnostics_payload()),
            "clearDiagnostics" => {
                diagnostics::clear();
                Ok(self.diagnostics_payload())
            }
            "setCodexEnabled" => self.set_codex_enabled(payload),
            "refreshProviders" => {
                if self.active && self.settings.enabled {
                    self.program.update(true);
                    self.reconcile_providers();
                }
                self.codex.refresh();
                let fullscreen = self.last_fullscreen;
                self.tick(activity::now_millis());
                self.sync_overlay(fullscreen);
                Ok(self.state_payload())
            }
            _ => Err(ModuleError::unknown_method()),
        }
    }

    fn state_payload(&self) -> Value {
        let timers = self.timers.snapshot(self.settings.countdown_seconds);
        let mut template_values = text_template::values(
            &self.settings,
            ambient::local_time(),
            self.account_data().as_ref(),
            activity::now_millis(),
        );
        ambient::apply_timer_values(Some(&timers), &mut template_values);
        template_values.extend((self.devices)());
        template_values.extend(self.quotas.values.clone());
        template_values.insert("modules.running".into(), self.running_count());
        let (focus, stack) = self.task_view();
        text_template::apply_task_values(&mut template_values, focus.as_ref(), &stack, stack.len());
        let snapshot = self.broker.snapshot(VISIBLE_LIMIT);
        let native = self
            .overlay
            .report
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let visual_state = if self.model.state() == IslandState::Dormant {
            "dormant"
        } else {
            native["state"]
                .as_str()
                .filter(|state| *state != "dormant")
                .unwrap_or(self.model.state().as_str())
        };
        json!({
            "active": self.active,
            "settings": self.settings,
            "hostFont": self.settings.host_font,
            "island": {
                "state": visual_state,
                "suppressed": self.suppressed,
                "previewActive": self.preview_active,
                "focus": snapshot.focus,
                "stack": snapshot.activities,
                "overflow": snapshot.overflow,
                // Retired API 1 wire keys remain null for old clients.
                "account": null,
                "accountHeader": null,
                "ambient": self.model.ambient(),
            },
            "counts": {
                "activities": snapshot.activities.len(),
                "revision": snapshot.revision,
                "dropped": self.broker.dropped(),
            },
            "providers": self.provider_statuses(),
            "codexAccount": self.account_data().unwrap_or_default(),
            "codexProgram": self.program.state,
            "placeholders": text_template::PLACEHOLDERS.iter().map(|(key, label)| json!({"key":key,"label":label})).collect::<Vec<_>>(),
            "templateValues": template_values,
            "timers": timers,
            "hiddenSeconds": self.hidden_until.map(|at| at.saturating_duration_since(Instant::now()).as_millis().div_ceil(1000)).unwrap_or(0),
            "overlay": {
                // A round trip to the overlay thread would let a wedged overlay
                // hang `getState`. The failure slot is the only piece of overlay
                // state the settings page genuinely needs to see.
                "failure": self.overlay.failure(),
                "visible": native["visible"].as_bool().unwrap_or(false),
                "state": native["state"],
                "hwnd": native["hwnd"].as_u64().unwrap_or(0),
                "bounds": native["bounds"],
                "renderCount": native["renderCount"].as_u64().unwrap_or(0),
                "haloStep":native["haloStep"], "reducedMotion":native["reducedMotion"],
                "material":native["material"],
                "materialFallback":native["materialFallback"],
                "clickThrough":native["clickThrough"].as_bool().unwrap_or(false),
                "glassSamples":native["glassSamples"],"glassSampleMicros":native["glassSampleMicros"],
                "renderBackend":native["renderBackend"],
            },
            "uptimeSeconds": self.started.elapsed().as_secs(),
            "platform": if cfg!(windows) { "windows" } else { "unsupported" },
        })
    }

    fn refresh_host_font(&mut self) -> bool {
        if !self.host_font.refresh() {
            return false;
        }
        self.settings.host_font = self.host_font.selection.clone();
        self.wake.notify_all();
        true
    }

    fn diagnostics_payload(&self) -> Value {
        json!({
            "entries": diagnostics::entries(),
            "totalRecorded": diagnostics::total_recorded(),
            "providers": self.provider_statuses(),
        })
    }

    fn set_settings(&mut self, payload: &Value) -> Result<Value, ModuleError> {
        let patch: SettingsPatch = serde_json::from_value(payload.clone())
            .map_err(|error| ModuleError::invalid(format!("设置参数无效：{error}")))?;
        let mut next = self.settings.clone();
        next.apply(patch);
        let patch_duration_changed = next.countdown_seconds != self.settings.countdown_seconds;
        if let Err(error) = next.save(&self.settings_path) {
            diagnostics::warning("settings", &format!("could not persist settings: {error}"));
            return Err(ModuleError::new("persist_failed", error));
        }
        self.settings = next;
        if patch_duration_changed {
            self.timers.reset_countdown();
        }
        self.reconcile_providers();
        self.wake.notify_all();
        // Use the tracked observation rather than probing again: the tick thread
        // owns fullscreen detection, and a second probe here could disagree with
        // it mid-transition.
        let fullscreen = self.last_fullscreen;
        self.sync_overlay(fullscreen);
        Ok(self.state_payload())
    }

    /// Apply geometry or tint while a slider is held, without writing the
    /// settings file on every pointer move. The page commits the released
    /// value with `setSettings`, which persists the whole in-memory state.
    fn preview_settings(&mut self, payload: &Value) -> Result<Value, ModuleError> {
        let patch: settings::VisualPatch = serde_json::from_value(payload.clone())
            .map_err(|error| ModuleError::invalid(format!("预览参数无效：{error}")))?;
        self.settings.apply(patch.into());
        // Same bounds as a saved value, without writing the file.
        self.settings.normalize();
        let fullscreen = self.last_fullscreen;
        self.sync_overlay(fullscreen);
        Ok(json!({ "previewed": true }))
    }

    fn preview_island(&mut self, payload: &Value) -> Result<Value, ModuleError> {
        // The preview is rendered from the mock provider's scripted content so
        // that opening the settings page can never disturb a real task. The
        // preview island and the real overlay share a renderer but not a state:
        // this flag is what keeps a broker update from replacing it.
        let scenario = payload
            .get("scenario")
            .and_then(Value::as_str)
            .unwrap_or("working");
        let parsed = crate::providers::mock::MockScenario::parse(scenario)
            .ok_or_else(|| ModuleError::invalid("未知的预览场景。"))?;
        let mut preview = MockProvider::new();
        preview.start();
        preview.emit(parsed);
        let focus = preview
            .peek()
            .into_iter()
            .find(|activity| activity.details.get("scenario").map(String::as_str) == Some(scenario))
            .unwrap_or_else(|| {
                LiveActivity::running("preview", ProviderKind::Mock, "preview", "Preview")
                    .with_state(ActivityState::Running)
                    .with_subtitle("Working in the background")
            });
        self.preview_active = true;
        self.preview_until = Some(Instant::now() + Duration::from_secs(30));
        self.model.set_suppressed(false);
        self.suppressed = false;
        // Mirror the preview into the reporting model as well, so an active
        // preview is visible through `getState` without waking the overlay.
        // It goes in first: the templates' task placeholders read it.
        self.model
            .set_content(Some(focus.clone()), vec![focus.clone()], 0, None);
        self.model.set_ambient(self.ambient_content());
        self.overlay.send(OverlayCommand::Preview {
            settings: self.settings.clone(),
            focus: focus.clone(),
            stack: vec![focus],
            ambient: self.ambient_content(),
        });
        self.wake.notify_all();
        Ok(self.state_payload())
    }

    fn emit_mock(&mut self, payload: &Value) -> Result<Value, ModuleError> {
        let scenario = payload
            .get("scenario")
            .and_then(Value::as_str)
            .unwrap_or("working");
        if scenario != "all" && crate::providers::mock::MockScenario::parse(scenario).is_none() {
            return Err(ModuleError::invalid("未知的模拟场景。"));
        }
        if !self.active || !self.settings.enabled {
            return Err(ModuleError::new(
                "inactive",
                "请先启用模块和实时活动；预览无需启用。",
            ));
        }
        if scenario == "all" {
            for id in self.mock.emit_all() {
                diagnostics::information("module", &format!("scripted activity {id}"));
            }
        } else {
            let parsed = crate::providers::mock::MockScenario::parse(scenario)
                .ok_or_else(|| ModuleError::invalid(format!("未知的模拟场景：{scenario}")))?;
            self.mock.emit(parsed);
        }
        let fullscreen = self.last_fullscreen;
        self.tick(activity::now_millis());
        self.sync_overlay(fullscreen);
        self.wake.notify_all();
        Ok(self.state_payload())
    }

    fn set_codex_enabled(&mut self, payload: &Value) -> Result<Value, ModuleError> {
        let enabled = payload
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| ModuleError::invalid("enabled 必须是布尔值。"))?;
        // Kept for v1 callers: this operation now changes display only.
        self.set_settings(&json!({"showCodexData": enabled}))
    }
}

// ---------------------------------------------------------------------------
/// Owned by the host, never by a settings page.
pub struct Island {
    runtime: OverlayRuntime,
    module: Arc<Mutex<Module>>,
    stop: Arc<AtomicBool>,
    tick: Option<std::thread::JoinHandle<()>>,
    observer: Option<std::thread::JoinHandle<()>>,
}

impl Island {
    pub fn enabled(path: &std::path::Path) -> bool {
        Settings::load(path).enabled
    }

    pub fn start(path: std::path::PathBuf, active_modules: Arc<Mutex<std::collections::BTreeSet<String>>>, devices: DeviceSource, codex_log: CodexLog, open_devices: Box<dyn Fn() + Send>) -> Self {
        let runtime = OverlayRuntime::start();
        let mut state = Module::with_settings_path(runtime.channel.clone(), path);
        runtime.channel.send(OverlayCommand::OpenDevices(open_devices));
        state.devices = devices;
        state.codex_log = Some(codex_log);
        state.active_modules = active_modules;
        state.set_active(true);
        let module = Arc::new(Mutex::new(state));
        let stop = Arc::new(AtomicBool::new(false));
        let tick = Some(spawn_tick_thread(module.clone(), stop.clone()));
        let observer = {
            let module = module.clone();
            let stop = stop.clone();
            Some(std::thread::spawn(move || {
                let mut monitor = codex_turns::Monitor::default();
                while !stop.load(Ordering::Relaxed) {
                    let enabled = |m: &Module| m.active && m.settings.enabled && m.settings.codex_satellite && m.program.state.running;
                    let active = enabled(&module.lock().unwrap_or_else(|p|p.into_inner()));
                    let (count,done) = if active { monitor.poll() } else {
                        monitor = Default::default();
                        (None,false)
                    };
                    {
                        let mut m = module.lock().unwrap_or_else(|p|p.into_inner());
                        let current = count.filter(|_|enabled(&m));
                        if m.local_count != current {
                            m.local_count = current;
                            m.overlay.send(OverlayCommand::Satellite(current.unwrap_or(0), done && current.is_some()));
                            m.wake.notify_all();
                        }
                    }
                    std::thread::park_timeout(Duration::from_millis(if active {450} else {1500}));
                }
            }))
        };
        Self { runtime, module, stop, tick, observer }
    }

    pub fn invoke(&self, method: &str, payload: &Value) -> Result<Value, String> {
        self.module.lock().map_err(|_| "灵动岛状态不可用")?
            .invoke(method, payload).map_err(|error| error.message)
    }
}

impl Drop for Island {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.module.lock().unwrap_or_else(|e| e.into_inner()).wake.notify_all();
        if let Some(observer) = self.observer.take() { observer.thread().unpark(); let _ = observer.join(); }
        if let Some(tick) = self.tick.take() { let _ = tick.join(); }
        self.module.lock().unwrap_or_else(|e| e.into_inner()).set_active(false);
        self.runtime.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_quota_switches_are_independent() {
        let mut m=headless_module("quota-switches");
        m.settings.auto_scenes=true;
        m.settings.show_codex_data=true;
        m.devices=Box::new(|| [("devices.list".to_string(),Some("Phone".to_string()))].into());
        let names=|m:&Module|m.ambient_content().unwrap().rich.unwrap().compact.lines[0].right.iter()
            .filter_map(|r|if let rich_text::Run::Widget{data,..}=r {Some(data.name.clone())}else{None}).collect::<Vec<_>>();
        assert_eq!(names(&m),["codex","claude","gemini","deepseek"]);
        assert!(m.ambient_content().unwrap().expanded_text.unwrap().contains("Phone"));
        m.invoke("setSettings",&json!({"quotaClaude":false,"quotaCodex":false,"sceneDevices":false})).unwrap();
        assert_eq!(names(&m),["gemini","deepseek"]);
        assert!(!m.ambient_content().unwrap().expanded_text.unwrap().contains("Phone"));
        m.invoke("setSettings",&json!({"quotaGemini":false,"quotaDeepseek":false})).unwrap();
        assert!(names(&m).is_empty());
    }

    #[cfg(windows)]
    #[test]
    #[ignore="requires Windows desktop"]
    fn satellites_hide_on_fullscreen() {
        let mut runtime=OverlayRuntime::start();
        let mut m=Module::with_settings_path(runtime.channel.clone(),std::env::temp_dir().join("qing-satellite-test/unused.json"));
        m.settings=Settings{enabled:true,click_through:true,offset_y:180,fullscreen_policy:settings::FullscreenPolicy::Hide,..Default::default()};
        m.set_active(true);
        runtime.channel.send(OverlayCommand::Satellite(2,false));
        for hidden in [false,true,false]{
            m.sync_overlay(hidden);
            std::thread::sleep(Duration::from_millis(550));
            let v=runtime.channel.report.lock().unwrap().clone();
            assert_eq!(v["visible"],!hidden);
            assert_eq!(v["musicVisible"],!hidden && v["musicReady"]==true);
            assert_eq!(v["aiVisible"],!hidden);
        }
        runtime.shutdown();
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn native_tray_preserves_main_island() {
        let failure = Arc::new(Mutex::new(None));
        for style in [settings::SurfaceStyle::Translucent, settings::SurfaceStyle::Liquid] {
            let mut main = OverlayState::default();
            main.settings.enabled = true;
            main.settings.reduced_motion = true;
            main.settings.surface_style = style;
            main.model.set_ambient(Some(ambient::AmbientContent { text: "10:54:23".into(), ..Default::default() }));
            main.drive(&failure);
            let anchor = main.anchor_bounds;
            let mut tray = OverlayState::default();
            tray.settings = main.settings.clone();
            tray.tray_anchor = Some((anchor, main.monitor.unwrap()));
            tray.renderer.transfer = Some(file_drop::Face::Devices(vec![], 0, 0, None));
            tray.drive(&failure);
            assert!(failure.lock().unwrap().is_none());
            assert!(tray.window.as_ref().unwrap().is_visible());
            assert!(tray.render_count > 0);
            assert!(tray.anchor_bounds.y > anchor.y + anchor.height);
            assert!((2 * (tray.anchor_bounds.x - anchor.x) + tray.anchor_bounds.width - anchor.width).abs() <= 1);
            drop(tray);
            assert!(main.window.as_ref().unwrap().is_visible());
            assert_eq!(main.anchor_bounds, anchor);
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn native_smart_avoid_roundtrip() {
        let failure = Arc::new(Mutex::new(None));
        for material in [settings::SurfaceStyle::Translucent, settings::SurfaceStyle::Liquid] {
            let mut state = OverlayState::default();
            state.settings.enabled=true;
            state.settings.surface_style=material;
            state.settings.offset_y=150;
            state.model.set_ambient(Some(ambient::AmbientContent{text:"Test".into(), ..Default::default()}));
            let mut sat=crate::renderer::Satellite::default();
            sat.change(2,false);
            let now=Instant::now();
            for i in 0..=24 {
                let ctrl=i<=12;
                state.avoid.tick(now+Duration::from_millis(i*20),true,ctrl,false,&state.settings);
                state.drive(&failure);
                sat.draw(&state.renderer,state.window.as_deref(),state.monitor.as_ref(),state.original,&state.settings);
                assert_eq!(state.window.as_ref().unwrap().click_through(), ctrl);
                assert!(failure.lock().unwrap().is_none());
                if i==12 {
                    assert!(state.anchor_bounds.height < state.original.height/2);
                    assert!(state.anchor_bounds.width < state.original.width);
                    assert!(sat.original.width>0);
                }
            }
            assert_eq!(state.anchor_bounds,state.original);
            // Hold-to-hide keeps the HWND but hides its companion surfaces.
            state.window.as_ref().unwrap().set_visible(false);
            sat.draw(&state.renderer,state.window.as_deref(),state.monitor.as_ref(),state.original,&state.settings);
            assert!(!state.window.as_ref().unwrap().is_visible());
            assert!(sat.original.is_empty());
            state.drive(&failure);
            sat.draw(&state.renderer,state.window.as_deref(),state.monitor.as_ref(),state.original,&state.settings);
            assert!(state.window.as_ref().unwrap().is_visible());
            assert!(!sat.original.is_empty());
            state.release_window();
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn idle_clock_redraws_without_hover_or_halo() {
        let mut runtime = OverlayRuntime::start();
        let mut state = Module::with_settings_path(runtime.channel.clone(),
            std::env::temp_dir().join("qing-clock-test-unused/settings.json"));
        state.settings = Settings {
            enabled: true, anchor: settings::Anchor::TopLeft, offset_y: 150,
            click_through: true, surface_style: settings::SurfaceStyle::Translucent,
            show_seconds: true, custom_text: "{time}".into(), flow_border: false,
            fullscreen_policy: settings::FullscreenPolicy::Always,
            ..Default::default()
        };
        state.set_active(true);
        let module = Arc::new(Mutex::new(state));
        let stop = Arc::new(AtomicBool::new(false));
        let tick = spawn_tick_thread(module.clone(), stop.clone());
        std::thread::sleep(Duration::from_millis(900));
        let first = runtime.channel.report.lock().unwrap().clone();
        std::thread::sleep(Duration::from_millis(2300));
        let last = runtime.channel.report.lock().unwrap().clone();
        stop.store(true, Ordering::Relaxed);
        module.lock().unwrap().wake.notify_all();
        tick.join().unwrap();
        module.lock().unwrap().set_active(false);
        runtime.shutdown();
        eprintln!("clock: {first} -> {last}");
        assert_eq!(first["bounds"], last["bounds"]);
        assert_eq!(last["state"], "compact");
        assert!(last["renderCount"].as_u64().unwrap() >= first["renderCount"].as_u64().unwrap()+2);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn idle_border_ticks_without_content_updates() {
        let mut runtime = OverlayRuntime::start();
        runtime.channel.send(OverlayCommand::Sync {
            settings: Settings {
                enabled: true, anchor: settings::Anchor::TopLeft, offset_y: 150,
                click_through: true, surface_style: settings::SurfaceStyle::Translucent,
                ..Default::default()
            },
            focus: None, stack: vec![], overflow: 0,
            ambient: Some(ambient::AmbientContent { text: "Idle".into(), ..Default::default() }),
            temporarily_hidden: false, fullscreen: false,
        });
        std::thread::sleep(Duration::from_millis(650));
        let before = runtime.channel.report.lock().unwrap().clone();
        std::thread::sleep(Duration::from_millis(1100));
        let after = runtime.channel.report.lock().unwrap().clone();
        runtime.shutdown();
        eprintln!("idle: {before} -> {after}");
        assert_eq!(before["renderCount"], after["renderCount"]);
        assert!(after["haloStep"].as_u64().unwrap() > before["haloStep"].as_u64().unwrap()+15);
    }

    /// Exercise the actual wait/message loop without clock/provider commands.
    /// A direct call to renderer::draw cannot catch a capture timer that stops
    /// once the initial shape transition finishes.
    #[cfg(windows)]
    #[test]
    #[ignore = "requires an unlocked interactive Windows desktop"]
    fn visible_glass_keeps_sampling_and_presenting_without_settings_changes() {
        use windows_sys::Win32::{
            Foundation::HWND,
            Graphics::Gdi::{CreateSolidBrush, DeleteObject, FillRect, GdiFlush, GetDC, ReleaseDC},
            UI::WindowsAndMessaging::*,
        };
        struct BackdropWindow(HWND);
        impl Drop for BackdropWindow {
            fn drop(&mut self) {
                unsafe {
                    DestroyWindow(self.0);
                }
            }
        }
        struct Runtime(OverlayRuntime);
        impl Drop for Runtime {
            fn drop(&mut self) {
                self.0.shutdown();
            }
        }
        crate::win32::enable_dpi_awareness();
        let monitor = crate::win32::primary_monitor().unwrap();
        let runtime = Runtime(OverlayRuntime::start());
        for material in [
            settings::SurfaceStyle::Frosted,
            settings::SurfaceStyle::Liquid,
        ] {
            let settings = Settings {
                enabled: true,
                anchor: settings::Anchor::TopLeft,
                offset_x: 100,
                offset_y: 200,
                peek_on_hover: false,
                click_through: true,
                flow_border: false,
                surface_style: material,
                ..Default::default()
            };
            let ambient = ambient::AmbientContent {
                text: "Glass refresh check".into(),
                ..Default::default()
            };
            let mut model = IslandModel::new();
            model.set_ambient(Some(ambient.clone()));
            let bounds = geometry(&model, &monitor, &settings);
            unsafe {
                let background = BackdropWindow(CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                    "STATIC\0".encode_utf16().collect::<Vec<_>>().as_ptr(),
                    std::ptr::null(),
                    WS_POPUP,
                    bounds.x - 100,
                    bounds.y - 100,
                    bounds.width + 200,
                    bounds.height + 200,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                ));
                assert!(!background.0.is_null());
                assert_ne!(
                    SetLayeredWindowAttributes(background.0, 0, 255, LWA_ALPHA),
                    0
                );
                ShowWindow(background.0, SW_SHOWNOACTIVATE);
                let paint = |color| {
                    let dc = GetDC(background.0);
                    let brush = CreateSolidBrush(color);
                    FillRect(
                        dc,
                        &windows_sys::Win32::Foundation::RECT {
                            left: 0,
                            top: 0,
                            right: bounds.width + 200,
                            bottom: bounds.height + 200,
                        },
                        brush,
                    );
                    DeleteObject(brush);
                    ReleaseDC(background.0, dc);
                    GdiFlush();
                    crate::win32::wait_for_vblank();
                };
                paint(0x3030D0);
                runtime.0.channel.send(OverlayCommand::Sync {
                    settings: Settings { surface_style: settings::SurfaceStyle::Solid, ..settings.clone() },
                    focus: None, stack: vec![], overflow: 0, ambient: Some(ambient.clone()),
                    temporarily_hidden: false, fullscreen: false,
                });
                std::thread::sleep(Duration::from_millis(180));
                assert_eq!(runtime.0.channel.report.lock().unwrap()["material"], "solid");
                runtime.0.channel.send(OverlayCommand::Sync {
                    settings,
                    focus: None,
                    stack: Vec::new(),
                    overflow: 0,
                    ambient: Some(ambient),
                    temporarily_hidden: false,
                    fullscreen: false,
                });
                std::thread::sleep(Duration::from_millis(1200));
                let before = runtime.0.channel.report.lock().unwrap().clone();
                assert_eq!(before["material"], material.as_str(), "{before:?}");
                assert_eq!(before["visible"], true);
                std::thread::sleep(Duration::from_millis(800));
                let settled = runtime.0.channel.report.lock().unwrap().clone();
                assert_eq!(
                    settled["renderBackend"], "dxgi-d3d11-directcomposition",
                    "{settled:?}"
                );
                assert!(settled["renderCount"].as_u64().unwrap() > 0);
                paint(0x20D030);
                std::thread::sleep(Duration::from_millis(800));
                let changed = runtime.0.channel.report.lock().unwrap().clone();
                assert!(changed["renderCount"].as_u64().unwrap() > settled["renderCount"].as_u64().unwrap(),
                    "background changed without a new frame for {material:?}: before={settled:?}, after={changed:?}, failure={:?}",
                    runtime.0.channel.failure());
                eprintln!(
                    "{material:?} live loop: {} → {} samples; {} → {} frames",
                    settled["glassSamples"],
                    changed["glassSamples"],
                    settled["renderCount"],
                    changed["renderCount"]
                );
            }
        }
    }

    #[test]
    fn clock_and_custom_text_are_not_broker_tasks_and_stop_with_the_module() {
        let mut module = headless_module("ambient-residency");
        module
            .invoke(
                "setSettings",
                &json!({"rightText":"{time}","customText":"专注当下","fullscreenPolicy":"always"}),
            )
            .unwrap();
        let state = module.state_payload();
        assert_eq!(state["counts"]["activities"], 0);
        assert!(
            state["island"]["ambient"]["rich"]["compact"]["lines"][0]["right"][0]["text"]
                .as_str()
                .is_some()
        );
        assert_eq!(state["island"]["state"], "compact");
        module
            .invoke("emitMockActivity", &json!({"scenario":"waiting"}))
            .unwrap();
        assert_eq!(
            module.state_payload()["island"]["focus"]["state"],
            "waiting"
        );
        module.invoke("clearActivities", &json!({})).unwrap();
        assert_eq!(module.state_payload()["island"]["state"], "compact");
        module.set_active(false);
        assert_eq!(module.state_payload()["island"]["state"], "dormant");
        assert!(module.state_payload()["island"]["ambient"].is_null());
        module.set_active(true);
        assert_eq!(module.state_payload()["island"]["state"], "compact");
        module
            .invoke("setSettings", &json!({"rightText":"","customText":""}))
            .unwrap();
        assert_eq!(module.state_payload()["island"]["state"], "dormant");
    }

    #[test]
    fn settings_can_update_the_active_preview_without_ending_it() {
        let mut module = headless_module("ambient-preview-settings");
        module
            .invoke("previewIsland", &json!({"scenario":"working"}))
            .unwrap();
        module
            .invoke(
                "setSettings",
                &json!({"customText":"Keep focus","surfaceStyle":"frosted"}),
            )
            .unwrap();
        assert!(module.preview_active);
        assert_eq!(module.model.focus().unwrap().provider, ProviderKind::Mock);
        assert_eq!(module.model.ambient().unwrap().text, "Keep focus");
        assert_eq!(module.broker.activities().len(), 0);
    }

    /// A module with no overlay, pointed at its own private settings file.
    ///
    /// The state directory is never the shared process fallback: two tests that
    /// both call `setSettings` would otherwise write the same `settings.json`
    /// and make the suite order-dependent.
    fn headless_module(name: &str) -> Module {
        let dir = std::env::temp_dir().join(format!(
            "qing-liveactivity-test-{name}-{}",
            std::process::id()
        ));
        // Start from a clean slate: a leftover settings file from an earlier run
        // would silently change the defaults these tests assert on.
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let (sender, _receiver) = mpsc::channel();
        let mut module = Module::with_settings_path(
            OverlayChannel {
                sender,
                failure: Arc::new(Mutex::new(None)),
                thread_id: Arc::new(AtomicU32::new(0)),
                report: Arc::new(Mutex::new(Value::Null)),
            },
            dir.join("settings.json"),
        );
        module.settings.enabled = true;
        // The existing template contract is exercised in custom mode.
        module.settings.auto_scenes = false;
        module.settings.show_clock = false;
        module.settings.peek_text.clear();
        module.settings.expanded_text.clear();
        module.set_active(true);
        module
    }

    #[test]
    fn codex_report_redacts_and_distinguishes_missing_sources() {
        use providers::ProviderHealth::*;
        let mut account=providers::codex::worker::AccountSnapshot::default();
        assert_eq!(codex_report(true,false,false,Disabled,&account).1,"notRunning");
        assert_eq!(codex_report(true,true,false,Unavailable,&account).1,"cliMissing");
        account.error=Some("private account identifier".into());
        let result=codex_report(true,true,false,Connected,&account);
        assert_eq!(result.1,"limitsFailed");
        assert!(!result.2.contains("private"));
    }

    #[test]
    fn switching_scene_preserves_custom_layout() {
        let mut m = headless_module("scene-switch");
        m.settings.custom_text = "user layout".into();
        m.invoke("setSettings",&json!({"autoScenes":true,"ctrlToAvoid":true})).unwrap();
        let ambient = m.ambient_content().unwrap();
        assert!(ambient.text.contains(':'));
        assert!(!ambient.text.contains("user layout"));
        m.invoke("setSettings",&json!({"autoScenes":false})).unwrap();
        assert_eq!(m.ambient_content().unwrap().text, "user layout");
    }

    #[test]
    fn host_module_count_is_live_without_reopening_settings() {
        let mut m = headless_module("host-count");
        m.settings.custom_text = "{modules.running}".into();
        assert_eq!(m.state_payload()["templateValues"]["modules.running"], "0");
        m.active_modules.lock().unwrap().insert("test.activity".into());
        assert_eq!(m.state_payload()["templateValues"]["modules.running"], "1");
        assert_eq!(m.ambient_content().unwrap().label(), "1");
    }

    #[test]
    fn unknown_methods_are_reported_rather_than_silently_ignored() {
        let mut module = headless_module("unknown-methods");
        let error = module.invoke("launchTheMissiles", &json!({})).unwrap_err();
        assert_eq!(error.code, "unknown_method");
    }

    #[test]
    fn state_payload_always_reports_every_declared_provider() {
        let module = headless_module("provider-reporting");
        let state = module.state_payload();
        let providers = state["providers"].as_array().expect("providers array");
        let kinds: Vec<&str> = providers
            .iter()
            .filter_map(|entry| entry["kind"].as_str())
            .collect();
        assert!(kinds.contains(&"mock"));
        assert!(kinds.contains(&"codex"));
        assert_eq!(state["platform"], "windows");
    }

    #[test]
    fn quota_changes_update_a_taskless_island_without_waiting_for_the_clock() {
        let mut module = headless_module("quota-only-content");
        module.active = true;
        module.settings.enabled = true;
        module.settings.show_clock = false;
        module.settings.custom_text = "余量 {codex.remaining|未接入}".into();
        module.program.force_for_test(true);
        module.reconcile_providers();
        module.codex.set_limits_for_test(None);
        module.sync_overlay(false);
        assert!(!module.tick(activity::now_millis()));
        module
            .codex
            .set_limits_for_test(Some(providers::codex::protocol::RateLimits::parse(
                &json!({"usedPercent":25}),
            )));
        assert!(module.tick(activity::now_millis()));
        module.sync_overlay(false);
        assert_eq!(module.model.account(), None);
        assert_eq!(module.model.ambient().unwrap().text, "余量 75%");
        assert!(module.model.account_header().is_none());
        assert!(!module.tick(activity::now_millis()));
        module.codex.set_limits_for_test(None);
        assert!(module.tick(activity::now_millis()));
        module.sync_overlay(false);
        assert!(module.model.account().is_none());
        assert!(module.model.account_header().is_none());
        assert_eq!(module.model.ambient().unwrap().text, "余量 未接入");
    }

    #[cfg(windows)]
    #[test]
    fn resized_capsule_remains_clickable_at_the_actual_width_and_dpi() {
        let bounds = overlay::Bounds {
            x: 0,
            y: 0,
            width: 480,
            height: 84,
        };
        let controls = interactive_regions(IslandState::Compact, bounds, 1.5);
        assert_eq!(
            overlay::hit_test(IslandState::Compact, (460, 70), (480, 84), 1.5, &controls),
            overlay::Hit::Interactive
        );
        assert!(interactive_regions(IslandState::Dormant, bounds, 1.5).is_empty());
    }

    #[test]
    fn a_mock_activity_reaches_the_snapshot_without_a_window() {
        let mut module = headless_module("mock-snapshot-without-window");
        module
            .invoke("emitMockActivity", &json!({ "scenario": "waiting" }))
            .expect("emit");
        let state = module.state_payload();
        assert_eq!(state["counts"]["activities"], 1);
        assert_eq!(state["island"]["focus"]["state"], "waiting");
    }

    #[test]
    fn the_reported_island_state_follows_the_content() {
        // Regression: `state_payload` used to read a model that only the overlay
        // thread ever updated, so `getState` answered "dormant" forever while the
        // user could see a pill on screen. The reporting model has to track
        // content, not just the suppressed flag.
        let mut module = headless_module("reported-state-follows-content");
        // Pin the policy so ambient fullscreen state cannot decide this test.
        module
            .invoke("setSettings", &json!({ "fullscreenPolicy": "always" }))
            .expect("pin policy");
        assert_eq!(module.state_payload()["island"]["state"], "dormant");

        module
            .invoke("emitMockActivity", &json!({ "scenario": "working" }))
            .expect("emit");
        let state = module.state_payload();
        assert_eq!(state["island"]["suppressed"], false);
        assert_eq!(state["island"]["state"], "compact");

        module.invoke("clearActivities", &json!({})).expect("clear");
        assert_eq!(module.state_payload()["island"]["state"], "dormant");
    }

    #[test]
    fn a_dismissed_preview_restores_the_real_island_state() {
        let mut module = headless_module("dismissed-preview-restores-state");
        module
            .invoke("setSettings", &json!({ "fullscreenPolicy": "always" }))
            .expect("pin policy");
        module
            .invoke("previewIsland", &json!({ "scenario": "working" }))
            .expect("preview");
        let previewing = module.state_payload();
        assert_eq!(previewing["island"]["previewActive"], true);
        assert_ne!(previewing["island"]["state"], "dormant");

        module
            .invoke("dismissPreview", &json!({}))
            .expect("dismiss");
        let after = module.state_payload();
        assert_eq!(after["island"]["previewActive"], false);
        // The preview never created real activities, so the island must be gone.
        assert_eq!(after["island"]["state"], "dormant");
        assert_eq!(after["counts"]["activities"], 0);
    }

    #[test]
    fn a_rejected_scenario_does_not_corrupt_the_snapshot() {
        let mut module = headless_module("rejected-scenario");
        let error = module
            .invoke("emitMockActivity", &json!({ "scenario": "nonsense" }))
            .unwrap_err();
        assert_eq!(error.code, "invalid_payload");
        assert_eq!(module.state_payload()["counts"]["activities"], 0);
    }

    #[test]
    fn settings_patches_stop_at_the_boundary() {
        let mut module = headless_module("settings-boundary");
        let error = module
            .invoke("setSettings", &json!({ "turnItToEleven": true }))
            .unwrap_err();
        assert_eq!(error.code, "invalid_payload");
    }

    #[test]
    fn clearing_activities_leaves_an_empty_island_not_a_stale_one() {
        let mut module = headless_module("clearing-leaves-empty-island");
        module
            .invoke("emitMockActivity", &json!({ "scenario": "all" }))
            .expect("emit");
        assert!(
            module.state_payload()["counts"]["activities"]
                .as_u64()
                .unwrap()
                > 0
        );
        let state = module.invoke("clearActivities", &json!({})).expect("clear");
        assert_eq!(state["counts"]["activities"], 0);
        assert!(state["island"]["focus"].is_null());
    }

    #[test]
    fn codex_can_be_switched_off_and_the_choice_sticks() {
        let mut module = headless_module("codex-toggle-sticks");
        module
            .invoke("setCodexEnabled", &json!({ "enabled": true }))
            .expect("enable");
        module
            .invoke("setCodexEnabled", &json!({ "enabled": false }))
            .expect("disable");
        let error = module
            .invoke("setCodexEnabled", &json!({ "enabled": "yes" }))
            .unwrap_err();
        assert_eq!(error.code, "invalid_payload");
    }

    #[test]
    fn automatic_acquisition_does_not_depend_on_visibility_and_stops_on_exit() {
        let mut module = headless_module("codex-auto-presence");
        module.program.force_for_test(true);
        module.reconcile_providers();
        module.codex.set_limits_for_test(None);
        assert!(module.codex.configured_for_test());
        module
            .invoke("setSettings", &json!({"showCodexData":false}))
            .unwrap();
        assert!(
            module.codex.configured_for_test(),
            "hiding data must not stop acquisition"
        );
        module.program.force_for_test(false);
        module.tick(activity::now_millis());
        assert!(!module.codex.configured_for_test());
        assert!(module.account_data().unwrap().limits.is_none());
        module.set_active(false);
        assert!(module.program.state.checked_at_ms.is_none());
    }

    #[test]
    fn codex_exit_keeps_template_quota_as_explicitly_cached_data() {
        let mut module = headless_module("codex-cache-after-exit");
        module.settings.custom_text = "余量 {codex.remaining}".into();
        module.program.force_for_test(true);
        module.reconcile_providers();
        module.codex.set_limits_for_test(Some(providers::codex::protocol::RateLimits::parse(&json!({"usedPercent":25}))));
        let stamp = module.account_data().unwrap().updated_at_ms;
        module.program.force_for_test(false);
        module.tick(activity::now_millis());
        module.sync_overlay(false);
        let cached = module.account_data().unwrap();
        assert!(cached.stale);
        assert_eq!(cached.updated_at_ms, stamp);
        assert_eq!(module.model.ambient().unwrap().text, "余量 75%（缓存）");
    }

    #[test]
    fn templates_are_the_only_quota_display_and_legacy_positions_are_ignored() {
        let mut module = headless_module("template-positions");
        module.settings.custom_text = "额度 {codex.remaining|未连接}".into();
        module.settings.peek_text = "悬停 {codex.remaining|未连接}".into();
        module.settings.expanded_text = "展开 {codex.remaining|未连接}".into();
        module.program.force_for_test(true);
        module.reconcile_providers();
        module
            .codex
            .set_limits_for_test(Some(providers::codex::protocol::RateLimits::parse(
                &json!({"usedPercent":25}),
            )));
        module.tick(activity::now_millis());
        module.sync_overlay(false);
        assert_eq!(module.model.ambient().unwrap().text, "额度 75%");
        assert_eq!(module.model.peek_detail().as_deref(), Some("悬停 75%"));
        assert_eq!(module.model.expanded_text(), Some("展开 75%"));
        assert!(module.model.account().is_none() && module.model.account_header().is_none());
        module
            .invoke("setSettings", &json!({"codexDataPosition":"expanded"}))
            .unwrap();
        assert!(module.model.account().is_none() && module.model.account_header().is_none());
        assert_eq!(module.model.ambient().unwrap().text, "额度 75%");
        module
            .invoke("setSettings", &json!({"codexDataPosition":"header"}))
            .unwrap();
        assert!(module.model.account().is_none() && module.model.account_header().is_none());
        assert_eq!(module.model.ambient().unwrap().text, "额度 75%");
        assert!(module.state_payload()["settings"]
            .get("codexDataPosition")
            .is_none());
        module
            .invoke("setSettings", &json!({"showCodexData":false}))
            .unwrap();
        assert_eq!(module.model.ambient().unwrap().text, "额度 未连接");
        assert_eq!(module.model.peek_detail().as_deref(), Some("悬停 未连接"));
        assert_eq!(module.model.expanded_text(), Some("展开 未连接"));
        assert!(
            module.codex.configured_for_test(),
            "display must not stop acquisition"
        );
        module
            .invoke("setSettings", &json!({"showCodexData":true}))
            .unwrap();
        module.program.force_for_test(false);
        module.tick(activity::now_millis());
        module.sync_overlay(false);
        assert_eq!(module.model.ambient().unwrap().text, "额度 75%（缓存）");
        assert!(module.model.account_header().is_none());
    }

    #[test]
    fn missing_template_with_blank_fallback_does_not_create_an_empty_island() {
        let mut module = headless_module("template-empty");
        module.invoke("setSettings", &json!({"customText":"{codex.remaining}","placeholderFallback":"","fullscreenPolicy":"always"})).unwrap();
        assert!(module.model.ambient().is_none());
        assert_eq!(module.model.state(), IslandState::Dormant);
    }

    #[test]
    fn quota_without_templates_does_not_create_a_preset_island() {
        let mut module = headless_module("quota-only-content");
        module.program.force_for_test(true);
        module.reconcile_providers();
        module
            .codex
            .set_limits_for_test(Some(providers::codex::protocol::RateLimits::parse(
                &json!({"usedPercent":25}),
            )));
        for position in ["header", "expanded"] {
            module
                .invoke(
                    "setSettings",
                    &json!({"showClock":false,"customText":"","codexDataPosition":position}),
                )
                .unwrap();
            assert!(module.model.ambient().is_none());
            assert_eq!(module.model.state(), IslandState::Dormant);
            assert_eq!(module.model.compact_label(), None);
            assert!(module.model.account().is_none() && module.model.account_header().is_none());
        }
        module
            .invoke("setSettings", &json!({"showCodexData":false}))
            .unwrap();
        assert_eq!(module.model.state(), IslandState::Dormant);
        assert!(module.codex.configured_for_test());
    }

    #[test]
    fn timer_runtime_outlives_ui_pause_and_hidden_island() {
        let mut module = headless_module("timer-lifecycle");
        module
            .invoke("setSettings", &json!({"customText":"{stopwatch}"}))
            .unwrap();
        module
            .invoke(
                "timerCommand",
                &json!({"kind":"stopwatch","action":"start"}),
            )
            .unwrap();
        assert!(module.state_payload()["timers"]["stopwatch"]["running"]
            .as_bool()
            .unwrap());
        module.invoke("hideTemporarily", &json!({})).unwrap();
        assert_eq!(module.model.state(), IslandState::Dormant);
        assert!(module.timers.running());
        module.invoke("restoreIsland", &json!({})).unwrap();
        assert_ne!(module.model.state(), IslandState::Dormant);
        module.set_active(false);
        assert!(!module.timers.running());
        assert!(module.timers.snapshot(300).stopwatch.started);
        assert!(module
            .invoke(
                "timerCommand",
                &json!({"kind":"stopwatch","action":"start"})
            )
            .is_err());
        module.set_active(true);
        assert!(
            !module.timers.running(),
            "enable must not silently restart a paused timer"
        );
        module
            .invoke(
                "timerCommand",
                &json!({"kind":"countdown","action":"start"}),
            )
            .unwrap();
        module
            .invoke("setSettings", &json!({"countdownSeconds":10}))
            .unwrap();
        assert!(!module.timers.snapshot(10).countdown.started);
        module.hidden_until = Some(Instant::now());
        assert!(module.tick(activity::now_millis()));
        assert!(module.hidden_until.is_none());
    }

    #[test]
    fn slider_previews_apply_live_but_only_a_commit_is_saved() {
        let mut module = headless_module("live-slider");
        let saved = |module: &Module| Settings::load(&module.settings_path).compact_width;
        let before = saved(&module);
        module
            .invoke("previewSettings", &json!({"compactWidth":360,"scale":1.25}))
            .unwrap();
        assert_eq!(module.settings.compact_width, 360);
        assert_eq!(module.settings.scale, 1.25);
        assert_eq!(saved(&module), before, "dragging must not write the file");
        assert!(
            module
                .invoke("previewSettings", &json!({"customText":"no"}))
                .is_err(),
            "only geometry and tint can be previewed"
        );
        module
            .invoke("setSettings", &json!({"compactWidth":360}))
            .unwrap();
        assert_eq!(saved(&module), 360);
        assert_eq!(Settings::load(&module.settings_path).scale, 1.25);
        // The frosted blur previews live too, and stays within its range.
        module
            .invoke("previewSettings", &json!({"frostBlur":99}))
            .unwrap();
        assert_eq!(module.settings.frost_blur, 40);
        assert_eq!(Settings::default().frost_blur, 6);
    }

    #[test]
    fn timers_reach_the_capsule_only_through_placeholders() {
        let mut module = headless_module("timer-text");
        module
            .invoke(
                "setSettings",
                &json!({"showClock":false,"customText":"","peekText":"","expandedText":""}),
            )
            .unwrap();
        for kind in ["stopwatch", "countdown"] {
            module
                .invoke("timerCommand", &json!({"kind":kind,"action":"start"}))
                .unwrap();
        }
        assert!(
            module.model.ambient().is_none(),
            "running timers must not write text the user did not ask for"
        );
        assert_eq!(module.model.state(), IslandState::Dormant);
        module
            .invoke(
                "setSettings",
                &json!({"customText":"计时 {stopwatch} · {stopwatch.state} / {countdown.state}"}),
            )
            .unwrap();
        assert_eq!(
            module.model.ambient().unwrap().text,
            "计时 00:00:00 · 进行中 / 进行中"
        );
        // The retired visibility switches no longer hide or add anything.
        module
            .invoke(
                "setSettings",
                &json!({"showStopwatch":false,"showCountdown":false}),
            )
            .unwrap();
        assert_eq!(
            module.model.ambient().unwrap().text,
            "计时 00:00:00 · 进行中 / 进行中"
        );
        module
            .invoke(
                "timerCommand",
                &json!({"kind":"stopwatch","action":"pause"}),
            )
            .unwrap();
        assert!(module.model.ambient().unwrap().text.contains("已暂停"));
        assert!(module
            .invoke(
                "timerCommand",
                &json!({"kind":"countdown","action":"delete"})
            )
            .is_err());
    }

    #[test]
    fn tasks_fill_placeholders_without_taking_over_the_capsule() {
        let mut module = headless_module("task-text");
        module
            .invoke(
                "setSettings",
                &json!({"showClock":false,"customText":"专注","peekText":"{task|空闲} · {task.state|-}","expandedText":"{tasks.count} 个任务\n{tasks|无}"}),
            )
            .unwrap();
        assert_eq!(module.model.compact_label().as_deref(), Some("专注"));
        assert_eq!(module.model.peek_detail().as_deref(), Some("空闲 · -"));
        module
            .invoke("emitMockActivity", &json!({"scenario":"waiting"}))
            .unwrap();
        module.tick(activity::now_millis());
        assert_eq!(module.model.compact_label().as_deref(), Some("专注"));
        let peek = module.model.peek_detail().unwrap();
        assert!(peek.ends_with("需要你处理"), "{peek}");
        assert!(module
            .model
            .expanded_text()
            .unwrap()
            .starts_with("1 个任务\n"));
        let values = &module.state_payload()["templateValues"];
        assert_eq!(values["task.state"], "需要你处理");
        assert_eq!(values["tasks.count"], "1");
    }

    #[test]
    fn a_full_tick_never_polls_a_provider_twice() {
        // Guards the bug this file was rewritten to fix: polling Codex once to
        // collect ids and again to upsert doubled its interval accounting.
        let mut module = headless_module("full-tick-polls-once");
        let before = module.mock.status().activity_count;
        module.tick(activity::now_millis());
        module.tick(activity::now_millis());
        assert_eq!(
            module.mock.status().activity_count,
            before,
            "a plain tick must not manufacture scripted activities"
        );
    }

    #[test]
    fn seconds_follow_wall_clock_even_after_an_early_wake() {
        let mut module = headless_module("clock-deadline");
        module.settings.custom_text = "{time}".into();
        module.settings.show_seconds = true;
        assert_eq!(module.tick_sleep(12_700), Duration::from_millis(300));
        assert_eq!(module.tick_sleep(12_984), Duration::from_millis(16));
        assert_eq!(module.tick_sleep(13_000), Duration::from_secs(1));
    }

    #[test]
    fn the_tick_never_sleeps_longer_than_its_cap() {
        let module = headless_module("tick-sleep-cap");
        assert!(module.tick_sleep(activity::now_millis()) <= MAX_TICK_SLEEP);
    }

    // ---- manifest contract ----

    #[test]
    fn declared_operations_are_the_only_ones_the_dispatcher_accepts() {
        // The other half of the same contract: nothing the manifest advertises
        // may fall through to `unknown_method`.
        let mut module = headless_module("operation-parity");
        for method in OPERATIONS {
            let result = module.invoke(method, &json!({}));
            if let Err(error) = result {
                assert_ne!(
                    error.code, "unknown_method",
                    "{method} is advertised in the manifest but not dispatched"
                );
            }
        }
    }

    #[test]
    fn disable_stops_providers_and_reenable_keeps_the_process_state() {
        let mut module = headless_module("lifecycle-regression");
        module
            .invoke("emitMockActivity", &json!({"scenario":"waiting"}))
            .unwrap();
        module.set_active(false);
        assert!(!module.active);
        assert!(module.broker.activities().is_empty());
        assert_eq!(
            module.mock.status().health,
            providers::ProviderHealth::Disabled
        );
        assert_eq!(
            module
                .invoke("emitMockActivity", &json!({"scenario":"working"}))
                .unwrap_err()
                .code,
            "inactive"
        );
        module.set_active(true);
        module
            .invoke("emitMockActivity", &json!({"scenario":"working"}))
            .unwrap();
        assert_eq!(module.broker.activities().len(), 1);
    }

    #[test]
    fn failed_save_leaves_settings_and_providers_unchanged() {
        let mut module = headless_module("atomic-settings");
        let old = module.settings.clone();
        let parent = module
            .settings_path
            .parent()
            .unwrap()
            .join("not-a-directory");
        std::fs::write(&parent, b"fixture").unwrap();
        module.settings_path = parent.join("settings.json");
        assert_eq!(
            module
                .invoke("setSettings", &json!({"enabled":false}))
                .unwrap_err()
                .code,
            "persist_failed"
        );
        assert_eq!(module.settings, old);
        assert_eq!(
            module.mock.status().health,
            providers::ProviderHealth::Connected
        );
    }

    #[test]
    fn clearing_does_not_resurrect_provider_cache_on_the_next_tick() {
        let mut module = headless_module("clear-cache-regression");
        module
            .invoke("emitMockActivity", &json!({"scenario":"all"}))
            .unwrap();
        module.invoke("clearActivities", &json!({})).unwrap();
        module.tick(activity::now_millis());
        assert!(module.broker.activities().is_empty());
    }
}
