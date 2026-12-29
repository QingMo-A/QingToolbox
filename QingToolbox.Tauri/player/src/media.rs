use crate::library::{self, Entry};
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::RwLock,
};
use tauri::http::{Request, Response};

#[derive(Default)]
pub struct Files(RwLock<HashMap<PathBuf, usize>>, RwLock<Vec<PathBuf>>);
impl Files {
    pub fn remember(&self, items: &[Entry]) {
        let mut keys = self.0.write().unwrap();
        let mut paths = self.1.write().unwrap();
        for row in items {
            for p in std::iter::once(&row.path).chain(row.cover.as_ref()) {
                keys.entry(p.clone()).or_insert_with(|| {
                    paths.push(p.clone());
                    paths.len() - 1
                });
            }
        }
    }
    pub fn id(&self, p: &Path) -> Option<usize> {
        self.0.read().ok()?.get(p).copied()
    }
    pub fn get(&self, id: usize) -> Option<PathBuf> {
        self.1.read().ok()?.get(id).cloned()
    }
}

fn mime(path: &Path) -> &'static str {
    match path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
        .as_str()
    {
        "mp4" | "m4v" | "f4v" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mov" | "qt" => "video/quicktime",
        "3gp" | "3gpp" => "video/3gpp",
        "3g2" | "3gp2" => "video/3gpp2",
        "ogv" | "ogm" => "video/ogg",
        "h264" | "264" | "avc" => "video/h264",
        "h265" | "265" | "hevc" => "video/h265",
        "h266" | "vvc" => "video/h266",
        "asf" => "video/x-ms-asf",
        "mxf" => "application/mxf",
        "rm" | "rmvb" => "application/vnd.rn-realmedia",
        "avi" => "video/x-msvideo",
        "flv" => "video/x-flv",
        "ts" | "m2ts" | "mts" | "m2t" | "trp" | "tp" => "video/mp2t",
        "wmv" => "video/x-ms-wmv",
        "mpg" | "mpeg" | "vob" | "m2v" | "m1v" | "mpv" | "mpv2" | "vro" => "video/mpeg",
        "mp3" | "mp2" | "mp1" | "mpa" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "m4a" | "m4b" | "m4r" => "audio/mp4",
        "aif" | "aiff" | "aifc" => "audio/x-aiff",
        "mka" => "audio/x-matroska",
        "weba" => "audio/webm",
        "caf" => "audio/x-caf",
        "ape" => "audio/ape",
        "wv" => "audio/wavpack",
        "ac3" => "audio/ac3",
        "eac3" | "ec3" => "audio/eac3",
        "dts" => "audio/vnd.dts",
        "dtshd" => "audio/vnd.dts.hd",
        "amr" => "audio/amr",
        "awb" => "audio/amr-wb",
        "flac" => "audio/flac",
        "aac" | "adts" => "audio/aac",
        "wma" => "audio/x-ms-wma",
        "jpeg" | "jpg" | "jfif" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        _ => "application/octet-stream",
    }
}
fn bounds(input: &str, len: u64) -> Option<(u64, u64)> {
    let (left, right) = input.strip_prefix("bytes=")?.split_once('-')?;
    let end = len.checked_sub(1)?;
    let start = if left.is_empty() {
        len.saturating_sub(right.parse().ok()?)
    } else {
        left.parse().ok()?
    };
    let last = if right.is_empty() || left.is_empty() {
        end
    } else {
        end.min(right.parse().ok()?)
    };
    (start <= last).then_some((start, last.min(start.saturating_add(2 * 1024 * 1024 - 1))))
}

pub fn response(path: &Path, req: Request<Vec<u8>>) -> Option<Response<Vec<u8>>> {
    if library::canonical(path)?.as_path() != path {
        return None;
    }
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    if len == 0 {
        return None;
    }
    let mut out = Response::builder()
        .header("Content-Type", mime(path))
        .header("Accept-Ranges", "bytes")
        .header("X-Content-Type-Options", "nosniff")
        .header("Cache-Control", "no-store")
        .header("Access-Control-Allow-Origin", "http://tauri.localhost");
    if req.method() == "HEAD" {
        return out.header("Content-Length", len).body(vec![]).ok();
    }
    let size = if let Some(r) = req.headers().get("range") {
        let Some((from, to)) = bounds(r.to_str().ok()?, len) else {
            return out
                .status(416)
                .header("Content-Range", format!("bytes */{len}"))
                .body(vec![])
                .ok();
        };
        f.seek(SeekFrom::Start(from)).ok()?;
        out = out
            .status(206)
            .header("Content-Range", format!("bytes {from}-{to}/{len}"));
        to - from + 1
    } else if library::kind(path) != Some("image") && len > 2 * 1024 * 1024 {
        out = out
            .status(206)
            .header("Content-Range", format!("bytes 0-2097151/{len}"));
        2 * 1024 * 1024
    } else if len > 128 * 1024 * 1024 {
        return None;
    } else {
        len
    };
    let mut data = vec![0; size as usize];
    f.read_exact(&mut data).ok()?;
    out.header("Content-Length", size).body(data).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranges() {
        assert_eq!(bounds("bytes=0-", 8_000_000_000), Some((0, 2097151)));
        assert_eq!(
            bounds("bytes=7999999995-", 8_000_000_000),
            Some((7999999995, 7999999999))
        );
        assert_eq!(bounds("bytes=-3", 20), Some((17, 19)));
        assert_eq!(bounds("bytes=3-4", 20), Some((3, 4)));
        for v in [
            "bytes=4-3",
            "bytes=22-",
            "bytes=-0",
            "bytes=0-2,4-6",
            "items=2-3",
        ] {
            assert_eq!(bounds(v, 20), None)
        }
    }
}
