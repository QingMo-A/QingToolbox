//! Local, non-interactive diagnostics. No host shell or caller-selected transport.
use super::{adb, Setup};
use std::{
    io::Read,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    sync::{mpsc, Mutex},
    time::{Duration, Instant},
};

const COMMANDS: &[(&str, &str, &str)] = &[
    ("shell", "进入 Shell 输入模式", "Shell input mode"),
    ("install -r <apk>", "覆盖安装 APK", "Install APK"),
    ("uninstall <package>", "卸载应用", "Uninstall package"),
    ("push <local> <remote>", "发送本地文件", "Push file"),
    ("pull <remote> <local>", "取回手机文件", "Pull file"),
    ("logcat -d", "导出当前日志", "Print current logs"),
    ("shell ls -la /sdcard/", "浏览共享存储", "List storage"),
    ("shell getprop", "系统属性", "System properties"),
    ("get-state", "连接状态", "Connection state"),
    ("shell getprop ro.product.model", "设备型号", "Device model"),
    (
        "shell getprop ro.build.version.release",
        "Android 版本",
        "Android version",
    ),
    (
        "shell getprop ro.build.version.sdk",
        "API 级别",
        "API level",
    ),
    (
        "shell getprop ro.product.cpu.abi",
        "处理器架构",
        "CPU architecture",
    ),
    (
        "shell dumpsys battery",
        "电池与充电状态",
        "Battery and charging",
    ),
    ("shell dumpsys meminfo", "系统内存概况", "Memory report"),
    ("shell dumpsys cpuinfo", "进程 CPU 占用", "CPU report"),
    ("shell wm size", "屏幕分辨率", "Display size"),
    ("shell wm density", "屏幕密度", "Display density"),
    ("shell df -h", "磁盘空间", "Storage"),
    ("shell uptime", "运行时长", "Uptime"),
    ("shell date", "设备时间", "Device time"),
    (
        "shell pm list packages -3",
        "第三方应用",
        "Third-party apps",
    ),
    (
        "shell pm list packages",
        "应用包名列表",
        "Installed packages",
    ),
    ("shell pm path <package>", "查询 APK 路径", "APK location"),
    (
        "shell dumpsys meminfo <package>",
        "应用内存占用",
        "App memory",
    ),
    ("shell pidof <package>", "应用进程 ID", "App process ID"),
    ("shell input keyevent KEYCODE_HOME", "返回桌面", "Home"),
    ("shell input keyevent KEYCODE_BACK", "返回上一级", "Back"),
];
pub(crate) fn catalog() -> serde_json::Value {
    serde_json::json!(COMMANDS)
}

fn parse(line: &str) -> Result<Vec<String>, String> {
    if line.len() > 8192 || line.contains(['\n', '\r', '\0']) {
        return Err("请一次输入一条命令".into());
    }
    let line = line.trim();
    let (cmd, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let line = if cmd.eq_ignore_ascii_case("adb") || cmd.eq_ignore_ascii_case("adb.exe") {
        rest.trim_start()
    } else {
        line
    };
    let (cmd, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    if !cmd.starts_with(|c: char| c.is_ascii_alphabetic())
        || !cmd.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        || matches!(
            cmd,
            "connect"
                | "disconnect"
                | "pair"
                | "reconnect"
                | "start-server"
                | "kill-server"
                | "server"
                | "nodaemon"
                | "mdns"
                | "attach"
                | "detach"
                | "devices"
                | "track-devices"
        )
    {
        return Err("当前终端已绑定手机，请勿切换设备或操作全局 ADB 服务。".into());
    }
    let mut args = vec![cmd.to_owned()];
    if cmd == "shell" {
        if rest.trim().is_empty() {
            return Err("请输入 shell 后的命令，或切换到 Shell 模式".into());
        }
        // ADB joins shell arguments; preserve Android's quoting and pipes verbatim.
        let script = rest.trim_start();
        args.push(
            script
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .filter(|s| !s.contains('"'))
                .unwrap_or(script)
                .to_owned(),
        );
        return Ok(args);
    }
    let mut quote = None;
    let mut word = String::new();
    for c in rest.chars() {
        match quote {
            Some(q) if q == c => quote = None,
            None if matches!(c, '\'' | '"') && word.is_empty() => quote = Some(c),
            None if c.is_whitespace() => {
                if !word.is_empty() {
                    args.push(std::mem::take(&mut word));
                }
            }
            _ => word.push(c),
        }
    }
    if quote.is_some() {
        return Err("路径的引号未闭合".into());
    }
    if !word.is_empty() {
        args.push(word);
    }
    Ok(args)
}

type Reply = mpsc::SyncSender<Result<String, String>>;
type Job = (String, Reply);
static ACTIVE: Mutex<Option<(String, mpsc::SyncSender<Job>)>> = Mutex::new(None);
struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}
pub(crate) fn submit(session: String, line: String) -> Result<String, String> {
    parse(&line)?;
    let (tx, rx) = mpsc::sync_channel(1);
    ACTIVE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .filter(|(id, _)| id == &session)
        .ok_or("调试会话已断开")?
        .1
        .try_send((line, tx))
        .map_err(|_| "请等待上一条指令完成")?;
    rx.recv_timeout(Duration::from_secs(330))
        .map_err(|_| "设备已断开或命令超时".to_string())?
}

fn transport(list: &str, serial: &str) -> Option<String> {
    let line = list.lines().find_map(|line| {
        let tail = line.strip_prefix(serial)?;
        (tail.starts_with(char::is_whitespace) && tail.split_whitespace().next() == Some("device"))
            .then_some(tail)
    })?;
    let id = line
        .split_whitespace()
        .find_map(|s| s.strip_prefix("transport_id:"))?;
    id.parse::<u64>()
        .ok()
        .filter(|&v| v > 0)
        .map(|v| v.to_string())
}

pub(super) fn serve(
    setup: &Setup,
    dir: &Path,
    serial: &str,
    token: &str,
    mut heartbeat: impl FnMut() -> Result<(), String>,
) -> Result<(), String> {
    let id =
        transport(&adb(dir, &["devices", "-l"])?, serial).ok_or("无线调试已断开，请重新连接")?;
    let (tx, rx) = mpsc::sync_channel::<Job>(1);
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some((setup.session.clone(), tx));
    let _guard = Guard;
    setup
        .progress
        .send(serde_json::json!({"session":setup.session,"state":"active","serial":serial}))
        .map_err(|e| e.to_string())?;
    let mut last = Instant::now();
    loop {
        if setup.rx.try_recv().is_ok() {
            return Ok(());
        }
        if last.elapsed() >= Duration::from_secs(300) {
            return Err("调试空闲 5 分钟，已断开".into());
        }
        let job = rx.recv_timeout(Duration::from_millis(650));
        heartbeat()?;
        let Ok((line, reply)) = job else { continue };
        let proof = adb(
            dir,
            &[
                "-t",
                &id,
                "shell",
                "cat",
                "/sdcard/Android/data/com.qingtoolbox.android/files/remote-session.txt",
            ],
        )?;
        if proof != token {
            return Err("设备授权已变化，请重新连接".into());
        }
        heartbeat()?;
        let args = parse(&line)?;
        let mut child = Command::new(dir.join("adb.exe"))
            .current_dir(
                std::env::var_os("USERPROFILE")
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(std::env::temp_dir),
            )
            .creation_flags(0x08000000)
            .args(["-t", &id])
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let output = drain(
            child.stdout.take().unwrap(),
            setup.progress.clone(),
            &setup.session,
        );
        let errors = drain(
            child.stderr.take().unwrap(),
            setup.progress.clone(),
            &setup.session,
        );
        let start = Instant::now();
        let mut ping = start;
        let result = loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let out = output.join().unwrap_or_default();
                    let err = errors.join().unwrap_or_default();
                    if status.success() {
                        break Ok(format!("{out}{err}"));
                    }
                    break Err(if err.is_empty() {
                        format!("ADB 执行失败：{status} {out}")
                    } else {
                        err
                    });
                }
                Err(e) => break Err(e.to_string()),
                _ => {}
            }
            if start.elapsed() > Duration::from_secs(300) {
                break Err("命令执行超时".into());
            }
            if ping.elapsed() > Duration::from_millis(650) {
                if let Err(e) = heartbeat() {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(e);
                }
                ping = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(30));
        };
        let _ = child.kill();
        let _ = child.wait();
        let _ = reply.send(result);
        last = Instant::now();
    }
}

fn drain(
    mut pipe: impl Read + Send + 'static,
    progress: tauri::ipc::Channel<serde_json::Value>,
    session: &str,
) -> std::thread::JoinHandle<String> {
    let session = session.to_owned();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut buf = [0; 8192];
        while let Ok(n) = pipe.read(&mut buf) {
            if n == 0 {
                break;
            }
            let room = 131072usize.saturating_sub(bytes.len());
            if room == 0 {
                continue;
            }
            let chunk = &buf[..n.min(room)];
            bytes.extend_from_slice(chunk);
            let _ = progress.send(serde_json::json!({"session":session,"state":"output","chunk":String::from_utf8_lossy(chunk)}));
        }
        let mut out = String::from_utf8_lossy(&bytes).into_owned();
        if bytes.len() == 131072 {
            out.push_str("\n… 输出已截断");
        }
        out
    })
}

#[test]
fn console_is_scoped() {
    assert_eq!(
        transport(
            "phone2 device transport_id:5\nphone device transport_id:7",
            "phone"
        )
        .as_deref(),
        Some("7")
    );
    assert!(transport("phone offline transport_id:7", "phone").is_none());
    assert_eq!(
        parse(r#"adb install -r "D:\My Files\a.apk""#).unwrap(),
        ["install", "-r", r"D:\My Files\a.apk"]
    );
    assert_eq!(
        parse("adb shell echo 'a b' | wc -c").unwrap(),
        ["shell", "echo 'a b' | wc -c"]
    );
    for cmd in [
        "adb -s other shell date",
        "adb -t 2 shell id",
        "devices",
        "shell date\nshell uptime",
        "kill-server",
        "adb connect host",
        "",
    ] {
        assert!(parse(cmd).is_err(), "{cmd}");
    }
}
