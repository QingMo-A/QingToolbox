use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio},
    sync::{
        mpsc::{self, Receiver, TryRecvError},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

use serde::Serialize;
use serde_json::Value;

use crate::{
    module_diagnostics::{capture_stderr, Diagnostics, Level},
    modules::ModuleRecord,
    paths::module_data_directory,
    protocol::{decode_line, ProtocolEnvelope, MAX_FRAME_BYTES},
};

const SHUTDOWN_GRACE: Duration = Duration::from_millis(350);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
// Module operations are normally sub-second, but a first-run native module
// may need to complete one-time runtime setup (for example the dedicated
// Everything service authorization). Keep the host boundary finite while
// allowing that setup to finish without turning a healthy module into a
// spurious timeout.
const INVOKE_TIMEOUT: Duration = Duration::from_secs(75);
const EVENT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModuleRuntimeState {
    NotStarted,
    Starting,
    Loaded,
    Running,
    Deactivated,
    Stopped,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleRuntimeSnapshot {
    pub module_id: String,
    pub state: ModuleRuntimeState,
    pub generation: u64,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeError {
    pub code: &'static str,
    pub message: String,
}

struct RunningModule {
    child: Child,
    stdin: ChildStdin,
    generation: u64,
    hello_request_id: String,
    nonce: String,
    handshake_deadline: Instant,
    handshake_complete: bool,
    active: bool,
    activated_once: bool,
    messages: Receiver<RuntimeMessage>,
}

#[derive(Debug)]
enum RuntimeMessage {
    Frame(ProtocolEnvelope<Value>),
    Invalid(String),
    Io(String),
}

/// Owns only processes explicitly started by this host. Module paths come
/// from the backend discovery index; callers never provide an executable path.
pub struct ModuleRuntimeManager {
    diagnostics: Arc<Diagnostics>,
    // A read-only projection for native input callbacks: never hold the IPC
    // mutex on the UI thread just to check whether a hotkey is still enabled.
    pub active_modules: Arc<Mutex<BTreeSet<String>>>,
    running: BTreeMap<String, RunningModule>,
    snapshots: BTreeMap<String, ModuleRuntimeSnapshot>,
    next_generation: u64,
    next_request_id: u64,
}

impl ModuleRuntimeManager {
    #[cfg(test)]
    pub fn new() -> Self {
        Self::with_diagnostics(Arc::new(Diagnostics::new(None)))
    }

    pub(crate) fn with_diagnostics(diagnostics: Arc<Diagnostics>) -> Self {
        Self {
            diagnostics,
            active_modules: Arc::new(Mutex::new(BTreeSet::new())),
            running: BTreeMap::new(),
            snapshots: BTreeMap::new(),
            next_generation: 0,
            next_request_id: 0,
        }
    }

    pub fn start(
        &mut self,
        module_id: &str,
        record: &ModuleRecord,
    ) -> Result<ModuleRuntimeSnapshot, RuntimeError> {
        let result = self.start_inner(module_id, record);
        self.log_failure(module_id, "load", &result);
        result
    }

    fn start_inner(
        &mut self,
        module_id: &str,
        record: &ModuleRecord,
    ) -> Result<ModuleRuntimeSnapshot, RuntimeError> {
        if let Some(snapshot) = self.refresh_one(module_id) {
            if matches!(
                snapshot.state,
                ModuleRuntimeState::Starting
                    | ModuleRuntimeState::Loaded
                    | ModuleRuntimeState::Running
                    | ModuleRuntimeState::Deactivated
            ) {
                return Ok(snapshot);
            }
        }

        if !is_supported_entry(&record.entry) || !entry_still_belongs_to_module(record) {
            return Err(RuntimeError {
                code: "runtimeUnsupported",
                message: "新宿主模块必须提供独立的 Windows executable entry。".to_string(),
            });
        }

        self.next_generation = self.next_generation.saturating_add(1);
        let generation = self.next_generation;
        let nonce = new_nonce().map_err(|message| RuntimeError {
            code: "nonceGenerationFailed",
            message,
        })?;
        let data_directory = module_data_directory(module_id).map_err(|error| RuntimeError {
            code: "moduleDataPathInvalid",
            message: format!("无法解析模块数据目录：{error}"),
        })?;
        fs::create_dir_all(&data_directory).map_err(|error| RuntimeError {
            code: "moduleDataUnavailable",
            message: format!("无法创建模块数据目录：{error}"),
        })?;
        let mut command = Command::new(&record.entry);
        command
            .current_dir(&record.directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("QINGTOOLBOX_MODULE_PROTOCOL", "qing.module/1")
            .env("QINGTOOLBOX_MODULE_ID", module_id)
            .env("QINGTOOLBOX_MODULE_NONCE", &nonce)
            // Keep the module root explicit instead of relying on the child
            // process' current directory.  A module may need to resolve
            // bundled sidecars/assets while still being unable to choose its
            // own executable path.
            .env("QINGTOOLBOX_MODULE_DIRECTORY", &record.directory)
            .env("QINGTOOLBOX_MODULE_DATA_DIR", &data_directory);
        apply_hidden_process_flags(&mut command);

        let mut child = command.spawn().map_err(|error| RuntimeError {
            code: "runtimeStartFailed",
            message: format!("无法启动模块进程：{error}"),
        })?;
        let mut stdin = match child.stdin.take() {
            Some(stdin) => stdin,
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RuntimeError {
                    code: "runtimePipeUnavailable",
                    message: "模块进程没有可用的 stdin 管道。".to_string(),
                });
            }
        };
        let stderr = child.stderr.take();
        capture_stderr(
            stderr,
            Arc::clone(&self.diagnostics),
            module_id.to_string(),
            generation,
        );
        let messages = match child.stdout.take() {
            Some(stdout) => spawn_stdout_reader(stdout),
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RuntimeError {
                    code: "runtimePipeUnavailable",
                    message: "模块进程没有可用的 stdout 管道。".to_string(),
                });
            }
        };

        let hello_request_id = format!("hello-{generation}");
        let hello = ProtocolEnvelope::new(
            "module.hello.request",
            hello_request_id.clone(),
            serde_json::json!({
                "moduleId": module_id,
                "nonce": nonce,
            }),
        );
        if let Err(error) = write_frame(&mut stdin, &hello) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        self.diagnostics.record(
            Level::Information,
            module_id,
            Some(generation),
            "load",
            None,
            &format!(
                "Started module process PID {} (version {}). Waiting for hello acknowledgement.",
                child.id(),
                record.version
            ),
        );

        self.running.insert(
            module_id.to_string(),
            RunningModule {
                child,
                stdin,
                generation,
                hello_request_id,
                nonce,
                handshake_deadline: Instant::now() + HANDSHAKE_TIMEOUT,
                handshake_complete: false,
                active: false,
                activated_once: false,
                messages,
            },
        );
        let snapshot = ModuleRuntimeSnapshot {
            module_id: module_id.to_string(),
            state: ModuleRuntimeState::Starting,
            generation,
            last_error: None,
        };
        self.snapshots
            .insert(module_id.to_string(), snapshot.clone());
        Ok(snapshot)
    }

    /// Invoke one manifest-declared operation and wait for its matching
    /// response. The runtime mutex is held by the caller while this method is
    /// waiting, so the supervisor cannot consume the response out from under
    /// the request. Vue never gets access to the process pipe itself.
    pub fn invoke(
        &mut self,
        module_id: &str,
        record: &ModuleRecord,
        method: &str,
        payload: Value,
    ) -> Result<Value, RuntimeError> {
        let result = self.invoke_inner(module_id, record, method, payload);
        self.log_failure(module_id, &format!("invoke/{method}"), &result);
        result
    }

    fn invoke_inner(
        &mut self,
        module_id: &str,
        record: &ModuleRecord,
        method: &str,
        payload: Value,
    ) -> Result<Value, RuntimeError> {
        if !crate::valid_operation_name(method) {
            return Err(RuntimeError {
                code: "operationInvalid",
                message: "模块操作名无效。".to_string(),
            });
        }
        if !record.operations.contains(method) {
            return Err(RuntimeError {
                code: "operationNotDeclared",
                message: "该模块未声明此操作。".to_string(),
            });
        }
        let initial = self.snapshot(module_id);
        self.wait_until_running(module_id, initial.state)?;

        self.next_request_id = self.next_request_id.saturating_add(1);
        let request_id = format!("invoke-{}-{}", initial.generation, self.next_request_id);
        let request = ProtocolEnvelope::new(
            "module.invoke.request",
            request_id.clone(),
            serde_json::json!({
                "method": method,
                "payload": payload,
            }),
        );

        self.exchange(module_id, request, "module.invoke.response", INVOKE_TIMEOUT)
    }

    /// Activation changes ongoing work, never process residency. Only an
    /// acknowledged transition can change the public state.
    pub fn set_active(
        &mut self,
        module_id: &str,
        active: bool,
    ) -> Result<ModuleRuntimeSnapshot, RuntimeError> {
        let result = self.set_active_inner(module_id, active);
        self.log_failure(
            module_id,
            if active { "activate" } else { "deactivate" },
            &result,
        );
        result
    }

    fn set_active_inner(
        &mut self,
        module_id: &str,
        active: bool,
    ) -> Result<ModuleRuntimeSnapshot, RuntimeError> {
        let initial = self.snapshot(module_id);
        self.wait_until_running(module_id, initial.state)?;
        if self
            .running
            .get(module_id)
            .is_some_and(|module| module.active == active)
        {
            return Ok(self.snapshot(module_id));
        }
        self.next_request_id = self.next_request_id.saturating_add(1);
        let request = ProtocolEnvelope::new(
            "module.lifecycle.request",
            format!("lifecycle-{}-{}", initial.generation, self.next_request_id),
            serde_json::json!({ "active": active }),
        );
        self.diagnostics.record(
            Level::Information,
            module_id,
            Some(initial.generation),
            if active { "activate" } else { "deactivate" },
            None,
            &format!(
                "Sending lifecycle request {} (active={active}).",
                request.request_id
            ),
        );
        let response = self.exchange(
            module_id,
            request,
            "module.lifecycle.response",
            INVOKE_TIMEOUT,
        )?;
        if response.get("active").and_then(Value::as_bool) != Some(active) {
            self.fail_running(module_id, "模块未确认启停状态。".to_string());
            return Err(RuntimeError {
                code: "moduleLifecycleInvalid",
                message: "模块未确认启停状态。".to_string(),
            });
        }
        let module = self
            .running
            .get_mut(module_id)
            .expect("acknowledged resident module");
        module.active = active;
        module.activated_once |= active;
        Ok(self.snapshot(module_id))
    }

    fn exchange(
        &mut self,
        module_id: &str,
        request: ProtocolEnvelope<Value>,
        response_type: &str,
        timeout: Duration,
    ) -> Result<Value, RuntimeError> {
        let request_id = request.request_id.clone();
        {
            let running = self
                .running
                .get_mut(module_id)
                .ok_or_else(|| RuntimeError {
                    code: "moduleNotRunning",
                    message: "模块没有处于运行状态。".to_string(),
                })?;
            if !running.handshake_complete {
                return Err(RuntimeError {
                    code: "moduleNotRunning",
                    message: "模块 hello 尚未完成。".to_string(),
                });
            }
            if let Err(error) = write_frame(&mut running.stdin, &request) {
                self.fail_running(module_id, error.message.clone());
                return Err(error);
            }
        }

        let deadline = Instant::now() + timeout;
        loop {
            let mut response = None;
            let mut failure = None;
            {
                let running = self
                    .running
                    .get_mut(module_id)
                    .ok_or_else(|| RuntimeError {
                        code: "moduleNotRunning",
                        message: "模块在调用期间退出。".to_string(),
                    })?;
                loop {
                    match running.messages.try_recv() {
                        Ok(RuntimeMessage::Frame(frame)) if frame.request_id == request_id => {
                            if frame.message_type != response_type {
                                failure = Some(RuntimeError {
                                    code: "moduleResponseInvalid",
                                    message: format!(
                                        "模块返回了意外的 invoke 消息类型：{}",
                                        frame.message_type
                                    ),
                                });
                            } else if let Some(error) = frame.error {
                                failure = Some(RuntimeError {
                                    code: "moduleInvokeFailed",
                                    message: format!("{} ({})", error.message, error.code),
                                });
                            } else {
                                response = Some(frame.payload);
                            }
                            break;
                        }
                        Ok(RuntimeMessage::Frame(_)) => {
                            // Events and late responses for another request
                            // cannot satisfy this request and are ignored.
                        }
                        Ok(RuntimeMessage::Invalid(error)) | Ok(RuntimeMessage::Io(error)) => {
                            failure = Some(RuntimeError {
                                code: "moduleProtocolFailed",
                                message: error,
                            });
                            break;
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            failure = Some(RuntimeError {
                                code: "moduleProtocolFailed",
                                message: "模块 stdout 在 invoke 期间断开。".to_string(),
                            });
                            break;
                        }
                    }
                }
                if failure.is_none() && response.is_none() {
                    match running.child.try_wait() {
                        Ok(Some(status)) => {
                            failure = Some(RuntimeError {
                                code: "moduleExited",
                                message: format!("模块进程已退出：{status}"),
                            });
                        }
                        Err(error) => {
                            failure = Some(RuntimeError {
                                code: "moduleStatusUnavailable",
                                message: format!("无法读取模块进程状态：{error}"),
                            });
                        }
                        Ok(None) => {}
                    }
                }
            }

            if let Some(response) = response {
                return Ok(response);
            }
            if let Some(failure) = failure {
                if failure.code != "moduleInvokeFailed" {
                    self.fail_running(module_id, failure.message.clone());
                }
                return Err(failure);
            }
            if Instant::now() >= deadline {
                let failure = RuntimeError {
                    code: "moduleInvokeTimeout",
                    message: "模块操作响应超时。".to_string(),
                };
                self.fail_running(module_id, failure.message.clone());
                return Err(failure);
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Deliver a host-owned event to a running module without exposing a
    /// general-purpose event pipe to the Web UI. Events are still framed and
    /// bounded by the same protocol as normal invokes. The module acknowledges
    /// the event so callers can safely invalidate a Web surface only after the
    /// module has applied its state change.
    pub fn send_event(
        &mut self,
        module_id: &str,
        record: &ModuleRecord,
        event_type: &str,
        payload: Value,
    ) -> Result<(), RuntimeError> {
        let result = self.send_event_inner(module_id, record, event_type, payload);
        self.log_failure(module_id, &format!("event/{event_type}"), &result);
        result
    }

    fn send_event_inner(
        &mut self,
        module_id: &str,
        record: &ModuleRecord,
        event_type: &str,
        payload: Value,
    ) -> Result<(), RuntimeError> {
        if !crate::valid_operation_name(event_type) {
            return Err(RuntimeError {
                code: "eventInvalid",
                message: "模块事件名无效。".to_string(),
            });
        }
        if !record.events.contains(event_type) {
            return Err(RuntimeError {
                code: "eventNotDeclared",
                message: "该模块未声明此事件。".to_string(),
            });
        }
        let initial = self.snapshot(module_id);
        self.wait_until_running(module_id, initial.state)?;

        self.next_request_id = self.next_request_id.saturating_add(1);
        let event = ProtocolEnvelope::new(
            "module.event",
            format!("event-{}-{}", initial.generation, self.next_request_id),
            serde_json::json!({
                "eventType": event_type,
                "payload": payload,
            }),
        );
        let result = self
            .running
            .get_mut(module_id)
            .ok_or_else(|| RuntimeError {
                code: "moduleNotRunning",
                message: "模块没有处于运行状态。".to_string(),
            })
            .and_then(|running| {
                if !running.handshake_complete {
                    return Err(RuntimeError {
                        code: "moduleNotRunning",
                        message: "模块 hello 尚未完成。".to_string(),
                    });
                }
                write_frame(&mut running.stdin, &event)
            });
        if let Err(error) = result {
            self.fail_running(module_id, error.message.clone());
            return Err(error);
        }

        let deadline = Instant::now() + EVENT_TIMEOUT;
        loop {
            let mut acknowledged = false;
            let mut failure = None;
            {
                let running = self
                    .running
                    .get_mut(module_id)
                    .ok_or_else(|| RuntimeError {
                        code: "moduleNotRunning",
                        message: "模块在事件处理期间退出。".to_string(),
                    })?;
                loop {
                    match running.messages.try_recv() {
                        Ok(RuntimeMessage::Frame(frame))
                            if frame.request_id == event.request_id =>
                        {
                            if frame.message_type != "module.event.response" {
                                failure = Some(RuntimeError {
                                    code: "moduleEventResponseInvalid",
                                    message: format!(
                                        "模块返回了意外的 event 消息类型：{}",
                                        frame.message_type
                                    ),
                                });
                            } else if let Some(error) = frame.error {
                                failure = Some(RuntimeError {
                                    code: "moduleEventFailed",
                                    message: format!("{} ({})", error.message, error.code),
                                });
                            } else {
                                acknowledged = true;
                            }
                            break;
                        }
                        Ok(RuntimeMessage::Frame(_)) => {
                            // A state event or a late response for another
                            // request cannot acknowledge this host event.
                        }
                        Ok(RuntimeMessage::Invalid(error)) | Ok(RuntimeMessage::Io(error)) => {
                            failure = Some(RuntimeError {
                                code: "moduleProtocolFailed",
                                message: error,
                            });
                            break;
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            failure = Some(RuntimeError {
                                code: "moduleProtocolFailed",
                                message: "模块 stdout 在事件处理期间断开。".to_string(),
                            });
                            break;
                        }
                    }
                }
                if !acknowledged && failure.is_none() {
                    match running.child.try_wait() {
                        Ok(Some(status)) => {
                            failure = Some(RuntimeError {
                                code: "moduleExited",
                                message: format!("模块进程已退出：{status}"),
                            });
                        }
                        Err(error) => {
                            failure = Some(RuntimeError {
                                code: "moduleStatusUnavailable",
                                message: format!("无法读取模块进程状态：{error}"),
                            });
                        }
                        Ok(None) => {}
                    }
                }
            }

            if acknowledged {
                return Ok(());
            }
            if let Some(failure) = failure {
                if failure.code != "moduleEventFailed" {
                    self.fail_running(module_id, failure.message.clone());
                }
                return Err(failure);
            }
            if Instant::now() >= deadline {
                let failure = RuntimeError {
                    code: "moduleEventTimeout",
                    message: "模块事件响应超时。".to_string(),
                };
                self.fail_running(module_id, failure.message.clone());
                return Err(failure);
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn wait_until_running(
        &mut self,
        module_id: &str,
        initial_state: ModuleRuntimeState,
    ) -> Result<(), RuntimeError> {
        if !matches!(
            initial_state,
            ModuleRuntimeState::Starting
                | ModuleRuntimeState::Loaded
                | ModuleRuntimeState::Running
                | ModuleRuntimeState::Deactivated
        ) {
            return Err(RuntimeError {
                code: "moduleNotRunning",
                message: "模块没有处于运行状态。".to_string(),
            });
        }
        let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
        loop {
            let snapshot = self.snapshot(module_id);
            match snapshot.state {
                ModuleRuntimeState::Loaded
                | ModuleRuntimeState::Running
                | ModuleRuntimeState::Deactivated => return Ok(()),
                ModuleRuntimeState::Failed => {
                    return Err(RuntimeError {
                        code: "moduleHandshakeFailed",
                        message: snapshot
                            .last_error
                            .unwrap_or_else(|| "模块 hello 握手失败。".to_string()),
                    });
                }
                ModuleRuntimeState::Starting if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(10));
                }
                ModuleRuntimeState::Starting => {
                    return Err(RuntimeError {
                        code: "moduleHandshakeTimeout",
                        message: "模块 hello 握手超时。".to_string(),
                    });
                }
                _ => {
                    return Err(RuntimeError {
                        code: "moduleNotRunning",
                        message: "模块没有处于运行状态。".to_string(),
                    });
                }
            }
        }
    }

    pub fn stop(&mut self, module_id: &str) -> ModuleRuntimeSnapshot {
        if self
            .running
            .get(module_id)
            .is_some_and(|module| module.active)
        {
            // Unload first cancels continuous tasks, then releases the process.
            let _ = self.set_active(module_id, false);
        }
        if let Ok(mut active) = self.active_modules.lock() {
            active.remove(module_id);
        }
        let previous =
            self.snapshots
                .get(module_id)
                .cloned()
                .unwrap_or_else(|| ModuleRuntimeSnapshot {
                    module_id: module_id.to_string(),
                    state: ModuleRuntimeState::NotStarted,
                    generation: 0,
                    last_error: None,
                });

        if let Some(mut running) = self.running.remove(module_id) {
            let shutdown = ProtocolEnvelope::new(
                "module.shutdown.request",
                format!("shutdown-{}", previous.generation),
                serde_json::json!({}),
            );
            let _ = write_frame(&mut running.stdin, &shutdown);
            let deadline = Instant::now() + SHUTDOWN_GRACE;
            loop {
                match running.child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if Instant::now() < deadline => {
                        thread::sleep(Duration::from_millis(15));
                    }
                    _ => {
                        self.diagnostics.record(Level::Warning, module_id, Some(running.generation), "unload", Some("forcedTermination"), "Module did not exit within the shutdown grace period; its owned process was terminated.");
                        let _ = running.child.kill();
                        let _ = running.child.wait();
                        break;
                    }
                }
            }
        }

        let snapshot = ModuleRuntimeSnapshot {
            module_id: module_id.to_string(),
            state: ModuleRuntimeState::Stopped,
            generation: previous.generation,
            last_error: None,
        };
        self.snapshots
            .insert(module_id.to_string(), snapshot.clone());
        self.diagnostics.record(
            Level::Information,
            module_id,
            Some(snapshot.generation),
            "unload",
            None,
            "Module unloaded.",
        );
        snapshot
    }

    pub(crate) fn generation(&self, module_id: &str) -> Option<u64> {
        self.snapshots
            .get(module_id)
            .map(|snapshot| snapshot.generation)
    }

    fn log_failure<T>(&self, module_id: &str, operation: &str, result: &Result<T, RuntimeError>) {
        if let Err(error) = result {
            let late_poll = operation == "invoke/getState" && error.code == "moduleNotRunning"
                && self.snapshots.get(module_id).is_some_and(|s| matches!(s.state, ModuleRuntimeState::Stopped | ModuleRuntimeState::Deactivated));
            self.diagnostics.record(
                if late_poll { Level::Information } else { Level::Error },
                module_id,
                self.generation(module_id),
                operation,
                Some(error.code),
                &error.message,
            );
        }
    }

    pub fn snapshot(&mut self, module_id: &str) -> ModuleRuntimeSnapshot {
        self.refresh_one(module_id).unwrap_or_else(|| {
            self.snapshots
                .get(module_id)
                .cloned()
                .unwrap_or_else(|| ModuleRuntimeSnapshot {
                    module_id: module_id.to_string(),
                    state: ModuleRuntimeState::NotStarted,
                    generation: 0,
                    last_error: None,
                })
        })
    }

    pub fn snapshots(&mut self) -> Vec<ModuleRuntimeSnapshot> {
        let ids = self.running.keys().cloned().collect::<Vec<String>>();
        for id in ids {
            let _ = self.refresh_one(&id);
        }
        self.snapshots.values().cloned().collect()
    }

    pub fn stop_all(&mut self) {
        let ids = self.running.keys().cloned().collect::<Vec<_>>();
        for id in ids {
            let _ = self.stop(&id);
        }
    }

    fn refresh_one(&mut self, module_id: &str) -> Option<ModuleRuntimeSnapshot> {
        let outcome = {
            let running = self.running.get_mut(module_id)?;
            let mut handshake_error = None;

            while handshake_error.is_none() {
                match running.messages.try_recv() {
                    Ok(RuntimeMessage::Frame(frame)) if !running.handshake_complete => {
                        if frame.message_type != "module.hello.response" {
                            handshake_error = Some(format!(
                                "模块在 hello 完成前发送了意外消息：{}",
                                frame.message_type
                            ));
                        } else if frame.request_id != running.hello_request_id {
                            handshake_error =
                                Some("模块 hello 响应的 requestId 不匹配。".to_string());
                        } else if let Some(error) = frame.error.as_ref() {
                            handshake_error = Some(format!(
                                "模块拒绝 hello：{} ({})",
                                error.message, error.code
                            ));
                        } else if let Err(error) =
                            validate_hello_payload(&frame.payload, module_id, &running.nonce)
                        {
                            handshake_error = Some(error);
                        } else {
                            running.handshake_complete = true;
                        }
                    }
                    Ok(RuntimeMessage::Frame(_)) => {
                        // Module events are intentionally not interpreted by the
                        // host yet. They remain on the process boundary and can
                        // be routed to the UI once an operation contract exists.
                    }
                    Ok(RuntimeMessage::Invalid(error)) | Ok(RuntimeMessage::Io(error)) => {
                        handshake_error = Some(error);
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        handshake_error = Some(if running.handshake_complete {
                            "模块 stdout 在运行期间断开。".to_string()
                        } else {
                            "模块 stdout 在 hello 完成前断开。".to_string()
                        });
                    }
                }
            }

            let status = running.child.try_wait();
            let generation = running.generation;
            if let Some(error) = handshake_error {
                RefreshOutcome::Failed { generation, error }
            } else {
                match status {
                    Ok(Some(status)) if running.handshake_complete && status.success() => {
                        RefreshOutcome::Exited {
                            generation,
                            status,
                            handshaken: true,
                        }
                    }
                    Ok(Some(status)) => RefreshOutcome::Exited {
                        generation,
                        status,
                        handshaken: false,
                    },
                    Err(error) => RefreshOutcome::Failed {
                        generation,
                        error: format!("无法读取模块进程状态：{error}"),
                    },
                    Ok(None)
                        if !running.handshake_complete
                            && Instant::now() >= running.handshake_deadline =>
                    {
                        RefreshOutcome::Failed {
                            generation,
                            error: "模块 hello 握手超时。".to_string(),
                        }
                    }
                    Ok(None) => RefreshOutcome::Active {
                        generation,
                        handshaken: running.handshake_complete,
                    },
                }
            }
        };

        let snapshot = match outcome {
            RefreshOutcome::Active {
                generation,
                handshaken,
            } => ModuleRuntimeSnapshot {
                module_id: module_id.to_string(),
                state: if handshaken {
                    let module = &self.running[module_id];
                    if module.active {
                        ModuleRuntimeState::Running
                    } else if module.activated_once {
                        ModuleRuntimeState::Deactivated
                    } else {
                        ModuleRuntimeState::Loaded
                    }
                } else {
                    ModuleRuntimeState::Starting
                },
                generation,
                last_error: None,
            },
            RefreshOutcome::Exited {
                generation,
                status,
                handshaken,
            } => {
                self.running.remove(module_id);
                ModuleRuntimeSnapshot {
                    module_id: module_id.to_string(),
                    state: if handshaken && status.success() {
                        ModuleRuntimeState::Stopped
                    } else {
                        ModuleRuntimeState::Failed
                    },
                    generation,
                    last_error: if handshaken && status.success() {
                        None
                    } else if handshaken {
                        Some(format!("模块进程已退出：{status}"))
                    } else {
                        Some(format!("模块进程在 hello 握手完成前退出：{status}"))
                    },
                }
            }
            RefreshOutcome::Failed { generation, error } => {
                if let Some(mut running) = self.running.remove(module_id) {
                    terminate_child(&mut running.child);
                }
                ModuleRuntimeSnapshot {
                    module_id: module_id.to_string(),
                    state: ModuleRuntimeState::Failed,
                    generation,
                    last_error: Some(error),
                }
            }
        };
        if let Ok(mut active) = self.active_modules.lock() {
            if snapshot.state == ModuleRuntimeState::Running {
                active.insert(module_id.to_string());
            } else {
                active.remove(module_id);
            }
        }
        let changed = self.snapshots.get(module_id).map_or(true, |previous| {
            previous.state != snapshot.state
                || previous.generation != snapshot.generation
                || previous.last_error != snapshot.last_error
        });
        if changed {
            self.diagnostics.record(
                if snapshot.state == ModuleRuntimeState::Failed {
                    Level::Error
                } else {
                    Level::Information
                },
                module_id,
                Some(snapshot.generation),
                "state",
                None,
                &format!(
                    "State changed to {:?}{}.",
                    snapshot.state,
                    snapshot
                        .last_error
                        .as_ref()
                        .map(|error| format!(": {error}"))
                        .unwrap_or_default()
                ),
            );
        }
        self.snapshots
            .insert(module_id.to_string(), snapshot.clone());
        Some(snapshot)
    }

    fn fail_running(&mut self, module_id: &str, error: String) {
        self.diagnostics.record(
            Level::Error,
            module_id,
            self.generation(module_id),
            "runtime",
            Some("runtimeFailed"),
            &error,
        );
        if let Ok(mut active) = self.active_modules.lock() {
            active.remove(module_id);
        }
        let generation = self
            .running
            .remove(module_id)
            .map(|mut running| {
                let generation = running.generation;
                terminate_child(&mut running.child);
                generation
            })
            .or_else(|| {
                self.snapshots
                    .get(module_id)
                    .map(|snapshot| snapshot.generation)
            })
            .unwrap_or_default();
        self.snapshots.insert(
            module_id.to_string(),
            ModuleRuntimeSnapshot {
                module_id: module_id.to_string(),
                state: ModuleRuntimeState::Failed,
                generation,
                last_error: Some(error),
            },
        );
    }
}

enum RefreshOutcome {
    Active {
        generation: u64,
        handshaken: bool,
    },
    Exited {
        generation: u64,
        status: ExitStatus,
        handshaken: bool,
    },
    Failed {
        generation: u64,
        error: String,
    },
}

fn validate_hello_payload(
    payload: &Value,
    module_id: &str,
    expected_nonce: &str,
) -> Result<(), String> {
    let object = payload
        .as_object()
        .ok_or_else(|| "模块 hello 响应 payload 必须是对象。".to_string())?;
    let actual_module_id = object
        .get("moduleId")
        .and_then(Value::as_str)
        .ok_or_else(|| "模块 hello 响应缺少 moduleId。".to_string())?;
    if actual_module_id != module_id {
        return Err("模块 hello 响应的 moduleId 不匹配。".to_string());
    }
    let actual_nonce = object
        .get("nonce")
        .and_then(Value::as_str)
        .ok_or_else(|| "模块 hello 响应缺少 nonce。".to_string())?;
    if actual_nonce != expected_nonce {
        return Err("模块 hello 响应的 nonce 不匹配。".to_string());
    }
    if object.get("lifecycleVersion").and_then(Value::as_u64) != Some(1) {
        return Err("模块不支持独立加载/启停协议，请更新模块。".to_string());
    }
    Ok(())
}

fn terminate_child(child: &mut Child) {
    match child.try_wait() {
        Ok(Some(_)) => {}
        Ok(None) | Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for ModuleRuntimeManager {
    fn drop(&mut self) {
        self.stop_all();
    }
}

fn is_supported_entry(path: &std::path::Path) -> bool {
    if !path.is_file() {
        return false;
    }
    if cfg!(windows) {
        path.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
    } else {
        true
    }
}

fn entry_still_belongs_to_module(record: &ModuleRecord) -> bool {
    let directory = match fs::canonicalize(&record.directory) {
        Ok(directory) => directory,
        Err(_) => return false,
    };
    let entry = match fs::canonicalize(&record.entry) {
        Ok(entry) => entry,
        Err(_) => return false,
    };
    entry.is_file() && entry.starts_with(directory)
}

fn write_frame<T: Serialize>(
    stdin: &mut ChildStdin,
    envelope: &ProtocolEnvelope<T>,
) -> Result<(), RuntimeError> {
    let mut bytes = serde_json::to_vec(envelope).map_err(|error| RuntimeError {
        code: "frameSerializeFailed",
        message: format!("无法序列化模块协议帧：{error}"),
    })?;
    if bytes.len() > MAX_FRAME_BYTES {
        return Err(RuntimeError {
            code: "frameTooLarge",
            message: "模块协议帧超过 1 MiB 限制。".to_string(),
        });
    }
    bytes.push(b'\n');
    stdin.write_all(&bytes).map_err(|error| RuntimeError {
        code: "frameWriteFailed",
        message: format!("无法写入模块协议帧：{error}"),
    })?;
    stdin.flush().map_err(|error| RuntimeError {
        code: "frameWriteFailed",
        message: format!("无法刷新模块协议帧：{error}"),
    })
}

fn spawn_stdout_reader(stdout: ChildStdout) -> Receiver<RuntimeMessage> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = Vec::new();
        loop {
            line.clear();
            match reader.read_until(b'\n', &mut line) {
                Ok(0) => break,
                Ok(_) => match decode_line::<Value>(&line) {
                    Ok(frame) => {
                        if sender.send(RuntimeMessage::Frame(frame)).is_err() {
                            break;
                        }
                    }
                    Err(error) => {
                        let message = format!("模块协议帧无效：{}", error.message);
                        let _ = sender.send(RuntimeMessage::Invalid(message));
                        break;
                    }
                },
                Err(error) => {
                    let _ =
                        sender.send(RuntimeMessage::Io(format!("无法读取模块 stdout：{error}")));
                    break;
                }
            }
        }
    });
    receiver
}

#[cfg(windows)]
fn apply_hidden_process_flags(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn apply_hidden_process_flags(_command: &mut Command) {}

/// Generate a nonce from the operating system RNG. A timestamp/process id is
/// useful for diagnostics but is predictable; the handshake binding must not
/// be reusable by a stale or unrelated child process.
fn new_nonce() -> Result<String, String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| format!("无法生成模块握手 nonce：{error}"))?;
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut encoded, "{byte:02x}");
    }
    Ok(encoded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::ModuleSource;
    use std::{collections::BTreeSet, env, path::PathBuf};

    #[test]
    fn reactivation_failures_are_logged_without_changing_residency() {
        let mut manager = ModuleRuntimeManager::new();
        let error = manager.set_active("qing.launcher", true).unwrap_err();
        assert_eq!(error.code, "moduleNotRunning");
        let entries = manager.diagnostics.snapshot();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].category, "Module/qing.launcher");
        assert_eq!(entries[0].level, "Error");
        assert!(entries[0].message.contains("activate (moduleNotRunning)"));
        assert!(manager.running.is_empty());
    }

    #[test]
    fn unsupported_entries_are_rejected_before_spawn() {
        let path = std::path::Path::new("module.dll");
        assert!(!is_supported_entry(path));
    }

    #[test]
    fn invoke_rejects_an_operation_not_declared_by_the_manifest() {
        let directory = env::temp_dir();
        let entry = directory.join("qing-runtime-operation-test.exe");
        let record = ModuleRecord {
            name: "Operation test".to_string(),
            version: "1.0.0".to_string(),
            icon_data_url: None,
            directory,
            entry,
            web_entry: None,
            operations: BTreeSet::from(["allowed".to_string()]),
            events: BTreeSet::new(),
            host_capabilities: BTreeSet::new(),
            source: ModuleSource::Bundled,
        };
        let mut manager = ModuleRuntimeManager::new();
        let error = manager
            .invoke(
                "demo.operation",
                &record,
                "notAllowed",
                serde_json::json!({"secret": "PRIVATE-BUSINESS-PAYLOAD"}),
            )
            .expect_err("undeclared operation must fail before spawn");
        assert_eq!(error.code, "operationNotDeclared");
        let entries = manager.diagnostics.snapshot();
        assert!(entries[0].message.contains("operationNotDeclared"));
        assert!(!entries
            .iter()
            .any(|entry| entry.message.contains("PRIVATE-BUSINESS-PAYLOAD")));
    }

    #[test]
    fn send_event_rejects_an_event_not_declared_by_the_manifest() {
        let directory = env::temp_dir();
        let entry = directory.join("qing-runtime-event-test.exe");
        let record = ModuleRecord {
            name: "Event test".to_string(),
            version: "1.0.0".to_string(),
            icon_data_url: None,
            directory,
            entry,
            web_entry: None,
            operations: BTreeSet::new(),
            events: BTreeSet::from(["allowed.event".to_string()]),
            host_capabilities: BTreeSet::new(),
            source: ModuleSource::Bundled,
        };
        let error = ModuleRuntimeManager::new()
            .send_event("demo.event", &record, "notAllowed.event", Value::Null)
            .expect_err("undeclared event must fail before spawn");
        assert_eq!(error.code, "eventNotDeclared");
    }

    #[test]
    fn unknown_module_starts_as_not_started() {
        let mut manager = ModuleRuntimeManager::new();
        let snapshot = manager.snapshot("missing.module");
        assert_eq!(snapshot.state, ModuleRuntimeState::NotStarted);
    }

    #[test]
    fn hello_payload_requires_the_backend_nonce_and_module_id() {
        let payload = serde_json::json!({
            "moduleId": "demo.module",
            "nonce": "nonce-1",
            "lifecycleVersion": 1
        });
        validate_hello_payload(&payload, "demo.module", "nonce-1").expect("valid hello");

        let wrong_nonce = serde_json::json!({
            "moduleId": "demo.module",
            "nonce": "other"
        });
        assert!(validate_hello_payload(&wrong_nonce, "demo.module", "nonce-1").is_err());
    }

    #[test]
    fn malformed_hello_payload_is_rejected() {
        let payload = serde_json::json!({ "moduleId": "demo.module" });
        let error = validate_hello_payload(&payload, "demo.module", "nonce-1")
            .expect_err("nonce is required");
        assert!(error.contains("nonce"));
    }

    #[test]
    fn legacy_modules_cannot_claim_safe_inactive_residency() {
        let payload = serde_json::json!({ "moduleId": "demo.module", "nonce": "nonce-1" });
        assert!(validate_hello_payload(&payload, "demo.module", "nonce-1").is_err());
    }

    #[test]
    fn enabling_does_not_implicitly_load_a_module() {
        let mut manager = ModuleRuntimeManager::new();
        assert!(manager.set_active("missing.module", true).is_err());
        assert!(manager.running.is_empty());
        assert_eq!(manager.snapshot("missing.module").generation, 0);
    }

    #[test]
    fn nonce_is_random_length_and_token_safe() {
        let first = new_nonce().expect("OS RNG should be available");
        let second = new_nonce().expect("OS RNG should be available");
        assert_eq!(first.len(), 64);
        assert!(first.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(first, second);
    }

    #[test]
    fn invoke_round_trip_with_canary_when_verification_provides_one() {
        let Some(path) = env::var_os("QING_TAURI_CANARY_PATH") else {
            return;
        };
        let entry = PathBuf::from(path);
        if !entry.is_file() {
            return;
        }
        let directory = entry.parent().expect("canary directory").to_path_buf();
        let record = ModuleRecord {
            name: "Canary".to_string(),
            version: "0.1.0".to_string(),
            icon_data_url: None,
            directory,
            entry,
            web_entry: None,
            operations: BTreeSet::from(["ping".to_string()]),
            events: BTreeSet::new(),
            host_capabilities: BTreeSet::new(),
            source: ModuleSource::Bundled,
        };
        let mut manager = ModuleRuntimeManager::new();
        manager.start("qing.canary", &record).expect("load canary");
        let response = manager
            .invoke(
                "qing.canary",
                &record,
                "ping",
                serde_json::json!({ "source": "runtime-test" }),
            )
            .expect("canary invoke response");
        assert_eq!(response["pong"], true);
        assert_eq!(response["echo"]["source"], "runtime-test");
        let loaded = manager.snapshot("qing.canary");
        assert_eq!(loaded.state, ModuleRuntimeState::Loaded);
        let pid = manager.running["qing.canary"].child.id();
        for active in [true, true, false, false, true, false] {
            let result = manager
                .set_active("qing.canary", active)
                .expect("lifecycle ack");
            assert_eq!(result.generation, loaded.generation);
            assert_eq!(
                result.state,
                if active {
                    ModuleRuntimeState::Running
                } else {
                    ModuleRuntimeState::Deactivated
                }
            );
            assert_eq!(manager.running["qing.canary"].child.id(), pid);
            manager
                .invoke("qing.canary", &record, "ping", Value::Null)
                .expect("resident module remains callable");
        }
        assert_eq!(
            manager.stop("qing.canary").state,
            ModuleRuntimeState::Stopped
        );
        assert!(manager.running.is_empty());
        assert!(
            record.entry.is_file(),
            "unload must not delete installed files"
        );
        assert!(
            manager
                .invoke("qing.canary", &record, "ping", Value::Null)
                .is_err(),
            "late UI traffic cannot reload an unloaded module"
        );
        assert!(manager.running.is_empty());
    }
}
