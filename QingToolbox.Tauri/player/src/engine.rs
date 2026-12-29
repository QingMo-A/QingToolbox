use crate::transport::Transport;
use crate::{library, Files};
use serde::Serialize;
use std::{
    ffi::{c_char, c_void, CStr, CString},
    ptr,
    sync::Mutex,
};
use tauri::{AppHandle, Emitter, State};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
pub mod tuning;

#[repr(C)]
struct Event {
    id: i32,
    error: i32,
    reply: u64,
    data: *mut c_void,
}
extern "C" {
    fn mpv_create() -> usize;
    fn mpv_initialize(ctx: usize) -> i32;
    fn mpv_set_option_string(ctx: usize, key: *const c_char, val: *const c_char) -> i32;
    fn mpv_get_property_string(ctx: usize, key: *const c_char) -> *mut c_char;
    fn mpv_free(ptr: *mut c_void);
    fn mpv_command(ctx: usize, argv: *const *const c_char) -> i32;
    fn mpv_wait_event(ctx: usize, timeout: f64) -> *const Event;
    fn mpv_terminate_destroy(ctx: usize);
}

struct Player {
    ctx: usize,
    streams: std::sync::Arc<crate::stream::Slot>,
    current_stream: Option<std::sync::Arc<crate::stream::Audio>>,
    progressive: bool,
    session_id: Option<u64>,
    video_path: Option<std::path::PathBuf>,
    manual_sub: bool,
    track: Option<(bool, String)>,
    loaded: bool,
    ended: bool,
    failed: bool,
}
impl Drop for Player {
    fn drop(&mut self) {
        if self.ctx != 0 {
            unsafe { mpv_terminate_destroy(self.ctx) }
        }
    }
}
impl Player {
    fn new(child: usize) -> Result<Self, String> {
        let ctx = unsafe { mpv_create() };
        if ctx == 0 {
            return Err("无法创建播放器".into());
        }
        let me = Self {
            ctx,
            streams: Default::default(),
            current_stream: None,
            progressive: false,
            session_id: None,
            video_path: None,
            manual_sub: false,
            track: None,
            loaded: false,
            ended: false,
            failed: false,
        };
        let wid = child.to_string();
        let mut opts = vec![
            ("config", "no"),
            ("scripts", ""),
            ("load-scripts", "no"),
            ("ytdl", "no"),
            ("input-default-bindings", "no"),
            ("input-vo-keyboard", "no"),
            ("osc", "no"),
            ("hwdec", "auto-safe"),
            ("vd-lavc-software-fallback", "yes"),
            ("autoload-files", "no"),
            ("sub-auto", "no"),
            ("audio-file-auto", "no"),
            ("access-references", "no"),
            ("demuxer-lavf-o", "protocol_whitelist=file"),
            ("idle", "yes"),
            ("osd-level", "0"),
        ];
        if child != 0 {
            // libmpv otherwise prefers the render API, which has no native child surface.
            opts.extend([
                ("wid", wid.as_str()),
                ("vo", "gpu-next,gpu"),
                ("gpu-api", "d3d11"),
            ]);
        } else {
            opts.extend([("vo", "null"), ("ao", "null")])
        }
        for (k, v) in opts {
            let (key, value) = (CString::new(k).unwrap(), CString::new(v).unwrap());
            let code = unsafe { mpv_set_option_string(ctx, key.as_ptr(), value.as_ptr()) };
            if code < 0
                && matches!(
                    k,
                    "wid"
                        | "vo"
                        | "hwdec"
                        | "vd-lavc-software-fallback"
                        | "access-references"
                        | "load-scripts"
                        | "demuxer-lavf-o"
                )
            {
                return Err(format!("mpv: {k}"));
            }
        }
        if unsafe { mpv_initialize(ctx) } < 0 {
            return Err("播放引擎初始化失败".into());
        }
        let mut me=me;
        me.progressive=me.streams.register(ctx);
        Ok(me)
    }
    fn cmd(&self, args: &[&str]) -> Result<(), String> {
        if self.ctx == 0 { return Err("播放器正在退出".into()); }
        let args = args
            .iter()
            .map(|s| CString::new(*s))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "参数错误")?;
        let ptrs = args
            .iter()
            .map(|s| s.as_ptr())
            .chain(Some(ptr::null()))
            .collect::<Vec<_>>();
        if unsafe { mpv_command(self.ctx, ptrs.as_ptr()) } < 0 {
            Err("无法执行播放操作".into())
        } else {
            Ok(())
        }
    }
    fn get(&self, name: &str) -> String {
        if self.ctx == 0 { return String::new(); }
        let k = CString::new(name).unwrap();
        unsafe {
            let p = mpv_get_property_string(self.ctx, k.as_ptr());
            if p.is_null() {
                return String::new();
            }
            let value = CStr::from_ptr(p).to_string_lossy().into_owned();
            mpv_free(p.cast());
            value
        }
    }
    fn drain(&mut self) {
        if self.ctx == 0 { return; }
        loop {
            let event = unsafe { &*mpv_wait_event(self.ctx, 0.0) };
            match event.id {
                0 => break,
                6 => {
                    self.loaded = false;
                    self.failed = false;
                    self.ended = false
                }
                8 => self.loaded = true,
                7 if !event.data.is_null() => {
                    let reason = unsafe { *event.data.cast::<i32>() };
                    self.ended = reason == 0;
                    self.failed = reason == 4;
                }
                _ => (),
            }
        }
    }
    fn decode_info(&self) -> DecodeInfo {
        DecodeInfo {
            container: self.get("file-format"),
            video: self.get("current-tracks/video/codec"),
            audio: self.get("current-tracks/audio/codec"),
            hardware: self.get("hwdec-current"),
            width: self.get("width").parse().ok(),
            height: self.get("height").parse().ok(),
            fps: self.get("container-fps").parse().ok(),
            pixel_format: self.get("video-params/pixelformat"),
            transfer: self.get("video-params/gamma"),
            output_transfer: self.get("video-target-params/gamma"),
            sample_rate: self.get("audio-params/samplerate").parse().ok(),
            channels: self.get("audio-params/channels"),
            subtitle: self.get("current-tracks/sub/codec"),
        }
    }
    fn load(&mut self, path: &str, software: bool) -> Result<(), String> {
        self.cmd(&["stop"])?;
        if let Some(old) = self.current_stream.take() {
            self.streams.release(&old);
        }
        self.drain();
        self.loaded = false;
        self.ended = false;
        self.failed = false;
        self.session_id = None;
        self.video_path = None;
        self.manual_sub = false;
        for (key, value) in [
            ("aid", "auto"),
            ("sid", "auto"),
            ("sub-delay", "0"),
            ("audio-delay", "0"),
        ] {
            self.cmd(&["set", key, value])?;
        }
        self.cmd(&["set", "hwdec", if software { "no" } else { "auto-safe" }])?;
        self.cmd(&["set", "pause", "no"])?;
        self.cmd(&["loadfile", path, "replace"])
    }
}

pub struct Engine {
    parent: usize,
    child: usize,
    input: usize,
    player: Mutex<Player>,
    session: Mutex<Option<Transport>>,
}

// mpv owns a nested video HWND above the WebView. A nearly transparent sibling
// receives just the video area's mouse events without stealing keyboard focus.
unsafe extern "system" fn input_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    w: usize,
    l: isize,
    id: usize,
    data: usize,
) -> isize {
    match msg {
        WM_LBUTTONUP => {
            let _ = (&*(data as *const AppHandle)).emit_to("main", "video-click", ());
            return 0;
        }
        WM_NCDESTROY => {
            RemoveWindowSubclass(hwnd, Some(input_proc), id);
            drop(Box::from_raw(data as *mut AppHandle));
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, w, l)
}

impl Engine {
    pub fn streams(&self) -> Option<std::sync::Arc<crate::stream::Slot>> {
        let p=self.player.lock().ok()?;
        p.progressive.then(||p.streams.clone())
    }
    // The video output can call into the parent HWND during teardown. Keep
    // the UI thread dispatching messages until mpv and SMTC have detached.
    pub fn shutdown(&self) {
        let ctx = {
            let mut p = self.player.lock().unwrap();
            p.session_id = None;
            p.track = None;
            std::mem::take(&mut p.ctx)
        };
        let session = self.session.lock().unwrap().take();
        drop(session);
        if ctx != 0 {
            unsafe { mpv_terminate_destroy(ctx) }
        }
    }

    pub fn playing_audio(&self) -> bool {
        let p = self.player.lock().unwrap();
        p.session_id.is_some() && p.video_path.is_none() && !p.failed && p.get("pause") != "yes"
    }

    fn mark_audio(&self, active: bool) {
        unsafe {
            let key = windows_sys::w!("QingPlayer.Audio.v1");
            if active {
                SetPropW(self.parent as _, key, self.parent as _);
            } else {
                RemovePropW(self.parent as _, key);
            }
        }
    }

    pub fn create(parent: usize, app: &AppHandle) -> Result<Self, String> {
        let child = unsafe {
            CreateWindowExW(
                0,
                windows_sys::w!("STATIC"),
                ptr::null(),
                WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS | WS_DISABLED,
                0,
                0,
                1,
                1,
                parent as _,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        if child.is_null() {
            return Err("无法创建视频窗口".into());
        }
        let input = unsafe {
            let input = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE,
                windows_sys::w!("STATIC"),
                ptr::null(),
                WS_CHILD | WS_CLIPSIBLINGS | 0x0100, /* SS_NOTIFY */
                0,
                0,
                1,
                1,
                parent as _,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            );
            if input.is_null() || SetLayeredWindowAttributes(input, 0, 1, LWA_ALPHA) == 0 {
                eprintln!(
                    "Video input layer unavailable: {}",
                    std::io::Error::last_os_error()
                );
                if !input.is_null() {
                    DestroyWindow(input);
                }
                HWND_TOP
            } else {
                let data = Box::into_raw(Box::new(app.clone()));
                if SetWindowSubclass(input, Some(input_proc), 1, data as usize) == 0 {
                    drop(Box::from_raw(data));
                    DestroyWindow(input);
                    HWND_TOP
                } else {
                    input
                }
            }
        };
        let session = Transport::new(windows::Win32::Foundation::HWND(parent as _), app)
            .map_err(|e| eprintln!("Windows media session unavailable: {e}"))
            .ok();
        Ok(Self {
            parent,
            child: child as usize,
            input: input as usize,
            player: Mutex::new(Player::new(child as usize)?),
            session: Mutex::new(session),
        })
    }
}

#[tauri::command]
pub fn place(engine: State<Engine>, rect: Option<[i32; 4]>) {
    unsafe {
        if let Some([x, y, w, h]) = rect {
            if engine.input != 0 {
                SetWindowPos(
                    engine.input as _,
                    HWND_TOP,
                    x,
                    y,
                    w.max(1),
                    h.max(1),
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            SetWindowPos(
                engine.child as _,
                engine.input as _,
                x,
                y,
                w.max(1),
                h.max(1),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        } else {
            if engine.input != 0 {
                ShowWindow(engine.input as _, SW_HIDE);
            }
            ShowWindow(engine.child as _, SW_HIDE);
        }
    }
}
#[tauri::command]
pub async fn control(
    engine: State<'_, Engine>,
    files: State<'_, Files>,
    action: String,
    value: Option<f64>,
    id: Option<usize>,
    software: Option<bool>,
    session_id: Option<u64>,
    picture: Option<tuning::Picture>,
    display_name: Option<String>,
) -> Result<(), String> {
    let mut p = engine.player.lock().unwrap();
    let n = value.unwrap_or_default();
    match action.as_str() {
        "stream" => {
            let job=id.and_then(|v|u32::try_from(v).ok()).ok_or("未指定音频任务")?;
            let stream=p.streams.lookup(job).ok_or("音频任务已取消，请重新播放")?;
            p.load(&format!("qingbuffer://{job}"),false)?;
            p.current_stream=Some(stream);
            p.session_id=session_id;
            p.track=Some((false,display_name.unwrap_or_default()));
            engine.mark_audio(true);
            Ok(())
        }
        "open" => {
            let path = files.get(id.ok_or("未选择文件")?).ok_or("文件不在列表")?;
            if library::canonical(&path).as_ref() != Some(&path)
                || library::kind(&path) == Some("image")
            {
                return Err("文件已移动或无法打开".into());
            }
            let video = library::kind(&path) == Some("video");
            if video {
                p.apply_picture(&picture.unwrap_or_default())?;
            }
            p.load(path.to_str().ok_or("无效路径")?, software.unwrap_or(false))?;
            p.session_id = session_id;
            p.video_path = video.then(|| path.clone());
            engine.mark_audio(!video);
            p.track = Some((
                video,
                display_name
                    .filter(|s| !s.is_empty() && s.len() < 1024)
                    .unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().into_owned()),
            ));
            Ok(())
        }
        "stop" => {
            if let Some(old) = p.current_stream.take() {
                p.streams.release(&old);
            }
            engine.mark_audio(false);
            p.session_id = None;
            p.video_path = None;
            p.track = None;
            if let Some(s) = engine.session.lock().unwrap().as_mut() {
                s.clear();
            }
            p.cmd(&["stop"])
        }
        "pause-on" => p.cmd(&["set", "pause", "yes"]),
        "pause-off" => p.cmd(&["set", "pause", "no"]),
        "pause" => p.cmd(&["cycle", "pause"]),
        "decoder" => p.cmd(&[
            "set",
            "hwdec",
            if software == Some(true) {
                "no"
            } else {
                "auto-safe"
            },
        ]),
        "seek" => p.cmd(&["seek", &n.max(0.0).to_string(), "absolute+exact"]),
        "volume" => p.cmd(&["set", "volume", &n.clamp(0.0, 100.0).to_string()]),
        "rate" => p.cmd(&["set", "speed", &n.clamp(0.25, 4.0).to_string()]),
        "frame" => p.cmd(&["frame-step"]),
        _ => Err("未知操作".into()),
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecodeInfo {
    container: String,
    video: String,
    audio: String,
    hardware: String,
    width: Option<u32>,
    height: Option<u32>,
    fps: Option<f64>,
    pixel_format: String,
    transfer: String,
    output_transfer: String,
    sample_rate: Option<u32>,
    channels: String,
    subtitle: String,
}

#[tauri::command]
pub async fn decode_info(engine: State<'_, Engine>) -> Result<DecodeInfo, String> {
    let p = engine.player.lock().map_err(|_| "无法获取解码信息")?;
    Ok(p.decode_info())
}

#[derive(Serialize)]
pub struct Status {
    time: f64,
    duration: f64,
    paused: bool,
    ended: bool,
    failed: bool,
    loaded: bool,
}
#[tauri::command]
pub async fn status(engine: State<'_, Engine>, can_skip: bool) -> Result<Status, String> {
    let mut p = engine.player.lock().unwrap();
    p.drain();
    if p.current_stream.as_ref().is_some_and(|a|a.failed()) {
        p.failed=true;
        p.ended=false;
    }
    let status = Status {
        time: p.get("time-pos").parse().unwrap_or(0.),
        duration: p.get("duration").parse().unwrap_or(0.),
        paused: p.get("pause") == "yes",
        loaded: p.loaded,
        ended: p.ended,
        failed: p.failed,
    };
    if let Some(session) = engine.session.lock().unwrap().as_mut() {
        if status.failed || status.ended {
            if status.failed {
                engine.mark_audio(false);
            }
            session.clear();
        } else if status.loaded {
            if let Some((video, fallback)) = p.track.as_ref() {
                let title = p.get("metadata/by-key/title");
                let artist = p.get("metadata/by-key/artist");
                let name = if title.trim().is_empty() {
                    fallback
                } else {
                    &title
                };
                if session.publish(*video, name, &artist).is_ok() {
                    p.track = None;
                }
            }
            if p.track.is_none() {
                let rate = p.get("speed").parse().unwrap_or(1.);
                let _ = session.update(status.paused, can_skip, status.time, status.duration, rate);
            }
        }
    }
    Ok(status)
}

#[test]
#[ignore = "Run with tests/codec-smoke.ps1 and a local ffmpeg binary"]
fn codec_samples() {
    let root = std::path::PathBuf::from(std::env::var_os("QING_CODEC_SAMPLES").unwrap());
    let mut p = Player::new(0).unwrap();
    let mut failures = Vec::new();
    for (name, expected) in [
        ("avc.mp4", "h264"),
        ("main10.mkv", "hevc"),
        ("vp9.webm", "vp9"),
        ("av1.ivf", "av1"),
        ("prores.mov", "prores"),
        ("bluray.mts", "mpeg2video"),
        ("stream.h264", "h264"),
        ("ogg.ogv", "theora"),
        ("mpeg4.3gp", "mpeg4"),
        ("lossless.mka", "flac"),
        ("apple.m4b", "alac"),
        ("pcm.aiff", "pcm_s24be"),
        ("wavpack.wv", "wavpack"),
        ("studio.tta", "tta"),
        ("opus.weba", "opus"),
        ("digital.ac3", "ac3"),
        ("enhanced.eac3", "eac3"),
        ("surround.dts", "dts"),
        ("hd.thd", "truehd"),
        ("podcast.adts", "aac"),
    ] {
        let entry = library::Entry::new(&root.join(name)).expect(name);
        let video = entry.kind == "video";
        p.load(entry.path.to_str().unwrap(), video).unwrap();
        for _ in 0..150 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            p.drain();
            if p.failed
                || p.ended
                || (p.loaded && p.get("time-pos").parse::<f64>().unwrap_or_default() > 0.05)
            {
                break;
            }
        }
        let info = p.decode_info();
        let ok = p.loaded
            && !p.failed
            && p.get("time-pos").parse::<f64>().unwrap_or_default() > 0.05
            && if video {
                info.video == expected
                    && info.width == Some(160)
                    && info.height == Some(90)
                    && info.hardware == "no"
            } else {
                info.audio == expected && info.sample_rate == Some(48000)
            };
        if !ok {
            failures.push((name, serde_json::to_string(&info).unwrap()));
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
#[ignore = "Requires a Windows desktop and QING_CODEC_SAMPLES"]
fn native_video_decode() {
    let root = std::path::PathBuf::from(std::env::var_os("QING_CODEC_SAMPLES").unwrap());
    // Exercise the real D3D11 output on a hidden window without opening the user's library.
    let parent = unsafe {
        CreateWindowExW(
            0,
            windows_sys::w!("STATIC"),
            ptr::null(),
            WS_POPUP,
            0,
            0,
            320,
            180,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null(),
        )
    };
    assert!(!parent.is_null());
    let wid = parent as usize;
    let worker = std::thread::spawn(move || {
        let mut p = Player::new(wid).unwrap();
        if let Ok(path) = std::env::var("QING_TRACK_FIXTURE") {
            p.load(&path, false).unwrap();
            for _ in 0..200 {
                std::thread::sleep(std::time::Duration::from_millis(20));
                p.drain();
                if p.loaded && p.get("time-pos").parse::<f64>().unwrap_or_default() > 0.1 {
                    break;
                }
            }
            assert_eq!(p.decode_info().transfer, "pq");
            for (mode, expected) in [("sdr", "srgb"), ("hdr", "pq"), ("auto", "")] {
                let picture = serde_json::from_value(serde_json::json!({
                    "output":mode, "brightness":9, "contrast":8, "saturation":7, "gamma":6,"hue":5
                }))
                .unwrap();
                p.apply_picture(&picture).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(300));
                let actual = p.decode_info().output_transfer;
                println!("PQ source: {mode} -> {actual}");
                assert!(!actual.is_empty());
                if mode == "sdr" {
                    assert!(matches!(actual.as_str(), "gamma2.2" | "srgb" | "bt.1886"));
                }
                if mode == "hdr" {
                    assert_eq!(actual, expected);
                }
            }
            p.apply_picture(&tuning::Picture::default()).unwrap();
        }
        for name in ["avc.mp4", "main10.mkv", "vp9.webm", "av1.ivf", "prores.mov"] {
            p.load(root.join(name).to_str().unwrap(), false).unwrap();
            for _ in 0..200 {
                std::thread::sleep(std::time::Duration::from_millis(20));
                p.drain();
                if p.failed || p.get("time-pos").parse::<f64>().unwrap_or_default() > 0.1 {
                    break;
                }
            }
            let info = p.decode_info();
            println!(
                "{name}: {} {:?} × {:?} via {}",
                info.video, info.width, info.height, info.hardware
            );
            assert!(
                p.loaded
                    && !p.failed
                    && info.width.is_some_and(|w| w > 0)
                    && !info.hardware.is_empty()
            );
            assert!(p.get("time-pos").parse::<f64>().unwrap_or_default() > 0.1);
            if name == "avc.mp4" {
                p.cmd(&["set", "hwdec", "no"]).unwrap();
                for _ in 0..60 {
                    if p.get("hwdec-current") == "no" {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
                assert_eq!(p.get("hwdec-current"), "no");
            }
        }
    });
    unsafe {
        let mut msg = std::mem::zeroed();
        while !worker.is_finished() {
            while PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        DestroyWindow(parent);
    }
    worker.join().unwrap();
}

#[test]
fn progressive_audio_before_eof() {
    use std::{
        io::Write,
        sync::{atomic::AtomicBool, Arc},
        time::Duration,
    };
    let mut p = Player::new(0).unwrap();
    assert!(p.progressive);
    let mut file = tempfile::NamedTempFile::new().unwrap();
    let mut wav = b"RIFF".to_vec();
    wav.extend(960036u32.to_le_bytes());
    wav.extend(b"WAVEfmt ");
    for n in [16u32, 65537, 8000, 16000, 1048578] {
        wav.extend(n.to_le_bytes())
    }
    wav.extend(b"data");
    wav.extend(960000u32.to_le_bytes());
    wav.resize(256 * 1024, 0);
    file.write_all(&wav).unwrap();
    let stream = crate::stream::Audio::new(
        file.reopen().unwrap(),
        Some(960044),
        Arc::new(AtomicBool::new(false)),
    );
    stream.publish(wav.len() as u64);
    p.streams.install(17, stream.clone());
    p.load("qingbuffer://17", false).unwrap();
    let alarm = stream.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        alarm.finish(false)
    });
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(20));
        p.drain();
        if p.loaded || p.failed {
            break;
        }
    }
    assert!(p.loaded && !stream.failed(), "decoder waited for EOF");
    assert_eq!(p.decode_info().audio, "pcm_s16le");
    let start = std::time::Instant::now();
    p.cmd(&["stop"]).unwrap();
    drop(p);
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
#[ignore = "requires local QING_STREAM_FIXTURES directory with generated noise"]
fn progressive_formats() {
    use std::{
        io::Write,
        sync::{atomic::AtomicBool, Arc},
        time::Duration,
    };
    let dir = std::path::PathBuf::from(std::env::var_os("QING_STREAM_FIXTURES").unwrap());
    let mut slow = vec![];
    for ext in ["mp3", "flac", "ogg", "opus", "aac"] {
        let data = std::fs::read(dir.join(format!("test.{ext}"))).unwrap();
        assert!(data.len() > 262144);
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(&data[..262144]).unwrap();
        let mut p = Player::new(0).unwrap();
        let a = crate::stream::Audio::for_format(
            file.reopen().unwrap(),
            ext,
            data.len() as u64,
            Arc::new(AtomicBool::new(false)),
        );
        a.publish(262144);
        p.streams.install(11, a.clone());
        p.load("qingbuffer://11", false).unwrap();
        let wake = a.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(2));
            wake.finish(false)
        });
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(20));
            p.drain();
            if p.loaded || p.failed {
                break;
            }
        }
        if !p.loaded || a.failed() {
            slow.push(ext);
        }
        println!("{ext}: loaded={} failed={}", p.loaded, p.failed);
        a.finish(false);
    }
    assert!(slow.is_empty(), "waiting on tail: {slow:?}");
}

#[test]
fn synthetic_audio() {
    let mut p = Player::new(0).unwrap();
    let path = std::env::temp_dir().join(format!("青影 smoke-{}.wav", std::process::id()));
    let mut wav = b"RIFF".to_vec();
    wav.extend(32036u32.to_le_bytes());
    wav.extend(b"WAVEfmt ");
    for n in [16u32, 65537, 8000, 16000, 1048578] {
        wav.extend(n.to_le_bytes())
    }
    wav.extend(b"data");
    wav.extend(32000u32.to_le_bytes());
    wav.resize(32044, 0);
    std::fs::write(&path, wav).unwrap();
    p.load(path.to_str().unwrap(), false).unwrap();
    for _ in 0..100 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        p.drain();
        if p.loaded {
            break;
        }
    }
    assert!(p.loaded);
    assert_eq!(p.decode_info().audio, "pcm_s16le");
    assert_eq!(p.get("duration").parse::<f64>().unwrap(), 2.);
    p.cmd(&["set", "pause", "yes"]).unwrap();
    p.cmd(&["seek", "1", "absolute"]).unwrap();
    assert_eq!(p.get("pause"), "yes");
    drop(p);
    std::fs::remove_file(path).unwrap();
}
