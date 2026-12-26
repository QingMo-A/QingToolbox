//! Host-owned, untrusted LAN discovery. A probe proves only that the advertised
//! endpoint is live; it is never a pairing or authorization decision.
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    net::{IpAddr, SocketAddr, SocketAddrV6, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

use crate::device_diagnostics::{self as diag, Event as E, Level as L, Reason as R};
use crate::device_commands;
#[cfg(test)]
use crate::device_pairing::Relationship;
use crate::device_pairing::{
    DeviceAction, ForwardedNotification, OutboundPeer, PairingCore, PairingSnapshot,
};
use crate::device_recovery::{DiscoveryRecovery, PeerHealth};
use mdns_sd::{ResolvedService, ScopedIp, ServiceDaemon, ServiceEvent, ServiceInfo};
use serde::Serialize;

const SERVICE_TYPE: &str = "_qingdevice._tcp.local.";
const PROTOCOL_VERSION: &str = "1";
const PROBE_TIMEOUT: Duration = Duration::from_millis(400);
const RECHECK_INTERVAL: Duration = Duration::from_secs(4);
const MAX_CANDIDATES: usize = 64;
const LOST_ENDPOINT_GRACE: Duration = Duration::from_secs(120);

#[derive(Clone)]
struct Candidate {
    id: String,
    name: String,
    platform: String,
    service_name: String,
    addresses: Vec<SocketAddr>,
    reachable: bool,
    failed_probes: u8,
    lost_at: Option<Instant>,
    resolved_at: Instant,
}

fn merged_peer(candidates: &BTreeMap<String, Candidate>, id: &str) -> Option<OutboundPeer> {
    let mut aliases = candidates
        .values()
        .filter(|candidate| candidate.id == id)
        .collect::<Vec<_>>();
    aliases.sort_by_key(|candidate| {
        (
            !candidate.service_name.starts_with("reverse:"),
            candidate.lost_at.is_some(),
            !candidate.reachable,
            std::cmp::Reverse(candidate.resolved_at),
        )
    });
    if aliases.is_empty() {
        return None;
    }
    let mut addresses = Vec::new();
    for candidate in aliases {
        for address in &candidate.addresses {
            if !addresses.contains(address) {
                addresses.push(*address);
            }
        }
    }
    Some(OutboundPeer {
        discovery_id: id.to_owned(),
        addresses,
    })
}

impl Candidate {
    fn prefer(&mut self, address: SocketAddr) {
        if let Some(index) = self.addresses.iter().position(|value| *value == address) {
            self.addresses.swap(0, index);
        }
    }

    // A failed liveness probe must not destroy the endpoint needed to retry.
    fn record_probe(&mut self, success: bool) -> bool {
        let recovered = success && !self.reachable;
        self.failed_probes = if success {
            0
        } else {
            self.failed_probes.saturating_add(1)
        };
        if success || self.failed_probes >= 2 {
            self.reachable = success;
        }
        recovered
    }
}

#[derive(Default)]
struct Shared {
    enabled: bool,
    error: Option<String>,
    candidates: BTreeMap<String, Candidate>,
}

struct Runtime {
    daemon: ServiceDaemon,
    fullname: String,
    stop: Arc<AtomicBool>,
    workers: Vec<thread::JoinHandle<()>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSnapshot {
    enabled: bool,
    #[serde(rename = "commandConsent")]
    command_consent: bool,
    error: Option<String>,
    nearby: Vec<NearbyDevice>,
    pairing: PairingSnapshot,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NearbyDevice {
    id: String,
    name: String,
    platform: String,
    // This is intentionally not a trust or authentication state.
    status: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferTarget {
    pub device_id: String,
    pub platform: String,
    pub addresses: Vec<String>,
}

fn bind_device_listener(previous: u16) -> std::io::Result<TcpListener> {
    let dual = |port| {
        use socket2::{Domain, Socket, Type};
        let socket = Socket::new(Domain::IPV6, Type::STREAM, None)?;
        socket.set_only_v6(false)?;
        socket.bind(&SocketAddr::from(([0u16; 8], port)).into())?;
        socket.listen(128)?;
        Ok::<TcpListener, std::io::Error>(socket.into())
    };
    let port = if previous >= 1024 { previous } else { 0 };
    dual(port).or_else(|_| dual(0)).or_else(|_| {
        TcpListener::bind(("0.0.0.0", port)).or_else(|_| TcpListener::bind(("0.0.0.0", 0)))
    })
}

pub struct DeviceManager {
    identity: Result<String, String>,
    name: String,
    settings_file: Option<PathBuf>,
    shared: Arc<Mutex<Shared>>,
    runtime: Mutex<Option<Runtime>>,
    pairing: Result<Arc<PairingCore>, String>,
}

impl DeviceManager {
    #[cfg(windows)]
    pub(crate) fn badge_targets(&self) -> Vec<crate::badge_drop::Target> {
        if !self.is_enabled() { return vec![]; }
        let Ok(core) = &self.pairing else { return vec![] };
        let snapshot = core.snapshot();
        let mut targets = snapshot.paired.into_iter()
            .filter(|p| snapshot.online.contains(&p.id))
            .map(|p| crate::badge_drop::Target {
                name: p.remark.map(|r| format!("{r} ({})", p.name)).unwrap_or(p.name),
                intimate: p.relationship == crate::device_pairing::Relationship::Intimate,
                platform: p.platform, id: p.id,
            }).collect::<Vec<_>>();
        targets.sort_by_key(|p| (!p.intimate, p.name.clone()));
        targets
    }

    pub fn island_values(&self) -> qing_island::DeviceValues {
        let enabled = self.shared.lock().unwrap_or_else(|e| e.into_inner()).enabled;
        match &self.pairing {
            Ok(core) if enabled => core.island_values(),
            _ => Default::default(),
        }
    }

    pub(crate) fn remote_control(&self, peer_id: &str, quality: &str, setup: &crate::device_pairing::remote::Setup) -> Result<(), String> {
        let core = self.pairing.as_ref().map_err(Clone::clone)?;
        let record = core.snapshot().paired.into_iter().find(|p| p.id == peer_id && p.platform == "android" &&
            p.relationship == crate::device_pairing::Relationship::Intimate).ok_or("仅支持亲密 Android 设备")?;
        let stop = self.runtime.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
            .map(|runtime| Arc::clone(&runtime.stop)).ok_or("请先开启附近发现。")?;
        let peer = merged_peer(&self.shared.lock().unwrap_or_else(|e| e.into_inner()).candidates, &record.discovery_id)
            .ok_or("设备暂不可用。")?;
        core.start_remote(peer, peer_id, &stop, quality, setup)
    }

    pub(crate) fn query_command(&self, peer_id: &str, request: &device_commands::Request) -> Result<device_commands::Response, String> {
        let core = self.pairing.as_ref().map_err(Clone::clone)?;
        let record = core.snapshot().paired.into_iter().find(|peer| peer.id == peer_id)
            .ok_or("所选设备尚未配对。")?;
        let stop = self.runtime.lock().unwrap_or_else(|error| error.into_inner()).as_ref()
            .map(|runtime| Arc::clone(&runtime.stop)).ok_or("请先开启附近发现。")?;
        let peer = merged_peer(&self.shared.lock().unwrap_or_else(|error| error.into_inner()).candidates, &record.discovery_id)
            .ok_or("设备指令端点暂不可用。")?;
        core.query_command(peer, peer_id, request, &stop)
    }
    pub(crate) fn transfer_identity(&self) -> (&str, Option<String>) {
        (&self.name, self.identity.as_ref().ok().cloned())
    }

    pub fn is_enabled(&self) -> bool {
        self.shared
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .enabled
    }

    pub fn take_notifications(&self) -> Vec<ForwardedNotification> {
        self.pairing
            .as_ref()
            .map(|core| core.take_notifications())
            .unwrap_or_default()
    }
    pub fn new(profile: Option<&Path>) -> Self {
        let identity = profile
            .ok_or_else(|| "设备数据目录不可用。".to_string())
            .and_then(load_or_create_identity);
        let name = std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_else(|_| "QingToolbox".to_string());
        let name = safe_name(&name);
        let pairing = match (profile, identity.as_ref()) {
            (Some(profile), Ok(id)) => PairingCore::new(profile, id, &name),
            _ => Err("设备配对身份不可用。".to_string()),
        };
        Self {
            identity,
            name,
            settings_file: profile.map(|root| root.join("Devices").join("discovery-enabled")),
            shared: Arc::new(Mutex::new(Shared::default())),
            runtime: Mutex::new(None),
            pairing,
        }
    }

    pub fn snapshot(&self) -> DeviceSnapshot {
        let shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let mut nearby = shared
            .candidates
            .values()
            .filter(|candidate| candidate.reachable)
            .map(|candidate| NearbyDevice {
                id: candidate.id.clone(),
                name: candidate.name.clone(),
                platform: candidate.platform.clone(),
                status: "Unverified",
            })
            .collect::<Vec<_>>();
        nearby.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        DeviceSnapshot {
            enabled: shared.enabled,
            command_consent: self.settings_file.as_ref().is_some_and(|file|
                device_commands::enabled(&file.with_file_name("allow-device-commands"))),
            error: shared
                .error
                .clone()
                .or_else(|| self.identity.as_ref().err().cloned()),
            nearby,
            pairing: match &self.pairing {
                Ok(core) => core.snapshot(),
                Err(error) => PairingSnapshot::unavailable(error.clone()),
            },
        }
    }

    pub fn request_pairing(&self, device_id: &str) -> Result<(), String> {
        let core = self.pairing.as_ref().map_err(Clone::clone)?;
        let runtime = self
            .runtime
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let active = runtime.as_ref().ok_or("请先开启附近发现。")?;
        let peer = merged_peer(
            &self
                .shared
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .candidates,
            device_id,
        )
        .ok_or("附近设备已离线，请刷新后重试。")?;
        core.begin_outbound(peer, Arc::clone(&active.stop))
    }

    pub fn transfer_target(&self, peer_id: &str) -> Result<TransferTarget, String> {
        let pairing = self.pairing.as_ref().map_err(Clone::clone)?.snapshot();
        let peer = pairing
            .paired
            .iter()
            .find(|peer| peer.id == peer_id)
            .ok_or("设备未配对。")?;
        if !pairing.online.iter().any(|id| id == peer_id) {
            diag::record(
                L::Warning,
                E::TransferFailed,
                R::AuthNotFresh,
                Some(peer_id),
                None,
                true,
            );
            return Err("设备当前不在线。".to_string());
        }
        let shared = self
            .shared
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let candidates = shared
            .candidates
            .iter()
            .filter(|(_, candidate)| candidate.platform == peer.platform)
            .map(|(key, candidate)| (key.clone(), candidate.clone()))
            .collect();
        let target = merged_peer(&candidates, &peer.discovery_id).ok_or_else(|| {
            diag::record(
                L::Warning,
                E::TransferFailed,
                R::NoEndpoint,
                Some(peer_id),
                None,
                true,
            );
            "设备传输端点暂不可用。"
        })?;
        let target = self
            .pairing
            .as_ref()
            .map_err(Clone::clone)?
            .prioritize_peer(target);
        let mut addresses = Vec::new();
        for address in target.addresses {
            let ip = address.ip().to_string();
            if !addresses.contains(&ip) {
                addresses.push(ip);
            }
        }
        Ok(TransferTarget {
            device_id: peer.discovery_id.clone(),
            platform: peer.platform.clone(),
            addresses,
        })
    }

    /// Resolve an incoming legacy transfer socket against an authenticated,
    /// currently discoverable paired device. A name alone is never sufficient.
    pub fn paired_transfer_peer(
        &self,
        platform: &str,
        device_id: Option<&str>,
        addresses: &[String],
    ) -> Option<(String, String)> {
        let pairing = self.pairing.as_ref().ok()?.snapshot();
        let matches = pairing
            .paired
            .iter()
            .filter(|peer| {
                peer.platform == platform
                    && pairing.online.iter().any(|id| id == &peer.id)
                    && (device_id.is_some_and(|id| id.eq_ignore_ascii_case(&peer.discovery_id))
                        || device_id.is_none()
                            && self.transfer_target(&peer.id).is_ok_and(|target| {
                                target.addresses.iter().any(|address| {
                                    addresses.iter().any(|incoming| same_ip(address, incoming))
                                })
                            }))
            })
            .collect::<Vec<_>>();
        if matches.len() != 1 {
            if !platform.is_empty() {
                let known = pairing.paired.iter().find(|peer| {
                    peer.platform == platform
                        && device_id.is_some_and(|id| id.eq_ignore_ascii_case(&peer.discovery_id))
                });
                diag::record(
                    L::Warning,
                    E::TransferRejected,
                    if known.is_some_and(|peer| !pairing.online.contains(&peer.id)) {
                        R::AuthNotFresh
                    } else {
                        R::IdentityMismatch
                    },
                    known.map(|peer| peer.id.as_str()),
                    None,
                    true,
                );
            }
            return None;
        }
        Some((matches[0].id.clone(), matches[0].name.clone()))
    }

    pub fn decide_pairing(&self, session_id: &str, approve: bool) -> Result<(), String> {
        self.pairing
            .as_ref()
            .map_err(Clone::clone)?
            .decide(session_id, approve)
    }

    pub fn acknowledge_notice(&self, notice_id: &str) {
        if let Ok(core) = &self.pairing {
            core.acknowledge_notice(notice_id);
        }
    }

    pub fn set_clipboard(&self, id: &str, enabled: bool) -> Result<(), String> {
        self.pairing.as_ref().map_err(Clone::clone)?.set_clipboard(id, enabled)
    }

    pub fn watch_clipboard(&self, hwnd: usize) {
        let Ok(core) = &self.pairing else { return };
        let shared = self.shared.clone();
        let core = core.clone();
        crate::device_pairing::clipboard::watch(hwnd, core, move |discovery_id| {
            let state = shared.lock().unwrap_or_else(|e|e.into_inner());
            if !state.enabled { return None; }
            merged_peer(&state.candidates, discovery_id)
        });
    }

    pub fn set_auto_desktop(&self, peer_id: &str, enabled: bool) -> Result<(), String> {
        self.pairing.as_ref().map_err(Clone::clone)?.set_auto_desktop(peer_id, enabled)
    }

    pub fn set_remark(&self, peer_id: &str, remark: &str) -> Result<(), String> {
        self.pairing
            .as_ref()
            .map_err(Clone::clone)?
            .set_remark(peer_id, remark)
    }

    pub fn set_relationship(&self, peer_id: &str, intimate: bool) -> Result<(), String> {
        self.request_action(
            peer_id,
            if intimate {
                DeviceAction::Upgrade
            } else {
                DeviceAction::Demote
            },
        )
    }

    pub fn revoke_pairing(&self, peer_id: &str) -> Result<(), String> {
        self.request_action(peer_id, DeviceAction::Disconnect)
    }

    pub fn decide_action(&self, session_id: &str, approve: bool) -> Result<(), String> {
        self.pairing
            .as_ref()
            .map_err(Clone::clone)?
            .decide_action(session_id, approve)
    }

    fn request_action(&self, peer_id: &str, action: DeviceAction) -> Result<(), String> {
        let core = self.pairing.as_ref().map_err(Clone::clone)?;
        let peer = core
            .snapshot()
            .paired
            .into_iter()
            .find(|record| record.id == peer_id)
            .ok_or("设备未配对。")?;
        let runtime = self
            .runtime
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let target = merged_peer(
            &self
                .shared
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .candidates,
            &peer.discovery_id,
        );
        let Some(active) = runtime.as_ref() else {
            return if action == DeviceAction::Disconnect {
                core.revoke_offline(peer_id)
            } else {
                Err("设备发现未开启。".to_string())
            };
        };
        let Some(target) = target else {
            return if action == DeviceAction::Disconnect {
                core.revoke_offline(peer_id)
            } else {
                Err("对方目前不在线。".to_string())
            };
        };
        core.request_action(peer_id, target, action, Arc::clone(&active.stop))
    }

    pub fn set_enabled(&self, enabled: bool) -> DeviceSnapshot {
        let save_error = self
            .settings_file
            .as_ref()
            .and_then(|file| fs::write(file, if enabled { b"1" } else { b"0" }).err());
        if enabled {
            self.start();
        } else {
            self.stop();
        }
        if let Some(error) = save_error {
            self.shared.lock().unwrap_or_else(|e| e.into_inner()).error =
                Some(format!("无法保存设备发现设置：{error}"));
        }
        self.snapshot()
    }

    pub fn restore_enabled(&self) {
        let Some(file) = &self.settings_file else {
            return;
        };
        match fs::read_to_string(file) {
            Ok(value) if value.trim() == "1" => self.start(),
            Ok(value) if value.trim() == "0" => {}
            Ok(_) => {
                self.shared.lock().unwrap_or_else(|e| e.into_inner()).error =
                    Some("设备发现设置无效。".to_string())
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                self.shared.lock().unwrap_or_else(|e| e.into_inner()).error =
                    Some(format!("无法读取设备发现设置：{error}"))
            }
        }
    }

    fn start(&self) {
        let mut runtime = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        if runtime.is_some() {
            return;
        }
        let result = self.start_inner();
        match result {
            Ok(active) => {
                diag::record(
                    L::Information,
                    E::DiscoveryStarted,
                    R::None,
                    None,
                    None,
                    false,
                );
                *runtime = Some(active);
                let mut shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                shared.enabled = true;
                shared.error = None;
            }
            Err(error) => {
                diag::record(
                    L::Warning,
                    E::DiscoveryStopped,
                    diag::failure_reason(&error),
                    None,
                    None,
                    false,
                );
                let mut shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                shared.enabled = false;
                shared.error = Some(error);
                shared.candidates.clear();
            }
        }
    }

    fn start_inner(&self) -> Result<Runtime, String> {
        let id = self.identity.as_ref().map_err(Clone::clone)?;
        let cache = self.settings_file.as_ref().map(|p| p.with_file_name("listener-port"));
        let previous = cache.as_ref().and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| s.trim().parse().ok()).unwrap_or(0);
        let listener = bind_device_listener(previous).map_err(|e| format!("无法打开设备发现端口：{e}"))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let daemon = ServiceDaemon::new().map_err(|e| format!("局域网发现不可用：{e}"))?;
        let instance = format!("Qing-{}", &id[..12]);
        let host = format!("{}.local.", instance.to_ascii_lowercase());
        let properties = [
            ("v", PROTOCOL_VERSION),
            ("id", id.as_str()),
            ("name", self.name.as_str()),
            ("pf", "windows"),
        ];
        let service =
            match ServiceInfo::new(SERVICE_TYPE, &instance, &host, "", port, &properties[..]) {
                Ok(service) => service.enable_addr_auto(),
                Err(error) => {
                    let _ = daemon.shutdown();
                    return Err(format!("设备服务创建失败：{error}"));
                }
            };
        let fullname = service.get_fullname().to_string();
        if let Err(error) = daemon.register(service) {
            let _ = daemon.shutdown();
            return Err(format!("设备服务注册失败：{error}"));
        }
        let receiver = match daemon.browse(SERVICE_TYPE) {
            Ok(receiver) => receiver,
            Err(error) => {
                let _ = daemon.unregister(&fullname);
                let _ = daemon.shutdown();
                return Err(format!("设备发现启动失败：{error}"));
            }
        };
        let stop = Arc::new(AtomicBool::new(false));
        let accept_stop = Arc::clone(&stop);
        if listener.local_addr().is_ok_and(|a| a.is_ipv4()) {
            diag::record(L::Warning, E::ListenerIpv4Only, R::None, None, None, false);
        }
        diag::record(L::Information, if port == previous { E::ListenerReused } else { E::ListenerChanged },
            R::None, None, Some(&port.to_string()), false);
        if let Some(path) = cache.filter(|_| port != previous) {
            if let Some(parent) = path.parent() { let _ = fs::create_dir_all(parent); }
            let _ = fs::write(path, port.to_string());
        }
        let accept_id = id.clone();
        let pairing = self.pairing.as_ref().ok().cloned();
        if let Some(core) = &pairing { core.set_listener_port(port); }
        let accept = thread::spawn(move || accept_loop(listener, accept_stop, accept_id, pairing));
        let browse_stop = Arc::clone(&stop);
        let shared = Arc::clone(&self.shared);
        let own_id = id.clone();
        let browse_pairing = self.pairing.as_ref().ok().cloned();
        let browse_daemon = daemon.clone();
        let browse = thread::spawn(move || {
            browse_loop(
                receiver,
                browse_stop,
                shared,
                own_id,
                browse_pairing,
                browse_daemon,
            )
        });
        Ok(Runtime {
            daemon,
            fullname,
            stop,
            workers: vec![accept, browse],
        })
    }

    pub fn stop(&self) {
        let mut runtime = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mut active) = runtime.take() {
            diag::record(
                L::Information,
                E::DiscoveryStopped,
                R::None,
                None,
                None,
                false,
            );
            active.stop.store(true, Ordering::Release);
            if let Ok(core) = &self.pairing {
                core.cancel_pending();
            }
            let _ = active.daemon.unregister(&active.fullname);
            let _ = active.daemon.shutdown();
            for worker in active.workers.drain(..) {
                let _ = worker.join();
            }
        }
        let mut shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        shared.enabled = false;
        shared.error = None;
        shared.candidates.clear();
    }
}

fn load_or_create_identity(profile: &Path) -> Result<String, String> {
    let directory = profile.join("Devices");
    fs::create_dir_all(&directory).map_err(|e| format!("无法创建设备数据目录：{e}"))?;
    let file = directory.join("discovery-id");
    if let Ok(value) = fs::read_to_string(&file) {
        let id = value.trim();
        if valid_id(id) {
            return Ok(id.to_ascii_lowercase());
        }
        return Err("设备发现身份文件无效，请手动检查数据目录。".to_string());
    }
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| format!("无法生成设备标识：{e}"))?;
    let id = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    // create_new prevents another process using the same profile from
    // silently replacing the first instance's identifier.
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&file)
    {
        Ok(mut handle) => handle
            .write_all(id.as_bytes())
            .map_err(|e| e.to_string())
            .map(|_| id),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            let existing = fs::read_to_string(&file).map_err(|e| e.to_string())?;
            let existing = existing.trim();
            if valid_id(existing) {
                Ok(existing.to_ascii_lowercase())
            } else {
                Err("设备发现身份文件无效。".to_string())
            }
        }
        Err(error) => Err(format!("无法保存设备标识：{error}")),
    }
}

fn valid_id(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn same_ip(first: &str, second: &str) -> bool {
    let parse = |value: &str| {
        value
            .split('%')
            .next()
            .and_then(|raw| raw.parse::<IpAddr>().ok())
    };
    match (parse(first), parse(second)) {
        (Some(IpAddr::V6(value)), Some(other)) if value.to_ipv4_mapped().is_some() => {
            Some(IpAddr::V4(value.to_ipv4_mapped().unwrap())) == Some(other)
        }
        (Some(first), Some(IpAddr::V6(value))) if value.to_ipv4_mapped().is_some() => {
            Some(first) == Some(IpAddr::V4(value.to_ipv4_mapped().unwrap()))
        }
        (Some(first), Some(second)) => first == second,
        _ => false,
    }
}

fn safe_name(value: &str) -> String {
    let name = value
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect::<String>();
    if name.is_empty() {
        "QingToolbox".to_string()
    } else {
        name
    }
}

fn parse_candidate(info: &ResolvedService, own_id: &str) -> Option<Candidate> {
    if info.get_property_val_str("v")? != PROTOCOL_VERSION {
        return None;
    }
    let id = info.get_property_val_str("id")?.to_ascii_lowercase();
    if !valid_id(&id) || id == own_id {
        return None;
    }
    let platform = info.get_property_val_str("pf")?;
    if platform != "windows" && platform != "android" {
        return None;
    }
    let name = safe_name(info.get_property_val_str("name")?);
    let addresses = info
        .get_addresses()
        .iter()
        .filter_map(|address| match address {
            ScopedIp::V4(v4) => Some(SocketAddr::new(IpAddr::V4(*v4.addr()), info.get_port())),
            ScopedIp::V6(v6) => Some(SocketAddr::V6(SocketAddrV6::new(
                *v6.addr(),
                info.get_port(),
                0,
                v6.scope_id().index,
            ))),
            _ => None,
        })
        .filter(|address| !address.ip().is_unspecified() && !address.ip().is_multicast())
        .take(8)
        .collect::<Vec<_>>();
    if addresses.is_empty() || info.get_port() == 0 {
        return None;
    }
    Some(Candidate {
        id,
        name,
        platform: platform.to_string(),
        service_name: info.get_fullname().to_ascii_lowercase(),
        addresses,
        reachable: false,
        failed_probes: 0,
        lost_at: None,
        resolved_at: Instant::now(),
    })
}

/// CLI shares the installed identity but only browses. It does not advertise a
/// second host or start another instance of the device listener.
pub(crate) fn command_cli(args: &[String]) -> Result<serde_json::Value, String> {
    use serde_json::{json, to_value};
    if args == ["schema"] {
        return Ok(device_commands::cli_schema());
    }
    let profile = crate::paths::user_data_root().ok_or("设备数据目录不可用。")?;
    let directory = profile.join("Devices");
    if !directory.join("pairing-key.dpapi").is_file() || !directory.join("paired.json").is_file() {
        return Err("请先在工具箱配对设备。".into());
    }
    let id = fs::read_to_string(directory.join("discovery-id")).map_err(|e| e.to_string())?;
    let id = id.trim();
    if !valid_id(id) { return Err("设备标识无效。".into()); }
    let name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "QingToolbox".into());
    let core = PairingCore::new(&profile, id, &name)?;
    if args == ["list"] {
        return Ok(json!({"devices":core.snapshot().paired}));
    }
    let [peer_id, method, tail @ ..] = args else {
        return Err("用法：qing-device schema、qing-device list 或 qing-device <设备 ID> <指令> [参数]".into());
    };
    if tail.len() > 1 { return Err("设备指令参数过多。".into()); }
    let parameter = tail.first();
    let install_path = if method == device_commands::APK_INSTALL {
        Some(Path::new(parameter.ok_or("请提供本地 APK 路径。")?))
    } else {
        None
    };
    let request = if install_path.is_none() {
        let (offset, package_name) = if method == "android.app.open" {
            (None, parameter)
        } else {
            (parameter.map(|arg| arg.parse::<u16>()).transpose().map_err(|_| "偏移无效。")?, None)
        };
        let request: device_commands::Request = serde_json::from_value(json!({"version":1,"method":method,"offset":offset,"packageName":package_name}))
            .map_err(|_| "未知的设备指令。")?;
        request.validate().map_err(str::to_owned)?;
        Some(request)
    } else {
        None
    };
    let record = core.snapshot().paired.into_iter().find(|record| record.id == *peer_id)
        .ok_or("未找到已配对设备 ID。")?;
    if install_path.is_some() && (record.platform != "android" || record.relationship != crate::device_pairing::Relationship::Intimate) {
        return Err("APK 安装只支持已设为亲密设备的 Android 手机。".into());
    }
    let mdns = ServiceDaemon::new().map_err(|e| e.to_string())?;
    let result = (|| {
        let receiver = mdns.browse(SERVICE_TYPE).map_err(|e| e.to_string())?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while let Ok(event) = receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            if let ServiceEvent::ServiceResolved(info) = event {
                if let Some(candidate) = parse_candidate(&info, id).filter(|candidate|
                    candidate.id == record.discovery_id && candidate.platform == record.platform) {
                    let peer = OutboundPeer { discovery_id: candidate.id, addresses: candidate.addresses };
                    let stop = AtomicBool::new(false);
                    let answer = match (request.as_ref(), install_path) {
                        (Some(request), _) => core.query_command(peer, peer_id, request, &stop),
                        (None, Some(path)) => core.install_apk(peer, peer_id, path, &stop),
                        (None, None) => unreachable!("CLI operation validated above"),
                    }?;
                    return to_value(answer).map_err(|e| e.to_string());
                }
            }
            if Instant::now() >= deadline { break; }
        }
        Err("局域网内未发现该设备。".into())
    })();
    let _ = mdns.shutdown();
    result
}

fn browse_loop(
    mut receiver: mdns_sd::Receiver<ServiceEvent>,
    stop: Arc<AtomicBool>,
    shared: Arc<Mutex<Shared>>,
    own_id: String,
    pairing: Option<Arc<PairingCore>>,
    daemon: ServiceDaemon,
) {
    let mut last_recheck = Instant::now();
    let mut last_recovery_check = Instant::now();
    let mut recovery = DiscoveryRecovery::default();
    while !stop.load(Ordering::Acquire) {
        match receiver.recv_timeout(Duration::from_millis(300)) {
            Ok(ServiceEvent::ServiceResolved(info)) => {
                if let Some(candidate) = parse_candidate(&info, &own_id) {
                    diag::record(
                        L::Information,
                        E::EndpointResolved,
                        R::None,
                        Some(&candidate.id),
                        None,
                        true,
                    );
                    // Publish endpoints and authenticate immediately. Slow QDB probes must not
                    // block new mDNS resolutions or the first authenticated management request.
                    let stored = {
                        let mut state = shared.lock().unwrap_or_else(|e| e.into_inner());
                        if state.candidates.len() < MAX_CANDIDATES
                            || state.candidates.contains_key(&candidate.service_name)
                        {
                            state
                                .candidates
                                .insert(candidate.service_name.clone(), candidate.clone());
                            true
                        } else {
                            false
                        }
                    };
                    if stored {
                        if let Some(core) = &pairing {
                            let peer = merged_peer(
                                &shared.lock().unwrap_or_else(|e| e.into_inner()).candidates,
                                &candidate.id,
                            );
                            if let Some(peer) = peer {
                                core.retry_tombstone(peer.clone(), Arc::clone(&stop));
                                core.refresh_online(peer, Arc::clone(&stop), true);
                            }
                        }
                    }
                }
            }
            Ok(ServiceEvent::ServiceRemoved(_, fullname)) => {
                let trusted = pairing
                    .as_ref()
                    .map(|core| core.snapshot().paired)
                    .unwrap_or_default();
                let mut state = shared.lock().unwrap_or_else(|e| e.into_inner());
                let key = fullname.to_ascii_lowercase();
                if let Some(candidate) = state.candidates.get_mut(&key) {
                    diag::record(
                        L::Information,
                        E::EndpointLost,
                        R::None,
                        Some(&candidate.id),
                        None,
                        false,
                    );
                    if trusted.iter().any(|peer| peer.discovery_id == candidate.id) {
                        // A DNS goodbye/cache expiry is not an authenticated disconnect.
                        // Keep only paired endpoints briefly so probes can recover them.
                        candidate.reachable = false;
                        candidate.lost_at.get_or_insert_with(Instant::now);
                    } else {
                        state.candidates.remove(&key);
                    }
                }
            }
            Err(mdns_sd::RecvTimeoutError::Timeout) => {}
            Err(_) => {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
            _ => {}
        }
        if let Some(core) = &pairing {
            for (record, addr) in core.take_reverse_routes() {
                let key = format!("reverse:{}", record.id);
                let mut state = shared.lock().unwrap_or_else(|e| e.into_inner());
                if state.candidates.len() >= MAX_CANDIDATES && !state.candidates.contains_key(&key) { continue; }
                let changed = state.candidates.get(&key).map_or(true, |c| c.addresses != [addr]);
                let now = Instant::now();
                if !changed {
                    if let Some(old) = state.candidates.get_mut(&key) { old.resolved_at = now; }
                    continue;
                }
                state.candidates.insert(key.clone(), Candidate {
                    id: record.discovery_id.clone(), name: record.name, platform: record.platform,
                    service_name: key, addresses: vec![addr], reachable: false, failed_probes: 0,
                    lost_at: Some(now), resolved_at: now,
                });
                drop(state);
                diag::record(L::Information, E::EndpointResolved, R::None, Some(&record.discovery_id), Some("reverse-ping"), false);
                core.refresh_online(OutboundPeer { discovery_id: record.discovery_id, addresses: vec![addr] }, Arc::clone(&stop), true);
            }
        }
        if last_recovery_check.elapsed() >= Duration::from_secs(5) {
            let mut retry_peers = Vec::new();
            if let Some(core) = &pairing {
                let snapshot = core.snapshot();
                let authenticated = core.authenticated_times();
                let peers = {
                    let state = shared.lock().unwrap_or_else(|e| e.into_inner());
                    snapshot
                        .paired
                        .iter()
                        .map(|peer| PeerHealth {
                            key: peer.id.clone(),
                            missing: !snapshot.online.contains(&peer.id)
                                || !state
                                    .candidates
                                    .values()
                                    .any(|candidate| candidate.id == peer.discovery_id),
                            authenticated_at: authenticated.get(&peer.id).copied(),
                        })
                        .collect::<Vec<_>>()
                };
                let failed = core.take_endpoint_refresh_requests();
                retry_peers = recovery.poll(Instant::now(), &peers, &failed);
                for key in &retry_peers {
                    diag::record(
                        L::Information,
                        E::DiscoveryPeerRetry,
                        if failed.contains(key) {
                            R::Network
                        } else {
                            R::NoEndpoint
                        },
                        Some(key),
                        None,
                        false,
                    );
                }
            }
            if !retry_peers.is_empty() {
                // Refresh only the DNS browse subscription, never trust, listeners or transfers.
                let _ = daemon.stop_browse(SERVICE_TYPE);
                match daemon.browse(SERVICE_TYPE) {
                    Ok(next) => {
                        receiver = next;
                        diag::record(
                            L::Information,
                            E::DiscoveryRefresh,
                            R::NoEndpoint,
                            None,
                            None,
                            true,
                        );
                    }
                    Err(_) => diag::record(
                        L::Warning,
                        E::DiscoveryRefresh,
                        R::Network,
                        None,
                        None,
                        true,
                    ),
                }
            }
            last_recovery_check = Instant::now();
        }
        if last_recheck.elapsed() >= RECHECK_INTERVAL {
            shared
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .candidates
                .retain(|_, candidate| {
                    if candidate.service_name.starts_with("reverse:") {
                        return candidate.resolved_at.elapsed() < LOST_ENDPOINT_GRACE;
                    }
                    let keep = candidate
                        .lost_at
                        .map_or(true, |time| time.elapsed() < LOST_ENDPOINT_GRACE);
                    if !keep {
                        diag::record(
                            L::Information,
                            E::EndpointLost,
                            R::EndpointExpired,
                            Some(&candidate.id),
                            None,
                            true,
                        );
                    }
                    keep
                });
            // Re-probe because mDNS goodbye/removal events are not guaranteed.
            // Never hold the state lock during network I/O.
            let candidates = shared
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .candidates
                .clone();
            let ids = candidates
                .values()
                .map(|candidate| candidate.id.clone())
                .collect::<std::collections::BTreeSet<_>>();
            for id in ids {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let mut peer = merged_peer(&candidates, &id).expect("known peer");
                if let Some(core) = &pairing {
                    peer = core.prioritize_peer(peer);
                }
                let mut candidate = candidates
                    .values()
                    .find(|candidate| candidate.id == id)
                    .unwrap()
                    .clone();
                candidate.addresses = peer.addresses.clone();
                let confirmed = probe(&candidate);
                let success = confirmed.is_some();
                if !success {
                    diag::record(
                        L::Warning,
                        E::ProbeFailed,
                        R::Network,
                        Some(&candidate.id),
                        None,
                        true,
                    );
                }
                let recovered = {
                    let mut state = shared.lock().unwrap_or_else(|e| e.into_inner());
                    let mut recovered = false;
                    for cached in state
                        .candidates
                        .values_mut()
                        .filter(|cached| cached.id == id)
                    {
                        let live =
                            confirmed.is_some_and(|address| cached.addresses.contains(&address));
                        if let Some(address) = confirmed {
                            cached.prefer(address);
                        }
                        recovered |= cached.record_probe(live);
                    }
                    recovered
                };
                if let Some(core) = &pairing {
                    core.retry_tombstone(peer.clone(), Arc::clone(&stop));
                    if let Some(address) = confirmed {
                        if let Some(index) =
                            peer.addresses.iter().position(|value| *value == address)
                        {
                            peer.addresses.swap(0, index);
                        }
                    }
                    if recovered {
                        core.refresh_online(peer, Arc::clone(&stop), true);
                    } else {
                        core.probe_online(peer, Arc::clone(&stop));
                    }
                }
            }
            last_recheck = Instant::now();
        }
    }
    if !stop.load(Ordering::Acquire) {
        let mut state = shared.lock().unwrap_or_else(|e| e.into_inner());
        state.error = Some("附近设备发现已中断，请关闭后重试。".to_string());
        state.candidates.clear();
    }
}

#[test]
fn listener_reuses_available_port_and_handles_conflicts() {
    let first = bind_device_listener(0).unwrap();
    let port = first.local_addr().unwrap().port();
    let other = bind_device_listener(port).unwrap();
    assert_ne!(other.local_addr().unwrap().port(), port);
    drop(first);
    let listener = bind_device_listener(port).unwrap();
    assert_eq!(listener.local_addr().unwrap().port(), port);
    for addr in ["127.0.0.1", "::1"] {
        if addr == "::1" && listener.local_addr().unwrap().is_ipv4() { continue; }
        let _client = TcpStream::connect((addr, port)).unwrap();
        assert!(listener.accept().unwrap().1.ip().to_canonical().is_loopback());
    }
}

fn accept_loop(
    listener: TcpListener,
    stop: Arc<AtomicBool>,
    own_id: String,
    pairing: Option<Arc<PairingCore>>,
) {
    let id = decode_id(&own_id).expect("validated local discovery identifier");
    while !stop.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((mut stream, _)) => {
                // On Windows an accepted socket can inherit the listener's
                // nonblocking mode. Pairing uses bounded blocking frame I/O.
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(PROBE_TIMEOUT));
                let _ = stream.set_write_timeout(Some(PROBE_TIMEOUT));
                let mut marker = [0u8; 4];
                if stream.read_exact(&mut marker).is_ok() {
                    if &marker == b"QDB1" {
                        let mut nonce = [0u8; 16];
                        if stream.read_exact(&mut nonce).is_ok() {
                            let mut answer = [0u8; 36];
                            answer[..4].copy_from_slice(b"QDA1");
                            answer[4..20].copy_from_slice(&nonce);
                            answer[20..].copy_from_slice(&id);
                            let _ = stream.write_all(&answer);
                        }
                    } else if &marker == b"QDP1" {
                        if let Some(core) = &pairing {
                            core.accept(stream, Arc::clone(&stop));
                        }
                    } else if &marker == b"QDM1" {
                        if let Some(core) = &pairing {
                            core.accept_action(stream, Arc::clone(&stop));
                        }
                    } else if &marker == device_commands::MARKER {
                        if let Some(core) = &pairing {
                            core.accept_command(stream, Arc::clone(&stop));
                        }
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(40))
            }
            Err(_) => break,
        }
    }
}

fn probe(candidate: &Candidate) -> Option<SocketAddr> {
    let expected_id = decode_id(&candidate.id)?;
    for socket in &candidate.addresses {
        let Ok(mut stream) = TcpStream::connect_timeout(socket, PROBE_TIMEOUT) else {
            continue;
        };
        let _ = stream.set_read_timeout(Some(PROBE_TIMEOUT));
        let _ = stream.set_write_timeout(Some(PROBE_TIMEOUT));
        let mut nonce = [0u8; 16];
        if getrandom::fill(&mut nonce).is_err() {
            return None;
        }
        let mut request = [0u8; 20];
        request[..4].copy_from_slice(b"QDB1");
        request[4..].copy_from_slice(&nonce);
        let mut answer = [0u8; 36];
        if stream.write_all(&request).is_ok()
            && stream.read_exact(&mut answer).is_ok()
            && &answer[..4] == b"QDA1"
            && answer[4..20] == nonce
            && answer[20..] == expected_id
        {
            return Some(*socket);
        }
    }
    None
}

fn decode_id(value: &str) -> Option<[u8; 16]> {
    if !valid_id(value) {
        return None;
    }
    let mut bytes = [0u8; 16];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_merge_ports_and_prefer_new_resolution_without_mixing_devices() {
        let make = |name: &str, id: &str, address: &str, age| Candidate {
            id: id.into(),
            name: "test".into(),
            platform: "android".into(),
            service_name: name.into(),
            addresses: vec![address.parse().unwrap()],
            reachable: false,
            failed_probes: 0,
            lost_at: None,
            resolved_at: Instant::now() - age,
        };
        let candidates = BTreeMap::from([
            (
                "a-old".into(),
                make("a-old", "one", "127.0.0.1:4000", Duration::from_secs(60)),
            ),
            (
                "b-current".into(),
                make("b-current", "one", "127.0.0.1:5000", Duration::ZERO),
            ),
            (
                "c-duplicate".into(),
                make("c-duplicate", "one", "127.0.0.1:5000", Duration::ZERO),
            ),
            (
                "other".into(),
                make("other", "two", "127.0.0.1:6000", Duration::ZERO),
            ),
        ]);
        let peer = merged_peer(&candidates, "one").unwrap();
        assert_eq!(
            peer.addresses,
            vec![
                "127.0.0.1:5000".parse::<SocketAddr>().unwrap(),
                "127.0.0.1:4000".parse().unwrap()
            ]
        );
        assert!(merged_peer(&candidates, "missing").is_none());
    }

    #[test]
    fn two_isolated_local_peers_probe_and_disappear_when_stopped() {
        let first_id = "0123456789abcdef0123456789abcdef".to_string();
        let second_id = "fedcba9876543210fedcba9876543210".to_string();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker = thread::spawn(move || accept_loop(listener, worker_stop, second_id, None));
        let candidate = Candidate {
            id: "fedcba9876543210fedcba9876543210".to_string(),
            name: "Second test device".to_string(),
            platform: "windows".to_string(),
            service_name: "test".to_string(),
            addresses: vec![SocketAddr::new("127.0.0.1".parse().unwrap(), port)],
            reachable: false,
            failed_probes: 0,
            lost_at: None,
            resolved_at: Instant::now(),
        };
        assert_ne!(first_id, candidate.id);
        assert!(probe(&candidate).is_some());
        let mut fake = candidate.clone();
        fake.id = first_id;
        assert!(
            probe(&fake).is_none(),
            "a live port cannot claim another device identity"
        );
        stop.store(true, Ordering::Release);
        worker.join().unwrap();
        assert!(
            probe(&candidate).is_none(),
            "stopped peers must leave discovery"
        );
    }

    #[test]
    fn corrupt_or_missing_identity_never_becomes_trusted() {
        assert!(!valid_id("localhost"));
        assert!(!valid_id("0123456789abcdef0123456789abcdeg"));
        let manager = DeviceManager::new(None);
        assert!(!manager.set_enabled(true).enabled);
        assert!(manager.snapshot().nearby.is_empty());
    }

    #[test]
    fn transient_probe_failure_keeps_endpoint_and_can_recover() {
        let mut candidate = Candidate {
            id: "0123456789abcdef0123456789abcdef".into(),
            name: "test".into(),
            platform: "windows".into(),
            service_name: "test".into(),
            addresses: vec!["127.0.0.1:54321".parse().unwrap()],
            reachable: false,
            failed_probes: 0,
            lost_at: None,
            resolved_at: Instant::now(),
        };
        assert!(candidate.record_probe(true));
        assert!(!candidate.record_probe(false));
        assert!(
            candidate.reachable,
            "one missed probe should not cause flicker"
        );
        candidate.record_probe(false);
        assert!(!candidate.reachable);
        assert_eq!(candidate.addresses.len(), 1, "retry still has an endpoint");
        assert!(candidate.record_probe(true));
        assert!(candidate.reachable);
        assert_eq!(candidate.failed_probes, 0);
        let preferred: SocketAddr = "127.0.0.1:54322".parse().unwrap();
        candidate.addresses.push(preferred);
        candidate.prefer(preferred);
        assert_eq!(candidate.addresses[0], preferred);
        candidate.lost_at = Some(Instant::now());
        candidate.reachable = false;
        assert!(
            candidate.record_probe(true),
            "paired endpoint can recover after DNS loss"
        );
    }

    #[test]
    #[ignore = "requires local multicast support and firewall permission"]
    fn two_device_instances_discover_each_other_on_one_computer() {
        fn isolated(id: &str, name: &str) -> DeviceManager {
            DeviceManager {
                identity: Ok(id.to_string()),
                name: name.to_string(),
                settings_file: None,
                shared: Arc::new(Mutex::new(Shared::default())),
                runtime: Mutex::new(None),
                pairing: Ok(PairingCore::ephemeral(id, name)),
            }
        }
        let first = isolated("0123456789abcdef0123456789abcdef", "Qing test one");
        let second = isolated("fedcba9876543210fedcba9876543210", "Qing test two");
        first.start();
        second.start();
        assert!(first.snapshot().enabled, "{:?}", first.snapshot().error);
        assert!(second.snapshot().enabled, "{:?}", second.snapshot().error);
        let deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < deadline {
            if first.snapshot().nearby.len() == 1 && second.snapshot().nearby.len() == 1 {
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
        assert_eq!(first.snapshot().nearby[0].name, "Qing test two");
        assert_eq!(second.snapshot().nearby[0].name, "Qing test one");
        first
            .request_pairing("fedcba9876543210fedcba9876543210")
            .unwrap();
        let pair_deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < pair_deadline {
            if first.snapshot().pairing.pending.len() == 1
                && second.snapshot().pairing.pending.len() == 1
            {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(
            first.snapshot().pairing.pending.len(),
            1,
            "first pairing error: {:?}; second pairing error: {:?}",
            first.snapshot().pairing.error,
            second.snapshot().pairing.error
        );
        assert_eq!(
            second.snapshot().pairing.pending.len(),
            1,
            "second pairing error: {:?}",
            second.snapshot().pairing.error
        );
        let first_pending = first.snapshot().pairing.pending[0].clone();
        let second_pending = second.snapshot().pairing.pending[0].clone();
        assert_eq!(first_pending.code, second_pending.code);
        first
            .decide_pairing(&first_pending.session_id, true)
            .unwrap();
        assert!(first.snapshot().pairing.paired.is_empty());
        second
            .decide_pairing(&second_pending.session_id, true)
            .unwrap();
        let commit_deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < commit_deadline {
            if first.snapshot().pairing.paired.len() == 1
                && second.snapshot().pairing.paired.len() == 1
            {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(
            first.snapshot().pairing.paired[0].relationship,
            Relationship::Connected
        );
        assert_eq!(
            second.snapshot().pairing.paired[0].relationship,
            Relationship::Connected
        );
        first.stop();
        second.stop();
        assert!(first.snapshot().nearby.is_empty());
        assert!(second.snapshot().nearby.is_empty());
    }
}
