use crate::DeviceValues;
use serde_json::{json, Value};
use std::{
    env,
    sync::mpsc,
    time::{Duration, Instant},
};

fn claude(v: &Value) -> Option<String> {
    let used = v
        .pointer("/rate_limits/five_hour/used_percentage")?
        .as_f64()?;
    if !(0.0..=100.).contains(&used) {
        return None;
    }
    if let Some(reset) = v
        .pointer("/rate_limits/five_hour/resets_at")
        .and_then(Value::as_u64)
    {
        if reset
            <= std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_secs()
        {
            return None;
        }
    }
    Some(format!("{}%", (100. - used).round() as u8))
}
fn gemini(v: &Value) -> Option<String> {
    let n = v["buckets"]
        .as_array()?
        .iter()
        .filter_map(|b| {
            if b["tokenType"] != "REQUESTS" || !b["modelId"].as_str()?.starts_with("gemini-") {
                return None;
            }
            b["remainingFraction"]
                .as_f64()
                .filter(|x| (0.0..=1.).contains(x))
        })
        .reduce(f64::min)?;
    Some(format!("{}%", (n * 100.).round() as u8))
}
fn balance(v: &Value) -> Option<String> {
    v["balance_infos"].as_array()?.iter().find_map(|b| {
        let currency = match b["currency"].as_str()? {
            "CNY" => "¥",
            "USD" => "$",
            _ => return None,
        };
        let n = b["total_balance"].as_str()?.parse::<f64>().ok()?;
        if !n.is_finite() {
            return None;
        }
        Some(format!("{currency}{n:.2}"))
    })
}
fn local() -> Option<String> {
    let path = std::path::PathBuf::from(env::var_os("LOCALAPPDATA")?)
        .join("QingToolbox/claude-quota.json");
    let meta = path.metadata().ok()?;
    if meta.len() > 16384 || meta.modified().ok()?.elapsed().ok()?.as_secs() > 900 {
        return None;
    }
    claude(&serde_json::from_slice(&std::fs::read(path).ok()?).ok()?)
}
#[cfg(windows)]
fn request(google: bool) -> Option<Value> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Networking::WinHttp::*;
    struct Handle(*mut std::ffi::c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }
    let (host, path, token, body) = if google {
        (
            "cloudcode-pa.googleapis.com",
            "/v1internal:retrieveUserQuota",
            env::var("QING_GEMINI_ACCESS_TOKEN").ok()?,
            json!({"project":env::var("QING_GEMINI_PROJECT").ok()?}).to_string(),
        )
    } else {
        (
            "api.deepseek.com",
            "/user/balance",
            env::var("DEEPSEEK_API_KEY").ok()?,
            String::new(),
        )
    };
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
    unsafe {
        let session = Handle(WinHttpOpen(
            wide("QingToolbox/Island").as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ));
        if session.0.is_null() || WinHttpSetTimeouts(session.0, 4000, 4000, 4000, 5000) == 0 {
            return None;
        }
        let conn = Handle(WinHttpConnect(session.0, wide(host).as_ptr(), 443, 0));
        if conn.0.is_null() {
            return None;
        }
        let req = Handle(WinHttpOpenRequest(
            conn.0,
            wide(if google { "POST" } else { "GET" }).as_ptr(),
            wide(path).as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ));
        let disable = WINHTTP_DISABLE_REDIRECTS;
        if req.0.is_null()
            || WinHttpSetOption(
                req.0,
                WINHTTP_OPTION_DISABLE_FEATURE,
                (&disable as *const u32).cast(),
                4,
            ) == 0
        {
            return None;
        }
        let headers = wide(&format!(
            "Authorization: Bearer {token}\r\nContent-Type: application/json\r\n"
        ));
        let size = body.len() as u32;
        if WinHttpSendRequest(
            req.0,
            headers.as_ptr(),
            headers.len() as u32 - 1,
            if google { body.as_ptr().cast() } else { null() },
            size,
            size,
            0,
        ) == 0
            || WinHttpReceiveResponse(req.0, null_mut()) == 0
        {
            return None;
        }
        let mut status = 0u32;
        if WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut 4,
            null_mut(),
        ) == 0
            || status != 200
        {
            return None;
        }
        let mut bytes = Vec::new();
        while bytes.len() < 262144 {
            let mut buf = [0u8; 4096];
            let mut n = 0;
            if WinHttpReadData(req.0, buf.as_mut_ptr().cast(), 4096, &mut n) == 0 {
                return None;
            }
            if n == 0 {
                return serde_json::from_slice(&bytes).ok();
            }
            bytes.extend_from_slice(&buf[..n as usize]);
        }
        None
    }
}
#[cfg(not(windows))]
fn request(_: bool) -> Option<Value> {
    None
}

#[derive(Default)]
pub struct Sources {
    enabled: [bool; 3],
    worker: Option<(mpsc::Sender<()>, mpsc::Receiver<DeviceValues>)>,
    pub values: DeviceValues,
}
impl Sources {
    pub fn configure(&mut self, flags: [bool; 3]) {
        if flags == self.enabled {
            return;
        }
        self.worker = None;
        self.enabled = flags;
        self.values.clear();
        if !flags.contains(&true) {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let (stop, quit) = mpsc::channel();
        if std::thread::Builder::new()
            .name("Island quotas".into())
            .spawn(move || {
                let mut cache: [Option<(String, Instant)>; 3] = Default::default();
                let mut last = None;
                let mut previous = DeviceValues::new();
                loop {
                    let network = last.map_or(true, |t: Instant| t.elapsed().as_secs() >= 300);
                    if network {
                        last = Some(Instant::now())
                    }
                    let mut data = DeviceValues::new();
                    for (i, key) in ["claude.remaining", "gemini.remaining", "deepseek.balance"]
                        .iter()
                        .enumerate()
                    {
                        if !flags[i] {
                            continue;
                        }
                        if quit.try_recv() != Err(mpsc::TryRecvError::Empty) {
                            return;
                        }
                        let status = match i {
                            0 => "claude.status",
                            1 => "gemini.status",
                            _ => "deepseek.status",
                        };
                        let configured = match i {
                            0 => true,
                            1 => {
                                env::var_os("QING_GEMINI_ACCESS_TOKEN").is_some()
                                    && env::var_os("QING_GEMINI_PROJECT").is_some()
                            }
                            _ => env::var_os("DEEPSEEK_API_KEY").is_some(),
                        };
                        if i == 0 || network {
                            let value = match i {
                                0 => local(),
                                1 => request(true).as_ref().and_then(gemini),
                                _ => request(false).as_ref().and_then(balance),
                            };
                            if let Some(v) = value {
                                cache[i] = Some((v, Instant::now()))
                            } else if i == 0 {
                                cache[i] = None
                            }
                        }
                        let mut detail = if !configured {
                            "待配置"
                        } else if i == 0 {
                            "等待状态栏"
                        } else {
                            "查询失败"
                        };
                        if let Some((v, stamp)) = &cache[i] {
                            let stale = stamp.elapsed().as_secs() >= 300;
                            detail = if stale { "缓存" } else { "已连接" };
                            data.insert(
                                key.to_string(),
                                Some(format!("{v}{}", if stale { "（缓存）" } else { "" })),
                            );
                        }
                        data.insert(status.into(), Some(detail.into()));
                    }
                    if data != previous {
                        previous = data.clone();
                        if tx.send(data).is_err() {
                            break;
                        }
                    }
                    if !matches!(
                        quit.recv_timeout(Duration::from_secs(10)),
                        Err(mpsc::RecvTimeoutError::Timeout)
                    ) {
                        break;
                    }
                }
            })
            .is_ok()
        {
            self.worker = Some((stop, rx))
        }
    }
    pub fn poll(&mut self) {
        if let Some((_, rx)) = &self.worker {
            if let Some(v) = rx.try_iter().last() {
                self.values = v
            }
        }
    }
}
#[test]
fn readings() {
    assert_eq!(
        claude(&json!({"rate_limits":{"five_hour":{"used_percentage":25.1}}})).unwrap(),
        "75%"
    );
    assert_eq!(
        claude(&json!({"rate_limits":{"five_hour":{"used_percentage":0,"resets_at":1}}})),
        None
    );
    assert_eq!(gemini(&json!({"buckets":[{"modelId":"gemini-flash","remainingFraction":0.45,"tokenType":"REQUESTS"},{"modelId":"gemini-pro","remainingFraction":0.2,"tokenType":"REQUESTS"}]})).unwrap(),"20%");
    assert_eq!(
        balance(&json!({"balance_infos":[{"currency":"CNY","total_balance":"4.50"}]})).unwrap(),
        "¥4.50"
    );
    assert_eq!(balance(&json!({})), None);
}
