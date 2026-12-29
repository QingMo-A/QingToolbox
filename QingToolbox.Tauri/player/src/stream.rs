//! One progressive download, one read-only libmpv stream. No HTTP listener or
//! unvalidated URL is exposed to the decoder. See bundled mpv/stream_cb.h.
use std::{
    ffi::{c_char, c_void, CStr},
    fs::File,
    io::{Read, Seek, SeekFrom},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    },
    time::Duration,
};

#[derive(Default)]
struct Progress {
    written: u64,
    done: bool,
    failed: bool,
}
pub struct Audio {
    file: Mutex<File>,
    total: Option<u64>,
    state: Mutex<Progress>,
    wake: Condvar,
    stop: Arc<AtomicBool>,
}
impl Audio {
    pub fn for_format(file: File, ext: &str, len: u64, stop: Arc<AtomicBool>) -> Arc<Self> {
        // Ogg demuxers probe the final page before decoding if size is known.
        // Treat the first playback as a pipe; cache hits use a normal file.
        let total = (!matches!(ext, "ogg" | "opus")).then_some(len);
        Self::new(file, total, stop)
    }
    pub fn new(file: File, total: Option<u64>, stop: Arc<AtomicBool>) -> Arc<Self> {
        Arc::new(Self {
            file: Mutex::new(file),
            total,
            state: Mutex::default(),
            wake: Condvar::new(),
            stop,
        })
    }
    pub fn publish(&self, size: u64) {
        self.state.lock().unwrap().written = size;
        self.wake.notify_all();
    }
    pub fn finish(&self, success: bool) {
        let mut s = self.state.lock().unwrap();
        s.done = true;
        s.failed = !success;
        self.wake.notify_all();
    }
    pub fn failed(&self) -> bool {
        self.state.lock().unwrap().failed
    }
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

#[derive(Default)]
pub struct Slot(Mutex<Option<(u32, Arc<Audio>)>>);
impl Slot {
    pub fn install(&self, job: u32, audio: Arc<Audio>) {
        let mut slot = self.0.lock().unwrap();
        if !audio.stopped() {
            *slot = Some((job, audio));
        }
    }
    pub fn release(&self, audio: &Arc<Audio>) {
        let mut slot = self.0.lock().unwrap();
        if slot.as_ref().is_some_and(|(_, a)| Arc::ptr_eq(a, audio)) {
            *slot = None;
        }
    }
    pub fn lookup(&self, job: u32) -> Option<Arc<Audio>> {
        self.0
            .lock()
            .ok()?
            .as_ref()
            .filter(|(j, a)| *j == job && !a.stopped())
            .map(|(_, a)| a.clone())
    }
    pub fn register(&self, ctx: usize) -> bool {
        unsafe {
            mpv_stream_cb_add_ro(
                ctx,
                c"qingbuffer".as_ptr(),
                self as *const _ as *mut c_void,
                open,
            ) == 0
        }
    }
}
struct Reader {
    audio: Arc<Audio>,
    pos: Mutex<u64>,
    cancelled: AtomicBool,
}
impl Reader {
    fn read(&self, dst: &mut [u8]) -> Option<usize> {
        let a = &self.audio;
        let mut pos = self.pos.lock().ok()?;
        let mut s = a.state.lock().ok()?;
        loop {
            if self.cancelled.load(Ordering::Relaxed) || a.stopped() || s.failed {
                return None;
            }
            if *pos < s.written {
                break;
            }
            if s.done || a.total.is_some_and(|n| *pos >= n) {
                return Some(0);
            }
            s = a.wake.wait_timeout(s, Duration::from_millis(100)).ok()?.0;
        }
        let n = dst.len().min((s.written - *pos) as usize);
        drop(s);
        let mut file = a.file.lock().ok()?;
        file.seek(SeekFrom::Start(*pos)).ok()?;
        let size = file.read(&mut dst[..n]).ok()?;
        *pos += size as u64;
        Some(size)
    }
}

// ABI matches libmpv 0.41.0. mpv owns one boxed Reader until close. The
// cancellation callback may run concurrently and must never take a lock.
#[repr(C)]
struct Info {
    cookie: *mut c_void,
    read: unsafe extern "C" fn(*mut c_void, *mut u8, u64) -> i64,
    seek: unsafe extern "C" fn(*mut c_void, i64) -> i64,
    size: unsafe extern "C" fn(*mut c_void) -> i64,
    close: unsafe extern "C" fn(*mut c_void),
    cancel: unsafe extern "C" fn(*mut c_void),
}
extern "C" {
    fn mpv_stream_cb_add_ro(
        ctx: usize,
        protocol: *const c_char,
        data: *mut c_void,
        open: unsafe extern "C" fn(*mut c_void, *mut c_char, *mut Info) -> i32,
    ) -> i32;
}
unsafe extern "C" fn open(data: *mut c_void, uri: *mut c_char, out: *mut Info) -> i32 {
    let Some(job) = CStr::from_ptr(uri)
        .to_str()
        .ok()
        .and_then(|s| s.strip_prefix("qingbuffer://"))
        .and_then(|s| s.parse().ok())
    else {
        return -13;
    };
    let Some(audio) = (&*data.cast::<Slot>()).lookup(job) else {
        return -13;
    };
    let reader = Reader {
        audio,
        pos: Mutex::new(0),
        cancelled: AtomicBool::new(false),
    };
    out.write(Info {
        cookie: Box::into_raw(Box::new(reader)).cast(),
        read,
        seek,
        size,
        close,
        cancel,
    });
    0
}
unsafe extern "C" fn read(ptr: *mut c_void, dst: *mut u8, n: u64) -> i64 {
    if n == 0 {
        return 0;
    }
    if dst.is_null() {
        return -1;
    }
    let len = n.min(1024 * 1024) as usize;
    std::ptr::write_bytes(dst, 0, len);
    let bytes = std::slice::from_raw_parts_mut(dst, len);
    (&*ptr.cast::<Reader>())
        .read(bytes)
        .map_or(-1, |n| n as i64)
}
unsafe extern "C" fn seek(ptr: *mut c_void, offset: i64) -> i64 {
    let r = &*ptr.cast::<Reader>();
    if offset < 0 || r.cancelled.load(Ordering::Relaxed) || r.audio.stopped() {
        return -1;
    }
    if r.audio.total.is_none() {
        return -18;
    }
    // Decline speculative seeks into the unwritten tail (Ogg duration probe).
    // Once the bytes arrive the same absolute seek can succeed.
    if !r.audio.state.lock().is_ok_and(|s| offset as u64 <= s.written) {
        return -18;
    }
    if let Ok(mut pos) = r.pos.lock() {
        *pos = offset as u64;
        offset
    } else {
        -1
    }
}
unsafe extern "C" fn size(ptr: *mut c_void) -> i64 {
    (&*ptr.cast::<Reader>())
        .audio
        .total
        .map_or(-18, |n| n as i64)
}
unsafe extern "C" fn cancel(ptr: *mut c_void) {
    let r = &*ptr.cast::<Reader>();
    r.cancelled.store(true, Ordering::Relaxed);
    r.audio.wake.notify_all();
}
unsafe extern "C" fn close(ptr: *mut c_void) {
    drop(Box::from_raw(ptr.cast::<Reader>()));
}
