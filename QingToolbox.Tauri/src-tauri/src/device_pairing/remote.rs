use super::*;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
pub(crate) mod console;

const BALANCED: u8 = 5;
mod input;
fn profile_args(profile: u8) -> (&'static str, &'static str, String) {
    let i = usize::from(profile / 4);
    let j = usize::from(profile % 4);
    let mbps = [5, 10, 18, 24][i] * [3, 4, 5, 6][j] / 4;
    (
        ["1280", "1920", "2560", "0"][i],
        ["30", "60", "90", "120"][j],
        format!("{mbps}M"),
    )
}

fn profile_path(records: &Path, key: &str) -> PathBuf {
    records.with_file_name(format!(
        "viewer-{}.json",
        hex(&Sha256::digest(key.as_bytes()))
    ))
}

fn read_profile(path: &Path) -> u8 {
    fs::read(path)
        .ok()
        .and_then(|v| serde_json::from_slice::<u8>(&v).ok())
        .filter(|p| *p < 16)
        .unwrap_or(BALANCED)
}

fn save_profile(path: &Path, value: u8) -> std::io::Result<()> {
    let tmp = path.with_extension("pending");
    fs::write(&tmp, value.to_string())?;
    fs::rename(tmp, path)
}

#[test]
fn viewer_profiles_are_independent_and_bounded() {
    let records = std::env::temp_dir().join("paired.json");
    let a = profile_path(&records, &format!("test-{}", std::process::id()));
    assert_ne!(a, profile_path(&records, "other"));
    for i in 0..16 {
        save_profile(&a, i).unwrap();
        assert_eq!(read_profile(&a), i);
        let _ = profile_args(i);
    }
    assert_eq!(profile_args(5), ("1920", "60", "10M".into()));
    assert_eq!(profile_args(15), ("0", "120", "36M".into()));
    fs::write(&a, "99").unwrap();
    assert_eq!(read_profile(&a), BALANCED);
    fs::remove_file(a).unwrap();
}

fn valid_proof(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}

// adb names duplicate mDNS instances "adb-… (2)". Only the last columns
// are structural; do not split a serial or instance name on its spaces.
const CONNECT: &str = "_adb-tls-connect._tcp";
fn services_for<'a>(
    list: &'a str,
    ip: std::net::IpAddr,
    kind: &str,
) -> impl Iterator<Item = (&'a str, String)> {
    let kind = kind.to_owned();
    list.lines().filter_map(move |line| {
        let (prefix, addr) = line.trim().rsplit_once(char::is_whitespace)?;
        let (name, ty) = prefix.trim_end().rsplit_once(char::is_whitespace)?;
        let name = name.trim();
        let addr = addr.parse::<std::net::SocketAddr>().ok()?;
        (!name.is_empty()
            && ty.trim_end_matches('.') == kind
            && addr.ip() == ip
            && !matches!(addr.port(), 0 | 5555))
        .then(|| (name, addr.to_string()))
    })
}

fn online_serials(devices: &str) -> impl Iterator<Item = &str> {
    devices
        .lines()
        .filter_map(|line| {
            let (serial, state) = line.trim().rsplit_once(char::is_whitespace)?;
            (state == "device").then(|| serial.trim())
        })
}

fn target_ips(socket: SocketAddr, addresses: &[SocketAddr]) -> Vec<std::net::IpAddr> {
    let mut ips = vec![socket.ip()];
    for addr in addresses {
        let ip = addr.ip();
        if !ips.contains(&ip) && !ip.is_unspecified() && !ip.is_loopback() && !ip.is_multicast() {
            ips.push(ip);
        }
    }
    ips
}

fn wireless(serial: &str) -> bool {
    (serial.starts_with("adb-") && serial.ends_with("._adb-tls-connect._tcp"))
        || serial.parse::<SocketAddr>().is_ok_and(|a| !matches!(a.port(), 0 | 5555) && !a.ip().is_loopback())
}

fn has_interface(output: &str, ip: std::net::IpAddr) -> bool {
    output.lines().any(|line| {
        let mut fields = line.split_whitespace();
        matches!(fields.next(), Some("inet" | "inet6"))
            && fields.next().and_then(|cidr| cidr.split('/').next()?.parse().ok()) == Some(ip)
    })
}

fn candidates(devices: &str, services: &str, ip: std::net::IpAddr) -> Vec<String> {
    let online: Vec<_> = online_serials(devices).collect();
    let mut result = Vec::new();
    for (name, _) in services_for(services, ip, CONNECT) {
        let alias = format!("{name}.{CONNECT}");
        if name.starts_with("adb-") && online.contains(&alias.as_str()) && !result.contains(&alias)
        {
            result.push(alias);
        }
    }
    for serial in online {
        if serial
            .parse::<std::net::SocketAddr>()
            .is_ok_and(|addr| addr.ip() == ip && !matches!(addr.port(), 0 | 5555))
        {
            result.push(serial.to_owned());
        }
    }
    result
}

type Slot = (
    String,
    std::sync::mpsc::SyncSender<String>,
    Option<TcpStream>,
);
static SLOT: std::sync::Mutex<Option<Slot>> = std::sync::Mutex::new(None);
pub(crate) struct Setup {
    session: String,
    progress: tauri::ipc::Channel<serde_json::Value>,
    rx: std::sync::mpsc::Receiver<String>,
}
pub(crate) fn input(session: &str, code: String) -> Result<(), String> {
    if let Some(port) = code.strip_prefix("connect:") {
        if !matches!(port.parse::<u16>(), Ok(1024..=65535)) || port.parse::<u16>() == Ok(5555) {
            return Err("请输入无线调试首页的连接端口。".into());
        }
    } else if !code.is_empty() && (code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit())) {
        return Err("请输入六位配对码".into());
    }
    let guard = SLOT.lock().unwrap_or_else(|e| e.into_inner());
    let (_, tx, socket) = guard
        .as_ref()
        .filter(|s| s.0 == session)
        .ok_or("会话已结束")?;
    if code.is_empty() {
        if let Some(s) = socket {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    }
    tx.try_send(code).map_err(|_| "正在配对，请稍候".into())
}
impl Drop for Setup {
    fn drop(&mut self) {
        *SLOT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}
impl Setup {
    pub(crate) fn new(progress: tauri::ipc::Channel<serde_json::Value>) -> Result<Self, String> {
        let mut guard = SLOT.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_some() {
            return Err("已有远控会话".into());
        }
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
        let session = hex(&bytes);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        *guard = Some((session.clone(), tx, None));
        Ok(Self {
            session,
            progress,
            rx,
        })
    }
    fn status(&self, state: &str, qr: &str) {
        let _ = self
            .progress
            .send(serde_json::json!({"session":self.session,"state":state,"qr":qr}));
    }
}

fn service(list: &str, ips: &[std::net::IpAddr], kind: &str, name: Option<&str>) -> Option<String> {
    let mut found = ips.iter().flat_map(|ip| services_for(list, *ip, kind))
        .filter(|(instance, _)| name.is_none_or(|s| s == *instance))
        .map(|(_, addr)| addr);
    let one = found.next()?;
    found.all(|s| s == one).then_some(one)
}

fn adb(dir: &std::path::Path, args: &[&str]) -> Result<String, String> {
    run_adb(dir, args, None)
}
fn run_adb(dir: &std::path::Path, args: &[&str], secret: Option<&str>) -> Result<String, String> {
    let mut child = Command::new(dir.join("adb.exe"))
        .args(args)
        .current_dir(dir)
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut pipe) = child.stdin.take() {
        if let Some(code) = secret {
            let _ = writeln!(pipe, "{code}");
        }
    }
    let start = std::time::Instant::now();
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            if !status.success() {
                return Err("ADB 操作失败，请检查无线调试授权。".into());
            }
            let output = child.wait_with_output().map_err(|e| e.to_string())?;
            return Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned());
        }
        if start.elapsed() > Duration::from_secs(4) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("无线调试响应超时".into());
        }
        std::thread::sleep(Duration::from_millis(35));
    }
}

// Closing the last handle also ends the viewer if the host crashes.
fn viewer_job(child: &std::process::Child) -> std::io::Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::*;
    unsafe {
        let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            std::ptr::addr_of!(limits).cast(),
            std::mem::size_of_val(&limits) as u32,
        ) == 0
            || AssignProcessToJobObject(raw, child.as_raw_handle()) == 0
        {
            return Err(std::io::Error::last_os_error());
        }
        Ok(job)
    }
}

impl PairingCore {
    pub(crate) fn start_remote(
        &self,
        peer: OutboundPeer,
        key: &str,
        stop: &AtomicBool,
        quality: &str,
        setup: &Setup,
    ) -> Result<(), String> {
        let id = peer.discovery_id.clone();
        if quality == "adb-console" {
            setup.status("connecting", "");
        }
        let addresses = peer.addresses.clone();
        let (mut stream, mut transport) = self.connect_command(peer, key, stop, true)?;
        let socket = stream.peer_addr().map_err(|e| e.to_string())?;
        let ip = socket.ip();
        // Discovery addresses are routing hints only. Only this session's proof grants access.
        let ips = target_ips(socket, &addresses);
        let dir = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name("remote-engine");
        if !dir.join("adb.exe").is_file() {
            return Err("缺少 adb.exe".into());
        }
        if quality != "adb-console" && !dir.join("scrcpy.exe").is_file() {
            return Err("缺少 scrcpy 远控组件，请安装包含组件的版本。".into());
        }
        if let Some(slot) = SLOT.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            slot.2 = stream.try_clone().ok();
        }
        setup.status("confirm", "");
        if setup.rx.try_recv().is_ok() {
            return Err("已取消连接".into());
        }
        write_encrypted(&mut stream, &mut transport, b"remote.adb.control.v1")?;
        let answer = read_encrypted_timeout(&mut stream, &mut transport, Duration::from_secs(35))?;
        let token = String::from_utf8_lossy(&answer);
        if !valid_proof(&token) {
            return Err(match token.as_ref() {
                "busy" => "手机已有远控请求。",
                "rejected" => "手机拒绝或确认超时。",
                _ if token.contains("commands_disabled") => "请在手机设备页开启局域网指令。",
                _ => "手机未授权，请更新手机端并保持在前台。",
            }
            .into());
        }
        setup.status("connecting", "");
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
        let password = hex(&bytes);
        let name = format!("studio-{}", &setup.session[..12]);
        let qr = format!("WIFI:T:ADB;S:{name};P:{password};;");
        let started = std::time::Instant::now();
        let mut pending = None;
        let mut shown = false;
        let mut paired_at = None;
        let mut code_at = None;
        let mut failed = BTreeMap::<String, Instant>::new();
        let mut attempted = BTreeMap::<String, Instant>::new();
        let serial = 'connect: loop {
            let paired = paired_at.is_some();
            if pending.is_some()
                && code_at.is_some_and(|at: Instant| at.elapsed() > Duration::from_secs(12))
            {
                pending = None;
                setup.status("noPairPort", &qr);
            }
            if paired_at.is_some_and(|at: Instant| at.elapsed() > Duration::from_secs(15)) {
                return Err("配对已成功，但没有可用的无线调试连接。请重新开关无线调试，再点连接，无需重复扫码。".into());
            }
            if started.elapsed() > Duration::from_secs(120) || stop.load(Ordering::Acquire) {
                return Err("无线连接超时，请重试。".into());
            }
            if let Ok(code) = setup.rx.try_recv() {
                if code.is_empty() {
                    return Err("已取消连接".into());
                }
                if let Some(port) = code.strip_prefix("connect:") {
                    write_encrypted(&mut stream, &mut transport, &[2])?;
                    if read_encrypted_timeout(&mut stream, &mut transport, Duration::from_secs(3))?
                        != b"ok"
                    {
                        return Err("手机已结束授权".into());
                    }
                    failed.clear();
                    let mut addr = ips.iter().find(|a| a.is_ipv4())
                        .map(|a| SocketAddr::new(*a, 0)).unwrap_or(socket);
                    addr.set_port(port.parse().map_err(|_| "连接端口无效")?);
                    let result = adb(&dir, &["connect", &addr.to_string()]);
                    if !result.is_ok_and(|s| {
                        s.starts_with("connected to ") || s.starts_with("already connected to ")
                    }) {
                        setup.status("portFailed", &qr);
                    } else {
                        setup.status("connecting", "");
                        shown = false;
                    }
                    pending = None;
                } else {
                    pending = Some(code);
                    code_at = Some(Instant::now());
                }
            }
            let mut tick = || -> Result<(), String> {
                write_encrypted(&mut stream, &mut transport, &[2])?;
                if read_encrypted_timeout(&mut stream, &mut transport, Duration::from_secs(3))?
                    != b"ok"
                {
                    return Err("请更新手机端".into());
                }
                Ok(())
            };
            tick()?;
            let (services, devices) = thread::scope(|scope| {
                let discovery = scope.spawn(|| adb(&dir, &["mdns", "services"]));
                let devices = adb(&dir, &["devices"]);
                (discovery.join().ok().and_then(Result::ok).unwrap_or_default(), devices)
            });
            let devices = devices?;
            tick()?;
            let mut online: Vec<_> = ips.iter().flat_map(|a| candidates(&devices, &services, *a)).collect();
            failed.retain(|s, at| at.elapsed() < Duration::from_secs(3) && online_serials(&devices).any(|d| d == s));
            online.retain(|s| !failed.contains_key(s));
            // adb can retain a live transport after its mDNS record has disappeared.
            // Match the authenticated socket address on the phone before reading its proof.
            if online.is_empty() {
                for serial in online_serials(&devices).filter(|s| wireless(s)).take(8) {
                    if failed.contains_key(serial) { continue; }
                    let interfaces = adb(&dir, &["-s", serial, "shell", "ip", "addr"]);
                    tick()?;
                    if interfaces.is_ok_and(|out| has_interface(&out, ip)) {
                        online.push(serial.to_owned());
                    } else {
                        failed.insert(serial.to_owned(), Instant::now());
                    }
                }
            }
            if !online.is_empty() {
                if !shown { setup.status("verifying", ""); }
                for serial in online.into_iter().take(8) {
                    let proof = adb(
                        &dir,
                        &[
                            "-s",
                            &serial,
                            "shell",
                            "cat",
                            "/sdcard/Android/data/com.qingtoolbox.android/files/remote-session.txt",
                        ],
                    );
                    tick()?;
                    if proof.as_deref() == Ok(token.as_ref()) {
                        break 'connect serial;
                    }
                    failed.insert(serial, Instant::now());
                }
                if !shown { setup.status("checking", ""); }
            }
            // Try all advertised ports for this peer, not just the first cached record.
            // Re-read adb devices on the next pass and require proof before launching.
            if pending.is_none()
                && (!shown
                    || paired
                    || service(&services, &ips, "_adb-tls-pairing._tcp", Some(&name)).is_none())
            {
                attempted.retain(|_, at| at.elapsed() < Duration::from_secs(6));
                for (_, addr) in ips.iter().flat_map(|a| services_for(&services, *a, CONNECT)).take(8) {
                    if attempted.contains_key(&addr) || online_serials(&devices).any(|s| s == addr) {
                        continue;
                    }
                    attempted.insert(addr.clone(), Instant::now());
                    let result = adb(&dir, &["connect", &addr]);
                    tick()?;
                    if result.is_ok_and(|s| s.starts_with("connected to ")) {
                        std::thread::sleep(Duration::from_millis(200));
                        continue 'connect;
                    }
                }
            }
            if !paired && !shown && started.elapsed() > Duration::from_secs(3) {
                setup.status("pair", &qr);
                shown = true;
            }
            if shown && !paired {
                let manual = pending.is_some();
                if let Some(addr) = service(
                    &services,
                    &ips,
                    "_adb-tls-pairing._tcp",
                    if manual { None } else { Some(&name) },
                ) {
                    tick()?;
                    let code = pending.take().unwrap_or_else(|| password.clone());
                    if run_adb(&dir, &["pair", &addr], Some(&code))
                        .is_ok_and(|s| s.contains("Successfully paired"))
                    {
                        failed.clear();
                        attempted.clear();
                        paired_at = Some(Instant::now());
                        setup.status("paired", "");
                    } else if manual {
                        setup.status("retry", &qr)
                    } else {
                        return Err("扫码配对失败，请重新请求。".into());
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(850));
        };
        let mut exchange = |payload: &[u8]| -> Result<Vec<u8>, String> {
            if stop.load(Ordering::Acquire)
                || !self
                    .command_record(key, &id, "android")
                    .is_some_and(|p| p.relationship == Relationship::Intimate)
            {
                return Err("远控授权已撤销".into());
            }
            write_encrypted(&mut stream, &mut transport, payload)?;
            read_encrypted_timeout(&mut stream, &mut transport, Duration::from_secs(3))
        };
        let mut heartbeat = || -> Result<(), String> {
            if exchange(&[1])? != b"ok"
            {
                return Err("手机已结束授权".into());
            }
            Ok(())
        };
        heartbeat()?;
        if quality == "adb-console" {
            return console::serve(setup, &dir, &serial, &token, heartbeat);
        }
        let sync_clipboard = quality.ends_with("+clipboard");
        let direct = quality.starts_with("saved+input");
        let _restore = if direct {
            let mode = exchange(&[3]).map_err(|_| "请更新手机工具箱并启用 Qing Input。")?;
            Some(input::activate(&dir, &serial, &mode)?)
        } else { None };
        let path = self.records_file.as_deref().map(|p| profile_path(p, key));
        let mut saved = path.as_deref().map(read_profile).unwrap_or(BALANCED);
        setup.status("starting", "");
        let mut profile = saved;
        let mut pinned = false;
        let mut fallback = BALANCED;
        loop {
            let (size, fps, rate) = profile_args(profile);
            let title = format!(
                "QingToolbox · Android  |  {} · {fps} FPS",
                if size == "0" { "原生" } else { size }
            );
            let mut viewer = Command::new(dir.join("scrcpy.exe"));
            let mut random = [0u8; 16];
            getrandom::fill(&mut random).map_err(|e| e.to_string())?;
            let tag = hex(&random);
            viewer.env_remove("QING_INPUT_PIPE");
            if direct {
                viewer.env("QING_INPUT_PIPE", &tag).stdout(Stdio::piped());
            }
            let mut child = viewer
                .env("QING_VIEW_PROFILE", profile.to_string())
                .env("QING_VIEW_HOST", std::process::id().to_string())
                .args(pinned.then_some("--always-on-top"))
                .env("QING_VERIFIED_SERIAL", &serial)
                .current_dir(&dir)
                .env("ADB", dir.join("adb.exe"))
                .env("SCRCPY_SERVER_PATH", dir.join("scrcpy-server"))
                .args((!sync_clipboard).then_some("--no-clipboard-autosync"))
                .creation_flags(0x08000000)
                .args([
                    "--serial",
                    &serial,
                    "--no-audio",
                    "--prefer-text",
                    "--window-title",
                    &title,
                    "--max-size",
                    size,
                    "--max-fps",
                    fps,
                    "--video-bit-rate",
                    &rate,
                ])
                .spawn()
                .map_err(|e| e.to_string())?;
            let _job = viewer_job(&child).map_err(|e| {
                let _ = child.kill();
                let _ = child.wait();
                format!("无法绑定远控窗口生命周期：{e}")
            })?;
            // Transfer the foreground permission granted by the previous viewer
            // only to this session's replacement process.
            unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(child.id()); }
            let mut ready = false;
            let started = Instant::now();
            let mut pulse = started;
            let caption: Vec<u16> = title.encode_utf16().chain([0]).collect();
            let input = child.stdout.take().map(|pipe| input::listen(pipe, tag));
            let result: Result<Option<u8>, String> = loop {
                match child.try_wait() {
                    Ok(Some(status)) if status.success() => break Ok(None),
                    Ok(Some(status)) if matches!(status.code(), Some(80..=111)) => {
                        let selection = (status.code().unwrap() - 80) as u8;
                        pinned = selection >= 16;
                        break Ok(Some(selection % 16))
                    }
                    Ok(Some(_)) if !ready && profile != fallback => break Ok(Some(fallback)),
                    Ok(Some(_)) => break Err("投屏中断，请检查手机无线调试和录屏权限。".into()),
                    Err(e) => break Err(e.to_string()),
                    _ => (),
                }
                if setup.rx.try_recv().is_ok() || stop.load(Ordering::Acquire) {
                    break Ok(None);
                }
                if !ready {
                    use windows_sys::Win32::UI::WindowsAndMessaging::*;
                    // scrcpy only shows the window after decoding the first frame.
                    ready = unsafe {
                        let hwnd = FindWindowW(std::ptr::null(), caption.as_ptr());
                        let mut pid = 0;
                        !hwnd.is_null()
                            && IsWindowVisible(hwnd) != 0
                            && GetWindowThreadProcessId(hwnd, &mut pid) != 0
                            && pid == child.id()
                    };
                    if ready {
                        diag::timed(L::Information, E::AndroidViewerReady, R::None, Some(key), None, started.elapsed());
                        setup.status("active", "");
                        if profile != saved {
                            if path
                                .as_deref()
                                .is_some_and(|p| save_profile(p, profile).is_ok())
                            {
                                saved = profile;
                            } else {
                                setup.status("saveFailed", "");
                            }
                        }
                        fallback = profile;
                    } else if started.elapsed() > Duration::from_secs(15) {
                        diag::timed(L::Warning, E::AndroidViewerTimeout, R::None, Some(key), None, started.elapsed());
                        if profile != fallback {
                            break Ok(Some(fallback));
                        }
                        break Err("投屏窗口未收到首帧，请检查手机录屏权限。".into());
                    }
                }
                if let Some(rx) = &input {
                    if let Ok(text) = rx.recv_timeout(Duration::from_millis(18)) {
                        match input::submit(&text, &mut exchange) {
                            Ok(true) => (),
                            Ok(false) => setup.status("inputFailed", ""),
                            Err(e) => break Err(e),
                        }
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(if ready { 65 } else { 35 }));
                }
                if pulse.elapsed() < Duration::from_millis(700) {
                    continue;
                }
                pulse = Instant::now();
                if !exchange(&[1]).is_ok_and(|v| v == b"ok") {
                    break Err("手机结束了控制或连接中断。".into());
                }
            };
            let _ = child.kill();
            let _ = child.wait();
            drop(_job);
            let Some(next) = result? else { return Ok(()) };
            if setup.rx.try_recv().is_ok() {
                return Ok(());
            }
            if exchange(&[1])? != b"ok" { return Err("手机已结束授权".into()); }
            profile = next;
            setup.status("switching", "");
        }
    }
}

#[test]
fn wireless_dual_stack_and_expired_mdns() {
    let socket = "[fe80::abc%17]:5000".parse().unwrap();
    let v4 = "192.168.1.2:3000".parse::<SocketAddr>().unwrap();
    let ips = target_ips(socket, &[socket, v4, v4, "127.0.0.1:80".parse().unwrap()]);
    assert_eq!(ips, [socket.ip(), v4.ip()]);
    let services = "adb-phone (2) _adb-tls-connect._tcp 192.168.1.2:46501\nadb-other _adb-tls-connect._tcp 192.168.1.3:46502";
    let devices = "adb-phone (2)._adb-tls-connect._tcp device\nadb-other._adb-tls-connect._tcp device\nusb device\n192.168.1.2:44427 offline";
    let found: Vec<_> = ips.iter().flat_map(|a| candidates(devices, services, *a)).collect();
    assert_eq!(found, ["adb-phone (2)._adb-tls-connect._tcp"]);
    assert!(wireless(&found[0]));
    assert!(!wireless("usb") && !wireless("emulator-5554") && !wireless("192.168.1.2:5555"));
    assert!(has_interface("    inet6 fe80:0::abc/64 scope link", socket.ip()));
    assert!(!has_interface("inet6 fe80::abcd/64 scope link", socket.ip()));
    assert!(service("a pair [fe80::abc]:4000\nb pair 192.168.1.2:4001", &ips, "pair", None).is_none());
}

#[test]
fn remote_target_is_unambiguous() {
    let ip = "192.168.1.2".parse().unwrap();
    let services="studio-a _adb-tls-pairing._tcp. 192.168.1.2:4444\nstudio-b _adb-tls-pairing._tcp 192.168.1.3:4445\nadb-a _adb-tls-connect._tcp 192.168.1.2:4321";
    assert_eq!(
        service(services, &[ip], "_adb-tls-pairing._tcp", Some("studio-a")).as_deref(),
        Some("192.168.1.2:4444")
    );
    assert!(service(services, &[ip], "_adb-tls-pairing._tcp", Some("studio-b")).is_none());
    assert_eq!(
        service(services, &[ip], "_adb-tls-connect._tcp", None).as_deref(),
        Some("192.168.1.2:4321")
    );
    let mdns = "adb-phone (2)\t_adb-tls-connect._tcp\t192.168.1.2:45843\nadb-phone _adb-tls-connect._tcp 192.168.1.2:44427";
    let devices = "adb-phone (2)._adb-tls-connect._tcp\tdevice\nadb-phone._adb-tls-connect._tcp\tdevice\n192.168.1.3:44 device\n192.168.1.2:5555 device\n192.168.1.2:48 offline\n192.168.1.2:4321 device";
    assert_eq!(
        candidates(devices, mdns, ip),
        [
            "adb-phone (2)._adb-tls-connect._tcp",
            "adb-phone._adb-tls-connect._tcp",
            "192.168.1.2:4321"
        ]
    );
    assert_eq!(services_for(mdns, ip, CONNECT).count(), 2);
    assert_eq!(candidates(devices, "", ip), ["192.168.1.2:4321"]);
    assert!(service(
        "a _adb-tls-pairing._tcp 192.168.1.2:4567\nb _adb-tls-pairing._tcp 192.168.1.2:4568",
        &[ip],
        "_adb-tls-pairing._tcp",
        None
    )
    .is_none());
    assert!(!valid_proof("rejected"));
    assert!(valid_proof("12345678-1234-1234-1234-123456789012"));
}
