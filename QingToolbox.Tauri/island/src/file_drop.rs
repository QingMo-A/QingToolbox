use crate::{overlay::Bounds, win32::IslandWindow};
use std::{
    cell::RefCell,
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, POINTL},
    System::{
        Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL},
        Ole::*,
        SystemServices::MODIFIERKEYS_FLAGS,
    },
};
use windows_core::{implement, Ref, Result};
use windows_sys::Win32::UI::{
    Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON},
    Shell::DragQueryFileW,
    WindowsAndMessaging::*,
};

#[derive(Clone, Debug, serde::Serialize, PartialEq)]
pub struct Target {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub intimate: bool,
}
struct Host {
    drag: fn() -> bool,
    targets: Box<dyn Fn() -> Vec<Target> + Sync + Send>,
    send: Box<dyn Fn(Target, Vec<PathBuf>) + Sync + Send>,
}
static HOST: OnceLock<Host> = OnceLock::new();
pub fn bind(
    drag: fn() -> bool,
    targets: impl Fn() -> Vec<Target> + Sync + Send + 'static,
    send: impl Fn(Target, Vec<PathBuf>) + Sync + Send + 'static,
) {
    let _ = HOST.set(Host {
        drag,
        targets: Box::new(targets),
        send: Box::new(send),
    });
}
static STATUS: Mutex<Option<(String, Instant)>> = Mutex::new(None);
static PROGRESS: Mutex<Option<(u8, u8, Option<u8>)>> = Mutex::new(None);
pub fn progress(index: u8, total: u8, percent: Option<u8>) {
    if index > 0 && index <= total && total <= 100 && percent.unwrap_or_default() <= 100 {
        if let Ok(mut p) = PROGRESS.lock() {
            *p = Some((index, total, percent));
        }
    }
}
pub fn feedback(phase: &str) {
    if let Ok(mut status) = STATUS.lock() {
        if let Ok(mut p) = PROGRESS.lock() {
            *p = None;
        }
        *status = match phase {
            "sending" | "success" | "attention" => Some((phase.to_owned(), Instant::now())),
            _ => None,
        };
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Face {
    Devices(Vec<Target>, usize, usize, Option<usize>),
    Sending(String, u64, Option<(u8, u8, Option<u8>)>),
}
pub(crate) const PAGE: usize = 4;
impl Face {
    pub fn size(&self) -> (f64, f64) {
        match self {
            Self::Devices(_, _, total, _) => {
                ((PAGE.min(*total) as f64 * 94. + 24.).max(236.), 114.)
            }
            Self::Sending(..) => (188., 36.),
        }
    }
}
#[derive(Default)]
struct Panel {
    items: Vec<Target>,
    active: bool,
    entered: bool,
    cancelled: bool,
    released: Option<Instant>,
    first: usize,
    hover: Option<usize>,
    bounds: Bounds,
    scale: f64,
    changed: Option<Instant>,
    registered: Vec<isize>,
    wheel: isize,
    delta: i32,
}
thread_local! {static PANEL:RefCell<Panel>=RefCell::new(Panel::default());}
impl Panel {
    fn count(&self) -> usize {
        (self.items.len() - self.first).min(PAGE)
    }
    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        if !self.active || self.scale <= 0. || !self.bounds.contains(x, y) {
            return None;
        }
        let w = self.bounds.width as f64 / self.scale;
        if self.bounds.height as f64 / self.scale < 102. || w < self.count() as f64 * 94. {
            return None;
        }
        let u = (x - self.bounds.x) as f64 / self.scale - (w - self.count() as f64 * 94.) / 2.;
        let v = (y - self.bounds.y) as f64 / self.scale;
        let i = (u / 94.).floor() as usize;
        (u >= 0.
            && i < self.count()
            && (3.0..91.).contains(&(u % 94.))
            && (34.0..102.).contains(&v))
        .then_some(self.first + i)
    }
    fn target(&self, pt: &POINTL) -> Option<Target> {
        let hit = self.hit(pt.x, pt.y)?;
        if !self.entered
            || self.hover != Some(hit)
            || self
                .changed
                .is_some_and(|t| t.elapsed() < Duration::from_millis(90))
        {
            return None;
        }
        self.items.get(hit).cloned()
    }
    fn scroll(&mut self, delta: i32) {
        self.delta += delta;
        let pages = self.delta / 120;
        self.delta %= 120;
        if pages == 0 {
            return;
        }
        let last = self.items.len().saturating_sub(1) / PAGE;
        let first = ((self.first / PAGE) as i32 - pages).clamp(0, last as i32) as usize * PAGE;
        if first != self.first {
            self.first = first;
            self.hover = None;
            self.changed = Some(Instant::now());
        }
    }
}
unsafe extern "system" fn wheel(code: i32, msg: usize, data: isize) -> isize {
    if code >= 0 && msg == WM_MOUSEWHEEL as usize && data != 0 {
        let m = &*(data as *const MSLLHOOKSTRUCT);
        if PANEL.with(|p| {
            let Ok(mut p) = p.try_borrow_mut() else {
                return false;
            };
            if p.active && p.items.len() > PAGE && p.bounds.contains(m.pt.x, m.pt.y) {
                p.scroll((m.mouseData >> 16) as i16 as i32);
                return true;
            }
            false
        }) {
            return 1;
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, msg, data)
}
pub(crate) struct Apartment(bool);
impl Apartment {
    pub fn new() -> Self {
        Self(unsafe { OleInitialize(None) }.is_ok())
    }
    pub fn register(&self, window: &IslandWindow) {
        if !self.0 || HOST.get().is_none() {
            return;
        }
        for h in window.drop_handles() {
            if h.is_null() || PANEL.with(|p| p.borrow().registered.contains(&(h as isize))) {
                continue;
            }
            let drop: IDropTarget = Files.into();
            if unsafe { RegisterDragDrop(HWND(h), &drop) }.is_ok() {
                PANEL.with(|p| p.borrow_mut().registered.push(h as isize))
            }
        }
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        stop();
        if self.0 {
            unsafe { OleUninitialize() }
        }
    }
}
pub(crate) fn unregister(window: &IslandWindow) {
    for h in window.drop_handles() {
        if !h.is_null()
            && PANEL.with(|p| {
                let mut p = p.borrow_mut();
                let Some(i) = p.registered.iter().position(|&x| x == h as isize) else {
                    return false;
                };
                p.registered.swap_remove(i);
                true
            })
        {
            unsafe {
                let _ = RevokeDragDrop(HWND(h));
            }
        }
    }
}
fn stop() {
    let hook = PANEL.with(|p| {
        let mut p = p.borrow_mut();
        p.active = false;
        p.entered = false;
        p.hover = None;
        p.items.clear();
        p.first = 0;
        p.delta = 0;
        p.released = None;
        std::mem::take(&mut p.wheel)
    });
    if hook != 0 {
        unsafe {
            UnhookWindowsHookEx(hook as _);
        }
    }
}
pub(crate) fn place(anchor: Bounds, mut panel: Bounds, m: crate::display::MonitorMetrics, scale: f64) -> Bounds {
    let gap = m.to_physical(12. * scale);
    let right = m.x + m.width as i32;
    let bottom = m.y + m.height as i32;
    panel.x = (anchor.x + (anchor.width - panel.width) / 2)
        .clamp(m.x, (right - panel.width).max(m.x));
    let below = anchor.y + anchor.height + gap;
    let above = anchor.y - gap - panel.height;
    panel.y = if below + panel.height <= bottom || above < m.y {
        below.min(bottom - panel.height).max(m.y)
    } else {
        above
    };
    panel
}

#[test]
fn tray_follows_main_island_and_stays_on_monitor() {
    let m = crate::display::MonitorMetrics { x: -1920, y: 0, width: 1920, height: 1080, scale: 1.25, primary: false };
    let mut a = Bounds { x: -1200, y: 8, width: 400, height: 40 };
    let b = Bounds { width: 300, height: 150, ..Default::default() };
    let p = place(a, b, m, 1.);
    assert_eq!((p.x, p.y), (-1150, 63));
    a.y = 1030;
    a.width = 100;
    a.x = -110;
    let p = place(a, b, m, 1.);
    assert_eq!((p.x, p.y), (-300, 865));
}

pub(crate) fn layout(bounds: Bounds, scale: f64) {
    PANEL.with(|p| {
        let mut p = p.borrow_mut();
        if p.bounds != bounds || p.scale != scale {
            p.hover = None;
            p.bounds = bounds;
            p.scale = scale;
        }
    });
}
pub(crate) fn tick(visible: bool, reduced: bool) -> Option<Face> {
    let host = HOST.get()?;
    if !visible {
        stop();
        return None;
    }
    let down = unsafe { GetAsyncKeyState(VK_LBUTTON as i32) < 0 };
    let escape = unsafe { GetAsyncKeyState(VK_ESCAPE as i32) < 0 };
    let (active, cancelled) = PANEL.with(|p| {
        let mut p = p.borrow_mut();
        if !down {
            p.cancelled = false
        } else if escape {
            p.cancelled = true
        }
        (p.active, p.cancelled)
    });
    if active
        && (cancelled
            || (!down
                && PANEL.with(|p| {
                    p.borrow_mut()
                        .released
                        .get_or_insert_with(Instant::now)
                        .elapsed()
                        > Duration::from_millis(160)
                })))
    {
        stop()
    } else if !active && down && !cancelled && ((host.drag)() || PANEL.with(|p| p.borrow().entered))
    {
        let items = (host.targets)();
        let hook = if items.len() > PAGE {
            (unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(wheel), std::ptr::null_mut(), 0) })
                as isize
        } else {
            0
        };
        PANEL.with(|p| {
            let mut p = p.borrow_mut();
            p.active = true;
            p.items = items;
            p.wheel = hook;
            p.changed = Some(Instant::now());
            p.bounds = Bounds::default();
        })
    }
    if let Some(face) = PANEL.with(|p| {
        let mut p = p.borrow_mut();
        if !p.active {
            return None;
        }
        if p.entered && down {
            p.hover = IslandWindow::cursor_position().and_then(|(x, y)| p.hit(x, y));
        }
        Some(Face::Devices(
            p.items[p.first..p.first + p.count()].to_vec(),
            p.first,
            p.items.len(),
            p.hover,
        ))
    }) {
        return Some(face);
    }
    let status = STATUS.lock().ok()?;
    let (phase, start) = status.as_ref()?;
    let ms = start.elapsed().as_millis() as u64;
    if phase != "sending" && ms >= 1800 {
        return None;
    }
    Some(Face::Sending(
        phase.clone(),
        if reduced {
            1000
        } else if phase != "sending" {
            ms.min(1000) / 33
        } else {
            ms / 33
        },
        PROGRESS.lock().ok().and_then(|p| *p),
    ))
}

fn format() -> FORMATETC {
    FORMATETC {
        cfFormat: 15,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}
unsafe fn files(data: &IDataObject) -> Option<Vec<PathBuf>> {
    use std::os::windows::ffi::OsStringExt;
    let mut medium = data.GetData(&format()).ok()?;
    let result = (|| {
        if medium.tymed != TYMED_HGLOBAL.0 as u32 {
            return None;
        }
        let h = medium.u.hGlobal.0;
        let count = DragQueryFileW(h, u32::MAX, std::ptr::null_mut(), 0);
        if count == 0 || count > 100 {
            return Some(Vec::new());
        }
        let mut paths = Vec::new();
        for i in 0..count {
            let len = DragQueryFileW(h, i, std::ptr::null_mut(), 0);
            if !(1..=32767).contains(&len) {
                return None;
            }
            let mut buf = vec![0; len as usize + 1];
            if DragQueryFileW(h, i, buf.as_mut_ptr(), len + 1) != len {
                return None;
            }
            paths.push(PathBuf::from(std::ffi::OsString::from_wide(
                &buf[..len as usize],
            )));
        }
        Some(paths)
    })();
    ReleaseStgMedium(&mut medium);
    result
}
#[implement(IDropTarget)]
struct Files;
impl IDropTarget_Impl for Files_Impl {
    fn DragEnter(
        &self,
        data: Ref<'_, IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        e: *mut DROPEFFECT,
    ) -> Result<()> {
        let ok = data
            .as_ref()
            .is_some_and(|d| unsafe { d.QueryGetData(&format()).is_ok() });
        PANEL.with(|p| {
            let mut p = p.borrow_mut();
            p.entered = ok;
            p.released = None;
        });
        self.DragOver(keys, pt, e)
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, pt: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        let accepted = PANEL.with(|p| {
            let mut p = p.borrow_mut();
            p.hover = if p.entered { p.hit(pt.x, pt.y) } else { None };
            p.entered && p.hover.is_some()
        });
        unsafe {
            *e = if accepted {
                *e & DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            }
        };
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        PANEL.with(|p| {
            let mut p = p.borrow_mut();
            p.entered = false;
            p.hover = None;
        });
        Ok(())
    }
    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        e: *mut DROPEFFECT,
    ) -> Result<()> {
        let copy = unsafe { (*e & DROPEFFECT_COPY) != DROPEFFECT_NONE };
        unsafe { *e = DROPEFFECT_NONE }
        let target = PANEL.with(|p| p.borrow().target(pt));
        stop();
        PANEL.with(|p| p.borrow_mut().cancelled = true);
        if let (true, Some(device), Some(host), Some(obj)) =
            (copy, target, HOST.get(), data.as_ref())
        {
            if let Some(paths) = unsafe { files(obj) } {
                (host.send)(device, paths);
                unsafe { *e = DROPEFFECT_COPY }
            }
        }
        Ok(())
    }
}
#[test]
fn explorer_multifile_payload_keeps_both_paths() {
    use windows_core::Interface;
    use std::{ffi::c_void,os::windows::ffi::OsStrExt,ptr};
    #[link(name="shell32")]
    extern "system" {
        fn ILCreateFromPathW(path:*const u16)->*mut c_void;
        fn ILFree(id:*const c_void);
        fn ILFindLastID(id:*const c_void)->*const c_void;
        fn SHCreateDataObject(folder:*const c_void,count:u32,items:*const *const c_void,inner:*mut c_void,iid:*const windows_core::GUID,out:*mut *mut c_void)->i32;
    }
    let ole=Apartment::new();
    assert!(ole.0);
    let root=PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let paths=[root.join("Cargo.toml"),root.join("Cargo.lock")];
    unsafe{
        let ids=paths.each_ref().map(|path|{
            let wide=path.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
            ILCreateFromPathW(wide.as_ptr()).cast_const()
        });
        assert!(ids.iter().all(|p|!p.is_null()));
        let mut raw=ptr::null_mut();
        let folder=ILCreateFromPathW(root.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>().as_ptr());
        let children=ids.map(|id|ILFindLastID(id));
        let hr=SHCreateDataObject(folder,2,children.as_ptr(),ptr::null_mut(),&IDataObject::IID,&mut raw);
        ILFree(folder);
        for id in ids{ILFree(id)}
        assert_eq!(hr,0);
        let object=IDataObject::from_raw(raw);
        assert_eq!(files(&object).unwrap(),paths);
    }
}
#[test]
fn centered_hit_and_scroll_guard() {
    let mut p = Panel {
        items: (0..6)
            .map(|i| Target {
                id: i.to_string(),
                name: String::new(),
                platform: String::new(),
                intimate: false,
            })
            .collect(),
        active: true,
        entered: true,
        bounds: Bounds {
            x: -800,
            y: 100,
            width: 800,
            height: 228,
        },
        scale: 2.,
        ..Default::default()
    };
    assert_eq!(p.hit(-682, 220), Some(0));
    assert_eq!(p.hit(-588, 220), None);
    assert_eq!(p.hit(-400, 110), None);
    p.scroll(-120);
    assert_eq!(p.hit(-682, 220), None);
    assert_eq!(p.hit(-494, 220), Some(4));
    let pt = POINTL { x: -494, y: 220 };
    p.hover = Some(4);
    assert!(p.target(&pt).is_none());
    p.changed = None;
    assert_eq!(p.target(&pt).unwrap().id, "4");
    p.entered = false;
    assert!(p.target(&pt).is_none());
}

#[test]
fn registers_and_releases_layered_and_glass_targets() {
    use crate::settings::SurfaceStyle;
    let ole = Apartment::new();
    assert!(ole.0);
    for style in [
        SurfaceStyle::Solid,
        SurfaceStyle::Frosted,
        SurfaceStyle::Liquid,
        SurfaceStyle::Jelly,
    ] {
        let window = IslandWindow::create(style).unwrap();
        for h in window.drop_handles().into_iter().filter(|h| !h.is_null()) {
            let target: IDropTarget = Files.into();
            unsafe {
                RegisterDragDrop(HWND(h), &target).unwrap();
                RevokeDragDrop(HWND(h)).unwrap();
            }
        }
    }
}
