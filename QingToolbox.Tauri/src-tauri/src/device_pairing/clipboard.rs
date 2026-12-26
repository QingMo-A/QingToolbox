//! Text-only relay: the authenticated receiver opts in before any clipboard bytes are sent.
use super::*;
use std::sync::atomic::AtomicUsize;
use windows_sys::Win32::{
    Foundation::{GlobalFree, HWND},
    System::{DataExchange::*, Memory::*},
};

pub(super) const HEADER: &[u8] = b"QCL1";
const MAX: usize = 65536;
const TEXT: u32 = 13;
const MARK: &str = "QingToolbox.ClipboardRelay.v1";
const EXCLUDE: &str = "ExcludeClipboardContentFromMonitorProcessing";
static WINDOW: AtomicUsize = AtomicUsize::new(0);
static IMPORTED: Mutex<Option<Instant>> = Mutex::new(None);
static NOTICE: Mutex<Option<(Instant, String)>> = Mutex::new(None);
pub(super) fn default_enabled() -> bool {
    true
}
pub(super) fn notice() -> Option<String> {
    NOTICE
        .lock()
        .ok()?
        .as_ref()
        .filter(|(at, _)| at.elapsed() < Duration::from_secs(3))
        .map(|(_, name)| name.clone())
}

fn usable(text: &str) -> bool {
    let s = text.trim();
    if text.len() > MAX
        || s.is_empty()
        || text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return false;
    }
    if (4..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let lower = s.to_lowercase();
    ![
        "验证码",
        "校验码",
        "动态密码",
        "verification code",
        "one-time password",
        "-----begin private key",
        "file://",
    ]
    .iter()
    .any(|p| lower.contains(p))
}

impl PairingCore {
    pub(super) fn clipboard_allowed(&self, key: &str) -> bool {
        self.state.lock().is_ok_and(|s| {
            s.records
                .get(key)
                .is_some_and(|p| p.relationship == Relationship::Intimate && p.clipboard_relay)
        })
    }
    fn recipients(&self) -> Vec<(String, String)> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state
            .records
            .values()
            .filter(|p| {
                p.relationship == Relationship::Intimate
                    && p.clipboard_relay
                    && state
                        .last_authenticated
                        .get(&p.id)
                        .is_some_and(|t| t.elapsed() < PRESENCE_TTL)
            })
            .map(|p| (p.id.clone(), p.discovery_id.clone()))
            .collect()
    }
    fn send_clip(
        &self,
        peer: OutboundPeer,
        id: &str,
        text: &str,
        valid: impl Fn() -> bool,
    ) -> Result<(), String> {
        let (mut socket, mut channel) =
            self.connect_command(peer, id, &AtomicBool::new(false), false)?;
        if !valid() || !self.clipboard_allowed(id) {
            return Ok(());
        }
        let mut offer = HEADER.to_vec();
        offer.extend_from_slice(&(text.len() as u32).to_be_bytes());
        write_encrypted(&mut socket, &mut channel, &offer)?;
        if read_encrypted(&mut socket, &mut channel)? != b"ready" {
            return Ok(());
        }
        for part in text.as_bytes().chunks(MAX_FRAME - 16) {
            if !valid() || !self.clipboard_allowed(id) {
                return Ok(());
            }
            write_encrypted(&mut socket, &mut channel, part)?;
        }
        Ok(())
    }
}

fn size(request: &[u8]) -> Option<usize> {
    let n = u32::from_be_bytes(request.strip_prefix(HEADER)?.try_into().ok()?) as usize;
    (1..=MAX).contains(&n).then_some(n)
}

pub(super) fn receive(
    socket: &mut TcpStream,
    channel: &mut TransportState,
    request: &[u8],
    peer: &PairedDevice,
    allowed: impl Fn() -> bool,
) -> Result<(), String> {
    let n = size(request).ok_or("invalid offer")?;
    if !allowed() || !desktop::interactive() || WINDOW.load(Ordering::Acquire) == 0 {
        return Err("disabled".into());
    }
    let original = sequence();
    let started = Instant::now();
    write_encrypted(socket, channel, b"ready")?;
    let mut data = Vec::with_capacity(n);
    while data.len() < n {
        if !allowed() || started.elapsed() > Duration::from_secs(5) {
            return Err("expired".into());
        }
        let block = read_encrypted(socket, channel)?;
        if block.len() != (n - data.len()).min(MAX_FRAME - 16) {
            return Err("invalid chunk".into());
        }
        data.extend_from_slice(&block);
    }
    let text = std::str::from_utf8(&data).map_err(|_| "invalid text")?;
    if !usable(text)
        || !allowed()
        || !desktop::interactive()
        || started.elapsed() > Duration::from_secs(6)
    {
        return Ok(());
    }
    if write_text(text, original) {
        let name = peer
            .remark
            .as_ref()
            .unwrap_or(&peer.name)
            .chars()
            .take(20)
            .collect();
        *NOTICE.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), name));
    }
    Ok(())
}

fn sequence() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}
fn format(name: &str) -> u32 {
    let wide: Vec<_> = name.encode_utf16().chain(Some(0)).collect();
    unsafe { RegisterClipboardFormatW(wide.as_ptr()) }
}
struct Open;
impl Open {
    fn get() -> Option<Self> {
        let hwnd = WINDOW.load(Ordering::Acquire) as HWND;
        for _ in 0..4 {
            if !hwnd.is_null() && unsafe { OpenClipboard(hwnd) } != 0 {
                return Some(Self);
            }
            thread::sleep(Duration::from_millis(8));
        }
        None
    }
    fn has(&self, id: u32) -> bool {
        id != 0 && unsafe { IsClipboardFormatAvailable(id) } != 0
    }
    fn put(&self, id: u32, data: &[u8]) -> bool {
        if id == 0 {
            return false;
        }
        unsafe {
            let handle = GlobalAlloc(GMEM_MOVEABLE, data.len());
            if handle.is_null() {
                return false;
            }
            let ptr = GlobalLock(handle);
            if ptr.is_null() {
                GlobalFree(handle);
                return false;
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), ptr.cast(), data.len());
            GlobalUnlock(handle);
            if SetClipboardData(id, handle).is_null() {
                GlobalFree(handle);
                return false;
            }
        }
        true
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

fn read_text(expected: u32) -> Option<String> {
    let clip = Open::get()?;
    if sequence() != expected
        || !clip.has(TEXT)
        || [
            2,
            8,
            15,
            17,
            format("PNG"),
            format(MARK),
            format(EXCLUDE),
            format("CanIncludeInClipboardHistory"),
            format("CanUploadToCloudClipboard"),
        ]
        .into_iter()
        .any(|id| clip.has(id))
    {
        return None;
    }
    let result = unsafe {
        let handle = GetClipboardData(TEXT);
        if handle.is_null() {
            return None;
        }
        let len = GlobalSize(handle) / 2;
        if len == 0 || len > MAX + 64 {
            return None;
        }
        let ptr = GlobalLock(handle) as *const u16;
        if ptr.is_null() {
            return None;
        }
        let data = std::slice::from_raw_parts(ptr, len);
        let result = data
            .iter()
            .position(|u| *u == 0)
            .and_then(|n| String::from_utf16(&data[..n]).ok());
        GlobalUnlock(handle);
        result
    };
    result.filter(|s| usable(s))
}
fn write_text(text: &str, expected: u32) -> bool {
    let Some(clip) = Open::get() else {
        return false;
    };
    if sequence() != expected || unsafe { EmptyClipboard() } == 0 {
        return false;
    }
    if !clip.put(format(MARK), &1u32.to_ne_bytes())
        || !clip.put(format(EXCLUDE), &0u32.to_ne_bytes())
    {
        return false;
    }
    let data: Vec<_> = text
        .encode_utf16()
        .chain(Some(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    if !clip.put(TEXT, &data) {
        return false;
    }
    *IMPORTED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    true
}
pub(crate) fn watch(
    hwnd: usize,
    core: Arc<PairingCore>,
    route: impl Fn(&str) -> Option<OutboundPeer> + Send + 'static,
) {
    WINDOW.store(hwnd, Ordering::Release);
    let mut seq = sequence();
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(180));
        let expired = |t: Instant| t.elapsed() >= Duration::from_secs(120);
        if IMPORTED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some_and(expired)
        {
            if let Some(clip) = Open::get() {
                let mut imported = IMPORTED.lock().unwrap_or_else(|e| e.into_inner());
                if imported.is_some_and(expired)
                    && (!clip.has(format(MARK)) || unsafe { EmptyClipboard() } != 0)
                {
                    *imported = None;
                }
            }
        }
        let observed = sequence();
        if observed == seq {
            continue;
        }
        seq = observed;
        let targets: Vec<_> = core
            .recipients()
            .into_iter()
            .filter_map(|(id, d)| route(&d).map(|p| (id, p)))
            .collect();
        if targets.is_empty() || !desktop::interactive() {
            continue;
        }
        let Some(text) = read_text(seq) else { continue };
        let start = Instant::now();
        for (id, peer) in targets {
            let valid = || {
                sequence() == seq
                    && start.elapsed() < Duration::from_secs(6)
                    && route(&peer.discovery_id).is_some()
                    && desktop::interactive()
            };
            if valid() {
                let _ = core.send_clip(peer.clone(), &id, &text, valid);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clipboard_limits() {
        assert_eq!(size(b"QCL1\0\x01\0\0"), Some(MAX));
        assert_eq!(size(b"QCL1\0\0\0\0"), None);
        assert_eq!(size(b"QCL1\0\x01\0\x01"), None);
        assert!(usable("你好\nhttps://example.org/🌈"));
        for value in ["123456", "验证码 556677", "a\0b", "file:///tmp/file", " "] {
            assert!(!usable(value));
        }
        assert!(!usable(&"语".repeat(22000)));
    }
}
