//! Use Shell thumbnails on a dedicated apartment, separate from mpv and WebView.
use crate::library;
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{sync_channel, SyncSender},
};
use tauri::{http::Response, UriSchemeResponder};
use windows::{
    core::HSTRING,
    Win32::{Foundation::SIZE, Graphics::Gdi::*, System::Com::*, UI::Shell::*},
};

pub type Sender = SyncSender<(PathBuf, UriSchemeResponder)>;
pub fn worker() -> Sender {
    let (tx, rx) = sync_channel::<(PathBuf, UriSchemeResponder)>(48);
    std::thread::spawn(move || {
        let ready = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
        for (path, responder) in rx {
            let data = ready.then(|| preview(&path)).flatten();
            respond(responder, data);
        }
        if ready {
            unsafe { CoUninitialize() }
        }
    });
    tx
}
pub fn submit(tx: &Sender, path: PathBuf, responder: UriSchemeResponder) {
    if let Err(err) = tx.try_send((path, responder)) {
        let (_, responder) = match err {
            std::sync::mpsc::TrySendError::Full(job)
            | std::sync::mpsc::TrySendError::Disconnected(job) => job,
        };
        respond(responder, None);
    }
}
fn respond(responder: UriSchemeResponder, data: Option<Vec<u8>>) {
    responder.respond(
        Response::builder()
            .status(if data.is_some() { 200 } else { 404 })
            .header("Content-Type", "image/jpeg")
            .header("Cache-Control", "no-store")
            .header("X-Content-Type-Options", "nosniff")
            .body(data.unwrap_or_default())
            .unwrap(),
    )
}
fn preview(path: &Path) -> Option<Vec<u8>> {
    if library::kind(path).is_none() || library::canonical(path)?.as_path() != path {
        return None;
    }
    unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None).ok()?;
        let bitmap = factory
            .GetImage(SIZE { cx: 480, cy: 480 }, SIIGBF_THUMBNAILONLY)
            .ok()?;
        let result = jpeg(bitmap);
        let _ = DeleteObject(bitmap.into());
        result
    }
}
unsafe fn jpeg(bitmap: HBITMAP) -> Option<Vec<u8>> {
    let mut desc = BITMAP::default();
    if GetObjectW(
        bitmap.into(),
        size_of::<BITMAP>() as i32,
        Some((&mut desc as *mut BITMAP).cast()),
    ) == 0
    {
        return None;
    }
    let (w, h) = (desc.bmWidth, desc.bmHeight);
    if !(1..=1024).contains(&w) || !(1..=1024).contains(&h) {
        return None;
    }
    let mut info = BITMAPINFO::default();
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: -h,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    let dc = CreateCompatibleDC(None);
    if dc.is_invalid() {
        return None;
    }
    let rows = GetDIBits(
        dc,
        bitmap,
        0,
        h as u32,
        Some(pixels.as_mut_ptr().cast()),
        &mut info,
        DIB_RGB_COLORS,
    );
    let _ = DeleteDC(dc);
    if rows != h {
        return None;
    }
    let mut bytes = Vec::new();
    jpeg_encoder::Encoder::new(&mut bytes, 84)
        .encode(&pixels, w as u16, h as u16, jpeg_encoder::ColorType::Bgra)
        .ok()?;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shell_thumbnail() {
        let path = std::env::temp_dir().join(format!("qing-thumb-{}.jpg", std::process::id()));
        let rgb = [41u8, 110, 83].repeat(640 * 360);
        jpeg_encoder::Encoder::new_file(&path, 85)
            .unwrap()
            .encode(&rgb, 640, 360, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        let path = library::canonical(&path).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::scope(|s| {
            s.spawn(|| unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
                tx.send(preview(&path)).unwrap();
                CoUninitialize();
            });
        });
        std::fs::remove_file(&path).unwrap();
        let data = rx.recv().unwrap().unwrap();
        assert_eq!(&data[..2], &[255, 216]);
    }
}
