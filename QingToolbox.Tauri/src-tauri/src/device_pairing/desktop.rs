use super::*;
mod bands;
mod avc;
use tauri::Emitter;
use windows_sys::Win32::{
    Graphics::Gdi::*,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
pub(crate) static APP: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();
static LIVE: Mutex<Option<(String, std::sync::mpsc::Sender<String>)>> = Mutex::new(None);
pub(super) fn busy() -> bool { LIVE.lock().unwrap().is_some() }

pub(super) fn interactive() -> bool {
    use windows_sys::Win32::System::StationsAndDesktops::*;
    unsafe {
        let desktop = OpenInputDesktop(0, 0, DESKTOP_SWITCHDESKTOP);
        if desktop.is_null() { return false; }
        CloseDesktop(desktop);
        true
    }
}

pub fn decide(id: &str, mode: &str) -> Result<(), String> {
    if !matches!(mode, "stop" | "view" | "control") {
        return Err("模式无效".into());
    }
    let guard = LIVE.lock().unwrap();
    let (_, tx) = guard.as_ref().filter(|s| s.0 == id).ok_or("请求已结束")?;
    tx.send(mode.into()).map_err(|_| "连接已结束".into())
}
struct Session(String);
impl Session {
    fn emit(&self, mode: &str, name: &str) {
        if let Some(app) = APP.get() {
            let _ = app.emit_to(
                "main",
                "desktop-session",
                serde_json::json!({"id":self.0,"mode":mode,"name":name}),
            );
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.emit("end", "");
        *LIVE.lock().unwrap() = None;
    }
}
pub(super) fn serve(
    stream: &mut TcpStream,
    transport: &mut TransportState,
    peer: &PairedDevice,
    version: u8,
    allowed: impl Fn() -> bool,
) -> Result<(), String> {
    let app = APP.get().ok_or("未就绪")?;
    let mut nonce = [0u8; 16];
    getrandom::fill(&mut nonce).map_err(|e| e.to_string())?;
    let (tx, rx) = std::sync::mpsc::channel();
    let id = hex(&nonce);
    {
        let mut g = LIVE.lock().unwrap();
        if g.is_some() {
            return write_encrypted(stream, transport, b"busy");
        }
        *g = Some((id.clone(), tx));
    }
    let session = Session(id);
    let name = peer.remark.as_deref().unwrap_or(&peer.name);
    crate::show_main_window(app);
    let mode = if peer.auto_desktop && interactive() {
        "control".to_owned()
    } else {
        session.emit("pending", name);
        rx.recv_timeout(Duration::from_secs(30)).unwrap_or_default()
    };
    if !matches!(mode.as_str(), "control" | "view") || !allowed() || !interactive() {
        return write_encrypted(stream, transport, b"reject");
    }
    session.emit(&mode, name);
    write_encrypted(stream, transport, mode.as_bytes())?;
    stream.set_nodelay(true).map_err(|e| e.to_string())?;
    let mut output = vec![0u8; 32786];
    let mut prev = None;
    let mut last = Instant::now();
    let modern = version == 3;
    let mut profile = if modern { (1920, 60) } else { (1024, 10) };
    let mut adjustable = false;
    let mut previous = Vec::new();
    let mut scratch = Vec::new();
    let mut bands = bands::Bands::default();
    let mut drag = DragGuard::default();
    loop {
        let cmd = read_encrypted_timeout(stream, transport, Duration::from_secs(5))?;
        if !allowed() || !interactive()
            || rx.try_recv().is_ok()
            || unsafe { GetAsyncKeyState(VK_F12 as i32) } < 0
            || cmd == b"stop"
        {
            break;
        }
        let dims = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        // Legacy v3 ignores the first command and returns an eight-byte header.
        // Extend only the probe response; old viewers always send "frame".
        let resilient=cmd.starts_with(b"QAV2");
        if modern && prev.is_none() && cmd.len()==6 && (cmd.starts_with(b"QAV1") || resilient) {
            let port=u16::from_be_bytes([cmd[4],cmd[5]]);
            if port>=1024 {
                let result=avc::run(stream,transport,port,dims,mode=="control",resilient,&mut drag,||{
                    allowed() && interactive() && rx.try_recv().is_err()
                        && unsafe { GetAsyncKeyState(VK_F12 as i32) } >= 0
                        && dims==unsafe{(GetSystemMetrics(SM_CXSCREEN),GetSystemMetrics(SM_CYSCREEN))}
                })?;
                stream.set_nonblocking(false).map_err(|e|e.to_string())?;
                match result {
                    avc::End::Stop=>break,
                    avc::End::Restart=>continue,
                    avc::End::Fallback=>continue,
                    avc::End::Unsupported if resilient=>{
                        write_encrypted(stream,transport,b"NOHW")?;
                        continue
                    }
                    avc::End::Unsupported=>{}
                }
            }
        }
        let probe = modern && prev.is_none() && (cmd == b"frame:profiles" || cmd.starts_with(b"QAV1"));
        if probe {
            diag::record(L::Information, E::DesktopJpeg, R::None, Some(&peer.id), None, false);
            adjustable = true;
        }
        if adjustable && cmd.starts_with(b"quality:") {
            let next = parse_profile(&cmd).ok_or("无效的远控画质")?;
            if next.0 != profile.0 { previous.clear(); }
            profile = next;
        } else if mode == "control" && prev == Some(dims) && cmd != b"frame" {
            input(&cmd, dims, version >= 2, &mut drag)?
        }
        if prev != Some(dims) { previous.clear(); }
        prev = Some(dims);
        let interval = Duration::from_nanos(1_000_000_000 / profile.1);
        let wait = interval.saturating_sub(last.elapsed());
        if !wait.is_zero() { thread::sleep(wait); }
        last = Instant::now();
        let bytes = capture(dims, modern, profile.0, &mut previous, &mut scratch, &mut bands)?;
        let mut header = (bytes.len() as u32).to_be_bytes().to_vec();
        if modern {
            let (x,y) = cursor().unwrap_or((-1,-1));
            for (value, length) in [(x,dims.0),(y,dims.1)] {
                header.extend_from_slice(&normalized(value,length).to_be_bytes());
            }
        }
        if probe { header.extend_from_slice(b"QF01"); }
        write_encrypted(stream, transport, &header)?;
        for part in bytes.chunks(32768) {
            let size = transport
                .write_message(part, &mut output[2..])
                .map_err(|e| e.to_string())?;
            output[..2].copy_from_slice(&(size as u16).to_be_bytes());
            stream.write_all(&output[..size+2]).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
fn cursor() -> Option<(i32,i32)> {
    let mut point = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    (unsafe { GetCursorPos(&mut point) } != 0).then_some((point.x,point.y))
}

fn normalized(value: i32, length: i32) -> u16 {
    let max = i64::from((length - 1).max(1));
    ((i64::from(value).clamp(0,max)*65535 + max/2)/max) as u16
}

#[test]
fn desktop_pointer_edges() {
    assert_eq!(normalized(1919,1920),65535);
    assert_eq!(normalized(-3,1920),0);
    assert_eq!(normalized(0,1),0);
}

fn parse_profile(cmd: &[u8]) -> Option<(i32,u64)> {
    let (width, fps) = std::str::from_utf8(cmd).ok()?.strip_prefix("quality:")?.split_once(':')?;
    let pair = (width.parse().ok()?,fps.parse().ok()?);
    matches!(pair, (1280 | 1920 | 2560, 30 | 60 | 90 | 120)).then_some(pair)
}

#[test]
fn desktop_profile_limits() {
    assert_eq!(parse_profile(b"quality:2560:120"), Some((2560,120)));
    for cmd in [b"quality:1920:0".as_slice(), b"quality:4096:120", b"quality:1280:60:tap", b"frame"] {
        assert_eq!(parse_profile(cmd), None);
    }
}

fn capture((w, h): (i32, i32), modern: bool, limit: i32, previous: &mut Vec<u8>, pixels: &mut Vec<u8>, bands: &mut bands::Bands) -> Result<Vec<u8>, String> {
    if !(1..=32768).contains(&w) || !(1..=32768).contains(&h) {
        return Err("屏幕尺寸异常".into());
    }
    let scale = limit as f64 / w.max(h).max(limit) as f64;
    let (x, y) = (
        ((w as f64 * scale) as i32).max(1),
        ((h as f64 * scale) as i32).max(1),
    );
    pixels.resize((x * y * 4) as usize, 0);
    unsafe {
        let dc = GetDC(std::ptr::null_mut());
        if dc.is_null() {
            return Err("桌面不可用".into());
        }
        let mem = CreateCompatibleDC(dc);
        let bitmap = CreateCompatibleBitmap(dc, x, y);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = x;
        info.bmiHeader.biHeight = -y;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let ok = if mem.is_null() || bitmap.is_null() {
            false
        } else {
            let old = SelectObject(mem, bitmap);
            SetStretchBltMode(mem, HALFTONE);
            SetBrushOrgEx(mem,0,0,std::ptr::null_mut());
            // CAPTUREBLT can hide/show the hardware pointer on each GDI readback.
            let copied = if (x,y) == (w,h) {
                BitBlt(mem,0,0,w,h,dc,0,0,SRCCOPY)
            } else {
                StretchBlt(mem, 0, 0, x, y, dc, 0, 0, w, h, SRCCOPY)
            };
            SelectObject(mem, old);
            copied != 0
                && GetDIBits(
                    dc,
                    bitmap,
                    0,
                    y as u32,
                    pixels.as_mut_ptr().cast(),
                    &mut info,
                    DIB_RGB_COLORS,
                ) == y
        };
        DeleteObject(bitmap);
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), dc);
        if !ok {
            return Err("采集失败".into());
        }
    }
    if modern {
        // A zero payload keeps the last image while refreshing the cursor.
        let data = bands.encode(pixels, previous, x as u16, y as u16)?;
        if data.is_empty() { return Ok(data); }
        std::mem::swap(previous, pixels);
        return Ok(data);
    }
    let rgb = pixels
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect::<Vec<_>>();
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, x as u32, y as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.set_compression(png::Compression::Fast);
        enc.write_header()
            .map_err(|e| e.to_string())?
            .write_image_data(&rgb)
            .map_err(|e| e.to_string())?;
    }
    Ok(out)
}
fn chord(spec: &str) -> Result<Vec<INPUT>, String> {
    let (mask, code) = spec.split_once(':').ok_or("无效按键")?;
    let mask = mask.parse::<u8>().ok().filter(|n| *n < 8).ok_or("无效组合")?;
    let code = code.parse::<u16>().map_err(|_| "无效按键")?;
    if !matches!(code, 8|9|13|27|32..=40|45..=57|65..=90|112..=122|186..=192|219..=222) {
        return Err("不支持的按键".into());
    }
    let mut keys = vec![];
    for (bit, key) in [(1, VK_CONTROL), (2, VK_SHIFT), (4, VK_MENU)] {
        if mask & bit != 0 { keys.push(key); }
    }
    keys.push(code);
    let mut events = Vec::new();
    for (&key, flag) in keys.iter().map(|k| (k, 0)).chain(keys.iter().rev().map(|k| (k, KEYEVENTF_KEYUP))) {
        let mut e: INPUT = unsafe { std::mem::zeroed() };
        e.r#type = INPUT_KEYBOARD;
        e.Anonymous.ki = KEYBDINPUT {
            wVk: key, wScan: 0, time: 0, dwExtraInfo: 0,
            dwFlags: flag | if matches!(key,33..=40|45|46) { KEYEVENTF_EXTENDEDKEY } else { 0 },
        };
        events.push(e);
    }
    Ok(events)
}

#[test]
fn keyboard_chord_is_balanced() {
    let events = chord("3:65").unwrap();
    let keys: Vec<_> = events.iter().map(|e| unsafe { (e.Anonymous.ki.wVk, e.Anonymous.ki.dwFlags) }).collect();
    assert_eq!(keys, [(17,0),(16,0),(65,0),(65,2),(16,2),(17,2)]);
    for invalid in ["8:65","0:17","1:123","0:91","1:65:0"] { assert!(chord(invalid).is_err()); }
}

// Owned by the authorized control session, not by an individual video stream.
#[derive(Default)]
struct DragGuard(bool);
impl Drop for DragGuard {
    fn drop(&mut self) {
        if self.0 {
            let mut release = INPUT::default();
            release.r#type = INPUT_MOUSE;
            release.Anonymous.mi = MOUSEINPUT { dwFlags: MOUSEEVENTF_LEFTUP, ..Default::default() };
            unsafe { SendInput(1, &release, std::mem::size_of::<INPUT>() as i32); }
        }
    }
}

fn input(bytes: &[u8], (w, h): (i32, i32), keyboard: bool, drag: &mut DragGuard) -> Result<(), String> {
    let cmd = std::str::from_utf8(bytes).map_err(|_| "无效输入")?;
    let mut held = drag.0;
    let mut events = Vec::new();
    if let Some(spec) = cmd.strip_prefix("key:").filter(|_| keyboard) {
        events = chord(spec)?;
    } else if let Some(text) = cmd.strip_prefix("text:") {
        if text.len() > 768 || text.is_empty() || text.chars().any(|c| c.is_control() && !(keyboard && matches!(c, '\n' | '\t'))) {
            return Err("无效文本".into());
        }
        for c in text.encode_utf16() {
            if c == 10 || c == 9 {
                events.extend(chord(if c == 10 { "0:13" } else { "0:9" })?);
                continue;
            }
            for flag in [0, KEYEVENTF_KEYUP] {
                let mut e: INPUT = unsafe { std::mem::zeroed() };
                e.r#type = INPUT_KEYBOARD;
                e.Anonymous.ki = KEYBDINPUT {
                    wVk: 0,
                    wScan: c,
                    dwFlags: KEYEVENTF_UNICODE | flag,
                    time: 0,
                    dwExtraInfo: 0,
                };
                events.push(e)
            }
        }
    } else {
        let parts = cmd.split(':').collect::<Vec<_>>();
        let [action, x, y] = parts.as_slice() else {
            return Err("无效操作".into());
        };
        let coord = |s: &str, n: i32| {
            s.parse::<u16>()
                .map(|v| ((i64::from(v) * i64::from(n - 1) + 32767) / 65535) as i32)
                .map_err(|_| "无效坐标")
        };
        let flags = match *action {
            "dragStart" if !held => { held = true; vec![(MOUSEEVENTF_LEFTDOWN, 0)] }
            "dragEnd" if held => { held = false; vec![(MOUSEEVENTF_LEFTUP, 0)] }
            "dragStart" | "dragEnd" => return Ok(()),
            "tap" | "double" if held => return Ok(()),
            "move" => vec![],
            "double" => vec![(MOUSEEVENTF_LEFTDOWN, 0), (MOUSEEVENTF_LEFTUP, 0),
                (MOUSEEVENTF_LEFTDOWN, 0), (MOUSEEVENTF_LEFTUP, 0)],
            "tap" => vec![(MOUSEEVENTF_LEFTDOWN, 0), (MOUSEEVENTF_LEFTUP, 0)],
            "right" => vec![(MOUSEEVENTF_RIGHTDOWN, 0), (MOUSEEVENTF_RIGHTUP, 0)],
            "up" => vec![(MOUSEEVENTF_WHEEL, 120)],
            "down" => vec![(MOUSEEVENTF_WHEEL, -120i32 as u32)],
            _ => return Err("未知操作".into()),
        };
        let target = (coord(x,w)?,coord(y,h)?);
        if cursor() != Some(target) && unsafe { SetCursorPos(target.0,target.1) } == 0 {
            return Err("无法移动".into());
        }
        if flags.is_empty() { return Ok(()); }
        for (dw_flags, mouse_data) in flags {
            let mut e: INPUT = unsafe { std::mem::zeroed() };
            e.r#type = INPUT_MOUSE;
            e.Anonymous.mi = MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: mouse_data,
                dwFlags: dw_flags,
                time: 0,
                dwExtraInfo: 0,
            };
            events.push(e)
        }
    }
    if unsafe {
        SendInput(
            events.len() as u32,
            events.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        )
    } != events.len() as u32
    {
        return Err("输入被系统阻止".into());
    }
    drag.0 = held;
    Ok(())
}
