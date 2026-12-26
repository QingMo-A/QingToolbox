use crate::{library, Files};
use serde::Serialize;
use std::{
    ffi::{c_char, c_void, CStr, CString},
    ptr,
    sync::Mutex,
};
use tauri::State;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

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
    loaded: bool,
    ended: bool,
    failed: bool,
}
impl Drop for Player {
    fn drop(&mut self) {
        unsafe { mpv_terminate_destroy(self.ctx) }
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
            opts.extend([("wid", wid.as_str()), ("vo", "gpu-next,gpu"), ("gpu-api", "d3d11")]);
        } else {
            opts.extend([("vo", "null"), ("ao", "null")])
        }
        for (k, v) in opts {
            let (key, value) = (CString::new(k).unwrap(), CString::new(v).unwrap());
            let code = unsafe { mpv_set_option_string(ctx, key.as_ptr(), value.as_ptr()) };
            if code < 0
                && matches!(
                    k,
                    "wid" | "vo" | "access-references" | "load-scripts" | "demuxer-lavf-o"
                )
            {
                return Err(format!("mpv: {k}"));
            }
        }
        if unsafe { mpv_initialize(ctx) } < 0 {
            return Err("播放引擎初始化失败".into());
        }
        Ok(me)
    }
    fn cmd(&self, args: &[&str]) -> Result<(), String> {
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
    fn load(&mut self, path: &str) -> Result<(), String> {
        self.cmd(&["stop"])?;
        self.drain();
        self.loaded = false;
        self.ended = false;
        self.failed = false;
        self.cmd(&["set", "pause", "no"])?;
        self.cmd(&["loadfile", path, "replace"])
    }
}

pub struct Engine {
    child: usize,
    player: Mutex<Player>,
}
impl Engine {
    pub fn create(parent: usize) -> Result<Self, String> {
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
        Ok(Self {
            child: child as usize,
            player: Mutex::new(Player::new(child as usize)?),
        })
    }
}

#[tauri::command]
pub fn place(engine: State<Engine>, rect: Option<[i32; 4]>) {
    unsafe {
        if let Some([x, y, w, h]) = rect {
            SetWindowPos(
                engine.child as _,
                HWND_TOP,
                x,
                y,
                w.max(1),
                h.max(1),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        } else {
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
) -> Result<(), String> {
    let mut p = engine.player.lock().unwrap();
    let n = value.unwrap_or_default();
    match action.as_str() {
        "open" => {
            let path = files.get(id.ok_or("未选择文件")?).ok_or("文件不在列表")?;
            if library::canonical(&path).as_ref() != Some(&path)
                || library::kind(&path) == Some("image")
            {
                return Err("文件已移动或无法打开".into());
            }
            p.load(path.to_str().ok_or("无效路径")?)
        }
        "stop" => p.cmd(&["stop"]),
        "pause" => p.cmd(&["cycle", "pause"]),
        "seek" => p.cmd(&["seek", &n.max(0.0).to_string(), "absolute+exact"]),
        "volume" => p.cmd(&["set", "volume", &n.clamp(0.0, 100.0).to_string()]),
        "rate" => p.cmd(&["set", "speed", &n.clamp(0.25, 4.0).to_string()]),
        "frame" => p.cmd(&["frame-step"]),
        "sub" => p.cmd(&["cycle", "sub"]),
        "audio" => p.cmd(&["cycle", "audio"]),
        _ => Err("未知操作".into()),
    }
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
pub async fn status(engine: State<'_, Engine>) -> Result<Status, String> {
    let mut p = engine.player.lock().unwrap();
    p.drain();
    Ok(Status {
        time: p.get("time-pos").parse().unwrap_or(0.),
        duration: p.get("duration").parse().unwrap_or(0.),
        paused: p.get("pause") == "yes",
        loaded: p.loaded,
        ended: p.ended,
        failed: p.failed,
    })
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
    p.load(path.to_str().unwrap()).unwrap();
    for _ in 0..100 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        p.drain();
        if p.loaded {
            break;
        }
    }
    assert!(p.loaded);
    assert_eq!(p.get("duration").parse::<f64>().unwrap(), 2.);
    p.cmd(&["set", "pause", "yes"]).unwrap();
    p.cmd(&["seek", "1", "absolute"]).unwrap();
    assert_eq!(p.get("pause"), "yes");
    drop(p);
    std::fs::remove_file(path).unwrap();
}
