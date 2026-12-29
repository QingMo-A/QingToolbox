use crate::{library::Entry, Files};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager, State};
use url::Url;

const MAX_AUDIO: u64 = 512 * 1024 * 1024;
const MAX_LIST: u64 = 4 * 1024 * 1024;

#[cfg(test)]
mod tests {
    use super::*;
    fn serve(bytes: Vec<u8>) -> Url {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = address(&format!(
            "http://{}/demo.wav",
            listener.local_addr().unwrap()
        ))
        .unwrap();
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut req = [0u8; 2048];
            let _ = socket.read(&mut req);
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            )
            .unwrap();
            let _ = socket.write_all(&bytes);
        });
        url
    }
    #[test]
    fn local_audio_cache_and_save() {
        let d = tempfile::tempdir().unwrap();
        let mut wav = b"RIFF".to_vec();
        wav.extend(16036u32.to_le_bytes());
        wav.extend(b"WAVEfmt ");
        for n in [16u32, 65537, 8000, 16000, 1048578] {
            wav.extend(n.to_le_bytes())
        }
        wav.extend(b"data");
        wav.extend(16000u32.to_le_bytes());
        wav.resize(16044, 0);
        let get_file = |url: &Url, name: Option<&str>, cancelled| {
            transfer(
                url,
                d.path(),
                "wav",
                name,
                &AtomicBool::new(cancelled),
                |_, _| {},
            )
        };
        let url = serve(wav.clone());
        let song = get_file(&url, None, false).unwrap();
        assert_eq!(fs::read(&song.path).unwrap(), wav);
        assert_eq!(get_file(&url, None, false).unwrap().path, song.path);
        for name in ["demo.wav", "demo (1).wav"] {
            let row = get_file(&serve(wav.clone()), Some("../demo"), false).unwrap();
            assert_eq!(row.path.file_name().unwrap(), name)
        }
        assert!(get_file(&serve(wav), Some("cancel"), true).is_err());
        assert!(get_file(&serve(b"<html>not audio</html>".to_vec()), None, false).is_err());
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 3);
    }
    #[test]
    fn progressive_transfer_publishes_only_valid_audio_and_reuses_cache() {
        let dir = tempfile::tempdir().unwrap();
        let mut wav = b"RIFF".to_vec();
        wav.extend(320036u32.to_le_bytes());
        wav.extend(b"WAVEfmt ");
        for n in [16u32, 65537, 8000, 16000, 1048578] {
            wav.extend(n.to_le_bytes())
        }
        wav.extend(b"data");
        wav.extend(320000u32.to_le_bytes());
        wav.resize(320044, 0);
        let url = serve(wav.clone());
        let stop = Arc::new(AtomicBool::new(false));
        let mut stream = None;
        let mut begin = |file, len| {
            let audio = crate::stream::Audio::new(file, Some(len), stop.clone());
            stream = Some(audio.clone());
            audio
        };
        let row = download(
            &url,
            dir.path(),
            "wav",
            None,
            &stop,
            |_, _| {},
            Some(&mut begin),
        )
        .unwrap();
        let a = stream.unwrap();
        a.finish(true);
        assert_eq!(fs::read(&row.path).unwrap(), wav);
        let cached = download(
            &url,
            dir.path(),
            "wav",
            None,
            &stop,
            |_, _| {},
            Some(&mut |_, _| panic!("cache miss")),
        )
        .unwrap();
        assert_eq!(cached.path, row.path);
        let bad = serve(vec![0; 300000]);
        assert!(download(
            &bad,
            dir.path(),
            "wav",
            None,
            &stop,
            |_, _| {},
            Some(&mut |_, _| panic!("invalid stream"))
        )
        .is_err());
        let cancelled = serve(wav);
        assert!(download(
            &cancelled,
            dir.path(),
            "wav",
            None,
            &stop,
            |_, _| {},
            Some(&mut |file, len| {
                stop.store(true, Ordering::Relaxed);
                crate::stream::Audio::new(file, Some(len), stop.clone())
            })
        )
        .is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
    #[test]
    fn resolver_to_cache_and_download() {
        let mut wav = b"RIFF".to_vec();
        wav.extend(36u32.to_le_bytes());
        wav.extend(b"WAVEfmt ");
        for n in [16u32, 65537, 8000, 16000, 1048578] {
            wav.extend(n.to_le_bytes())
        }
        wav.extend(b"data");
        wav.extend(0u32.to_le_bytes());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let audio = format!("{site}/01.wav");
        let bytes = wav.clone();
        let server = std::thread::spawn(move || {
            for i in 0..4 {
                let (mut socket, _) = listener.accept().unwrap();
                let mut buf = [0; 4096];
                let mut n = 0;
                socket
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                while !buf[..n].ends_with(if i == 1 {
                    &b"\r\n\r\n{}"[..]
                } else {
                    &b"\r\n\r\n"[..]
                }) {
                    let got = socket.read(&mut buf[n..]).unwrap();
                    assert!(got > 0);
                    n += got;
                }
                let request = String::from_utf8_lossy(&buf[..n]);
                let (body, kind) = if i < 2 {
                    assert!(request.starts_with(if i == 0 {
                        "GET /lookup"
                    } else {
                        "POST /lookup"
                    }));
                    (
                        serde_json::to_vec(&serde_json::json!({"url":audio})).unwrap(),
                        "application/json",
                    )
                } else {
                    assert!(request.starts_with("GET /01.wav"));
                    (bytes.clone(), "audio/wav")
                };
                write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).unwrap();
                socket.write_all(&body).unwrap();
            }
        });
        let req = |method: &str| LxQuery {
            url: format!("{site}/lookup"),
            method: method.into(),
            body: (method == "POST").then(|| "{}".into()),
            content: None,
            timeout: 3000,
        };
        assert!(query_library("https://example.org", req("GET")).is_err());
        let mut path = None;
        for method in ["GET", "POST"] {
            let response = query_library(&site, req(method)).unwrap();
            let obj: serde_json::Value = serde_json::from_str(&response.text).unwrap();
            path = Some(address(obj["url"].as_str().unwrap()).unwrap());
        }
        let dir = tempfile::tempdir().unwrap();
        for save in [None, Some("recording")] {
            let entry = transfer(
                path.as_ref().unwrap(),
                dir.path(),
                "wav",
                save,
                &AtomicBool::new(false),
                |_, _| {},
            )
            .unwrap();
            assert_eq!(fs::read(entry.path).unwrap(), wav)
        }
        server.join().unwrap();
    }
    #[test]
    #[ignore = "Live metadata only; no media requests"]
    fn discovery_metadata() {
        for (site, path, field) in [
            (
                "https://music.163.com",
                "/api/search/get?s=Beyond&type=1&limit=20&offset=0",
                "/result/songs",
            ),
            (
                "https://commons.wikimedia.org",
                "/w/api.php?action=query&format=json&formatversion=2&generator=search&gsrsearch=Chopin%20filetype%3Aaudio&gsrnamespace=6&gsrlimit=40&gsroffset=0&prop=imageinfo&iiprop=url%7Cmime%7Cextmetadata&iiextmetadatafilter=LicenseShortName%7CCopyrighted",
                "/query/pages",
            ),
        ] {
            let response = query_library(
                site,
                LxQuery {
                    url: format!("{site}{path}"),
                    method: "GET".into(),
                    body: None,
                    content: None,
                    timeout: 10000,
                },
            )
            .unwrap();
            assert_eq!(response.status_code, 200, "{site}");
            let obj: serde_json::Value = serde_json::from_str(&response.text).unwrap();
            let count = obj
                .pointer(field)
                .and_then(|v| v.as_array())
                .unwrap_or_else(|| {
                    panic!("{site}: missing {field}, service code: {}", obj["error"]["code"])
                })
                .len();
            println!("{site}: {count} records");
            assert!(count > 0);
        }
    }

    #[test]
    fn validate_sources() {
        for s in [
            "file:///x.wav",
            "http://example.org/song",
            "https://user:pass@example.org/music",
            "data:audio/wav,12",
        ] {
            assert!(address(s).is_err())
        }
        assert!(address("https://music.example.org/1.wav").is_ok());
        assert!(read_list(&vec![b' '; MAX_LIST as usize + 1][..]).is_err());
    }
}

fn address(raw: &str) -> Result<Url, String> {
    let u = Url::parse(raw).map_err(|_| "无效的曲库地址")?;
    let local = matches!(u.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"));
    if !(u.scheme() == "https" || local && u.scheme() == "http")
        || !u.username().is_empty()
        || u.password().is_some()
        || !u.has_host()
        || raw.len() > 4096
        || u.fragment().is_some()
    {
        return Err("请使用不含账号、密码或片段的 HTTPS 地址，开发时也可使用本机 HTTP".into());
    }
    Ok(u)
}

#[derive(serde::Deserialize)]
pub struct LxQuery {
    url: String,
    method: String,
    body: Option<String>,
    content: Option<String>,
    timeout: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LxReply {
    status_code: u16,
    content_type: String,
    text: String,
}

// Respect the Windows HTTPS proxy for built-in catalogues only. Never forward
// local libraries or third-party plugin hosts through a newly inferred proxy.
fn catalog_proxy(url: &Url) -> Option<ureq::Proxy> {
    if !matches!(
        url.host_str(),
        Some("commons.wikimedia.org" | "upload.wikimedia.org")
    ) {
        return ureq::Proxy::try_from_env();
    }
    if let Some(proxy) = ureq::Proxy::try_from_env() {
        return Some(proxy);
    }
    let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
        .ok()?;
    if key.get_value::<u32, _>("ProxyEnable").ok()? != 1 {
        return None;
    }
    let server: String = key.get_value("ProxyServer").ok()?;
    let target = if server.contains('=') {
        server
            .split(';')
            .find_map(|v| v.trim().strip_prefix("https="))?
    } else {
        server.trim()
    };
    let endpoint = target.strip_prefix("http://").unwrap_or(target);
    if endpoint.contains(['/', '@', '?', '#']) {
        return None;
    }
    ureq::Proxy::new(&format!("http://{endpoint}")).ok()
}

fn query_library(site: &str, query: LxQuery) -> Result<LxReply, String> {
    let origin = address(site)?;
    let url = address(&query.url)?;
    if origin.origin() != url.origin() || origin.path() != "/" || origin.query().is_some() {
        return Err("请求超出了已授权的曲库站点".into());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(catalog_proxy(&url))
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_millis(query.timeout.clamp(250, 10000))))
        .build()
        .into();
    let response = match query.method.as_str() {
        "GET" if query.body.is_none() => agent
            .get(url.as_str())
            .header(
                "User-Agent",
                concat!(
                    "QingPlayer/",
                    env!("CARGO_PKG_VERSION"),
                    " (https://github.com/QingMo-A/QingToolbox)"
                ),
            )
            .call(),
        "POST" => {
            let content = query.content.as_deref().unwrap_or("application/json");
            let body = query.body.unwrap_or_default();
            if body.len() > 32768
                || !matches!(
                    content,
                    "application/json" | "application/x-www-form-urlencoded" | "text/plain"
                )
            {
                return Err("曲库请求内容不受支持".into());
            }
            agent
                .post(url.as_str())
                .header("Content-Type", content)
                .send(body.as_bytes())
        }
        _ => return Err("仅支持曲库 GET 和 POST 请求".into()),
    }
    .map_err(|_| "曲库连接失败或超时")?;
    let status_code = response.status().as_u16();
    if response.status().is_redirection() {
        return Err("曲库接口重定向，请使用原始地址".into());
    }
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    if content_type.starts_with("audio/") || content_type.starts_with("video/") {
        return Err("解析接口应返回曲目数据，而非媒体文件".into());
    }
    let mut text = String::new();
    response
        .into_body()
        .into_reader()
        .take(524289)
        .read_to_string(&mut text)
        .map_err(|_| "曲库接口未返回 UTF-8 文本")?;
    if text.len() > 524288 {
        return Err("曲库接口响应超过 512 KiB".into());
    }
    Ok(LxReply {
        status_code,
        content_type,
        text,
    })
}

#[tauri::command]
pub async fn lx_request(site: String, query: LxQuery) -> Result<LxReply, String> {
    tauri::async_runtime::spawn_blocking(move || query_library(&site, query))
        .await
        .map_err(|_| "曲库请求失败")?
}

fn get(url: &Url) -> Result<ureq::Body, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(catalog_proxy(url))
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_recv_response(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(300)))
        .build()
        .into();
    let res = agent
        .get(url.as_str())
        .header(
            "User-Agent",
            concat!(
                "QingPlayer/",
                env!("CARGO_PKG_VERSION"),
                " (https://github.com/QingMo-A/QingToolbox)"
            ),
        )
        .call()
        .map_err(|_| "无法连接曲库，请检查网络和证书")?;
    if res.status() != 200 {
        return Err(format!(
            "曲库返回 HTTP {}，请使用直接地址",
            res.status().as_u16()
        ));
    }
    Ok(res.into_body())
}

fn read_list(reader: impl Read) -> Result<String, String> {
    let mut text = String::new();
    reader
        .take(MAX_LIST + 1)
        .read_to_string(&mut text)
        .map_err(|_| "请使用 UTF-8 文本文件")?;
    if text.len() as u64 > MAX_LIST {
        return Err("曲库文件不能超过 4 MB".into());
    }
    Ok(text)
}

#[derive(Serialize)]
pub struct Document {
    name: String,
    text: String,
}

#[tauri::command]
pub async fn music_source(url: Option<String>) -> Result<Option<Document>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(raw) = url {
            let url = address(&raw)?;
            let text = read_list(get(&url)?.into_reader())?;
            return Ok(Some(Document {
                name: url.to_string(),
                text,
            }));
        }
        let Some(path) = rfd::FileDialog::new()
            .add_filter("青影音乐库 / 音源信息", &["json", "m3u", "m3u8", "js"])
            .pick_file()
        else {
            return Ok(None);
        };
        let path = crate::library::canonical(&path).ok_or("请选择本地文件")?;
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let text = read_list(fs::File::open(&path).map_err(|_| "无法读取曲库文件")?)?;
        Ok(Some(Document { name, text }))
    })
    .await
    .map_err(|_| "读取音源失败")?
}

#[derive(Default)]
pub struct Transfers {
    folder: Mutex<Option<PathBuf>>,
    jobs: Mutex<std::collections::HashMap<u32, Arc<AtomicBool>>>,
}

impl Transfers {
    pub fn cancel_all(&self) {
        for flag in self.jobs.lock().unwrap().values() {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

fn folder(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .audio_dir()
        .or_else(|_| app.path().download_dir())
        .map(|d| d.join("Qing Player"))
        .map_err(|_| "找不到音乐目录".into())
}

#[tauri::command]
pub async fn music_folder(
    app: AppHandle,
    state: State<'_, Transfers>,
    choose: bool,
) -> Result<PathBuf, String> {
    let config = app
        .path()
        .app_config_dir()
        .map_err(|_| "无法读取下载设置")?
        .join("music-folder.json");
    let selected = if choose {
        tauri::async_runtime::spawn_blocking(|| rfd::FileDialog::new().pick_folder())
            .await
            .map_err(|_| "未选择目录")?
    } else {
        None
    };
    if let Some(dir) = selected {
        let path = crate::library::canonical(&dir)
            .filter(|d| d.is_dir())
            .ok_or("请选择本地下载目录")?;
        fs::create_dir_all(config.parent().unwrap()).map_err(|_| "无法保存下载设置")?;
        fs::write(&config, serde_json::to_vec(&path).map_err(|_| "目录无效")?)
            .map_err(|_| "无法保存下载设置")?;
        *state.folder.lock().unwrap() = Some(path);
    }
    let mut saved = state.folder.lock().unwrap();
    if saved.is_none() {
        *saved = fs::read(&config)
            .ok()
            .and_then(|b| serde_json::from_slice::<PathBuf>(&b).ok())
            .filter(|d| crate::library::local(d));
    }
    saved.clone().map(Ok).unwrap_or_else(|| folder(&app))
}

#[tauri::command]
pub fn music_cancel(state: State<Transfers>, job: u32) {
    if let Some(flag) = state.jobs.lock().unwrap().get(&job) {
        flag.store(true, Ordering::Relaxed)
    }
}

fn supported(head: &[u8], ext: &str) -> bool {
    match ext {
        "mp3" => {
            head.starts_with(b"ID3") || head.len() > 3 && head[0] == 255 && head[1] & 0xe0 == 0xe0
        }
        "flac" => head.starts_with(b"fLaC"),
        "m4a" => head.get(4..8) == Some(b"ftyp"),
        "wav" => head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WAVE"),
        "ogg" | "opus" => head.starts_with(b"OggS"),
        "aac" => head.len() > 3 && head[0] == 255 && head[1] & 0xf6 == 0xf0,
        _ => false,
    }
}

fn clean_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c))
        .take(85)
        .collect();
    let name = name.trim_matches(['.', ' ']);
    let base = name.split('.').next().unwrap_or("").trim().to_uppercase();
    if name.is_empty()
        || matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || base.starts_with("COM")
        || base.starts_with("LPT")
    {
        format!("Qing - {name}")
    } else {
        name.to_owned()
    }
}

fn transfer(
    url: &Url,
    dir: &Path,
    ext: &str,
    save: Option<&str>,
    stop: &AtomicBool,
    progress: impl Fn(u64, Option<u64>),
) -> Result<Entry, String> {
    download(url, dir, ext, save, stop, progress, None)
}

type Start<'a> = &'a mut dyn FnMut(fs::File, u64) -> Arc<crate::stream::Audio>;
fn download(
    url: &Url,
    dir: &Path,
    ext: &str,
    save: Option<&str>,
    stop: &AtomicBool,
    progress: impl Fn(u64, Option<u64>),
    mut start: Option<Start<'_>>,
) -> Result<Entry, String> {
    if !matches!(ext, "mp3" | "flac" | "m4a" | "wav" | "ogg" | "opus" | "aac") {
        return Err("不支持此音频格式".into());
    }
    fs::create_dir_all(dir).map_err(|_| "无法访问保存目录")?;
    let cached = dir.join(format!(
        "{:x}.{ext}",
        Sha256::digest(url.as_str().as_bytes())
    ));
    if save.is_none() {
        if let Some(row) = Entry::new(&cached) {
            return Ok(row);
        }
    }
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|_| "无法写入目录")?;
    let body = get(url)?;
    let total = body.content_length();
    if total.is_some_and(|n| n > MAX_AUDIO) {
        return Err("单曲上限为 512 MB".into());
    }
    let mut reader = body.into_reader();
    let mut buf = [0u8; 65536];
    let mut size = 0;
    let mut head = Vec::new();
    let mut audio: Option<Arc<crate::stream::Audio>> = None;
    let mut last = Instant::now();
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err("已取消".into());
        }
        let n = reader.read(&mut buf).map_err(|_| "音频传输中断")?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > MAX_AUDIO {
            return Err("单曲上限为 512 MB".into());
        }
        if head.len() < 12 {
            head.extend_from_slice(&buf[..n.min(12)]);
            if head.len() >= 12 && !supported(&head, ext) {
                return Err("返回内容与音频格式不符".into());
            }
        }
        file.write_all(&buf[..n])
            .map_err(|_| "写入失败，请检查可用空间")?;
        // Unknown-length streams and tail-indexed M4A need the complete file.
        if size >= 128 * 1024 && ext != "m4a" && !stop.load(Ordering::Relaxed) {
            if let Some(len) = total.filter(|&len| len > size) {
                if let Some(begin) = start.take() {
                    if let Ok(handle) = file.reopen() {
                        audio = Some(begin(handle, len));
                    }
                }
            }
            if let Some(a) = &audio {
                a.publish(size);
            }
        }
        if last.elapsed() >= Duration::from_millis(150) {
            progress(size, total);
            last = Instant::now()
        }
    }
    if size < 12 || total.is_some_and(|t| t != size) {
        return Err("音频文件不完整".into());
    }
    if stop.load(Ordering::Relaxed) {
        return Err("已取消".into());
    }
    let path = if let Some(title) = save {
        let name = clean_name(title);
        (0..1000)
            .map(|n| {
                if n == 0 {
                    dir.join(format!("{name}.{ext}"))
                } else {
                    dir.join(format!("{name} ({n}).{ext}"))
                }
            })
            .find(|p| !p.exists())
            .ok_or("同名文件过多")?
    } else {
        cached
    };
    if let Err(e) = file.persist_noclobber(&path) {
        if save.is_some() || e.error.kind() != std::io::ErrorKind::AlreadyExists {
            return Err("无法保存音频文件".into());
        }
    }
    Entry::new(&path).ok_or_else(|| "音频文件不可用".into())
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum Playback {
    File(Entry),
    Stream { stream: u32, size: u64 },
}

#[tauri::command]
pub async fn music_fetch(
    app: AppHandle,
    state: State<'_, Transfers>,
    job: u32,
    url: String,
    ext: String,
    save: Option<String>,
    progressive: Option<bool>,
) -> Result<Playback, String> {
    let url = address(&url)?;
    let dir = if save.is_some() {
        music_folder(app.clone(), state.clone(), false).await?
    } else {
        app.path()
            .app_cache_dir()
            .map_err(|_| "找不到缓存目录")?
            .join("online-v1")
    };
    let flag = Arc::new(AtomicBool::new(false));
    {
        let mut jobs = state.jobs.lock().unwrap();
        if jobs.contains_key(&job) || jobs.len() >= 4 {
            return Err("任务繁忙，请稍后再试".into());
        }
        jobs.insert(job, flag.clone());
    }
    let slot = if save.is_none() && progressive == Some(true) {
        app.state::<crate::engine::Engine>().streams()
    } else {
        None
    };
    let (tx, mut rx) = tauri::async_runtime::channel(1);
    tauri::async_runtime::spawn_blocking(move || {
        let mut stream = None;
        let mut begin = |file, len| {
            let audio = crate::stream::Audio::for_format(file, &ext, len, flag.clone());
            slot.as_ref().unwrap().install(job, audio.clone());
            stream = Some(audio.clone());
            if tx
                .try_send(Ok(Playback::Stream {
                    stream: job,
                    size: len,
                }))
                .is_err()
            {
                flag.store(true, Ordering::Relaxed);
            }
            audio
        };
        let progress = |bytes: u64, total: Option<u64>| {
            let _ = app.emit_to(
                "main",
                "music-progress",
                serde_json::json!({"job":job,"bytes":bytes,"total":total}),
            );
        };
        let result = if slot.is_some() {
            download(&url, &dir, &ext, None, &flag, progress, Some(&mut begin))
        } else {
            transfer(&url, &dir, &ext, save.as_deref(), &flag, progress)
        };
        app.state::<Transfers>().jobs.lock().unwrap().remove(&job);
        if let Some(audio) = stream {
            audio.finish(result.is_ok());
            let _ = app.emit_to(
                "main",
                "music-progress",
                serde_json::json!({"job":job,"done":true,"error":result.err()}),
            );
        } else {
            if let Ok(row) = &result {
                app.state::<Files>().remember(std::slice::from_ref(row));
            }
            let _ = tx.try_send(result.map(Playback::File));
        }
    });
    rx.recv().await.ok_or("传输任务失败")?
}

#[tauri::command]
pub async fn clear_music_cache(app: AppHandle) -> Result<u64, String> {
    let dir = app
        .path()
        .app_cache_dir()
        .map_err(|_| "找不到缓存目录")?
        .join("online-v1");
    tauri::async_runtime::spawn_blocking(move || {
        let mut bytes = 0;
        if let Ok(entries) = fs::read_dir(dir) {
            for f in entries.flatten() {
                let p = f.path();
                if p.file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
                    && crate::library::kind(&p) == Some("audio")
                    && f.file_type().is_ok_and(|t| t.is_file())
                {
                    let n = f.metadata().map(|m| m.len()).unwrap_or(0);
                    if fs::remove_file(p).is_ok() {
                        bytes += n
                    }
                }
            }
        }
        bytes
    })
    .await
    .map_err(|_| "无法清理缓存".into())
}
