use super::{Engine, Player};
use crate::library;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::State;

const SUBTITLES: &[&str] = &["srt", "ass", "ssa", "vtt", "sup"];
const CHANGED: &str = "播放内容已切换";

#[derive(Deserialize, Default, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Output {
    #[default]
    Auto,
    Sdr,
    Hdr,
}

#[derive(Deserialize, Default, Clone, Copy)]
pub struct Picture {
    output: Output,
    brightness: i16,
    contrast: i16,
    saturation: i16,
    gamma: i16,
    hue: i16,
}

#[derive(Serialize)]
pub struct Track {
    id: u32,
    kind: String,
    title: String,
    lang: String,
    codec: String,
    channels: String,
    external: bool,
    selected: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tracks {
    tracks: Vec<Track>,
    sub_delay: f64,
    audio_delay: f64,
    source: String,
    target: String,
}

impl Player {
    fn check_session(&self, id: u64) -> Result<(), String> {
        if self.session_id == Some(id) && self.loaded && !self.ended && !self.failed {
            Ok(())
        } else {
            Err(CHANGED.into())
        }
    }

    pub(super) fn apply_picture(&self, picture: &Picture) -> Result<(), String> {
        let (trc, prim, hint) = match picture.output {
            Output::Auto => ("auto", "auto", "auto"),
            Output::Sdr => ("srgb", "bt.709", "auto"),
            Output::Hdr => ("pq", "bt.2020", "yes"),
        };
        for (k, v) in [
            ("target-prim", prim),
            ("target-trc", trc),
            ("target-colorspace-hint", hint),
        ] {
            if self.get(k) != v {
                self.cmd(&["set", k, v])
                    .map_err(|_| format!("当前渲染器不支持 {k}"))?;
            }
        }
        for (k, v) in [
            ("brightness", picture.brightness),
            ("contrast", picture.contrast),
            ("saturation", picture.saturation),
            ("gamma", picture.gamma),
            ("hue", picture.hue),
        ] {
            let v = v.clamp(-100, 100);
            if self.get(k).parse::<f64>().ok() != Some(f64::from(v)) {
                self.cmd(&["set", k, &v.to_string()])?;
            }
        }
        Ok(())
    }

    fn tracks(&self) -> Tracks {
        let count = self
            .get("track-list/count")
            .parse::<usize>()
            .unwrap_or_default()
            .min(512);
        let tracks = (0..count)
            .filter_map(|i| {
                let field = |k: &str| self.get(&format!("track-list/{i}/{k}"));
                let kind = field("type");
                if !matches!(kind.as_str(), "audio" | "sub") {
                    return None;
                }
                Some(Track {
                    id: field("id").parse().ok()?,
                    kind,
                    title: field("title").chars().take(160).collect(),
                    lang: field("lang"),
                    codec: field("codec"),
                    channels: field("demux-channels"),
                    external: field("external") == "yes",
                    selected: field("selected") == "yes",
                })
            })
            .collect();
        Tracks {
            tracks,
            sub_delay: self.get("sub-delay").parse().unwrap_or_default(),
            audio_delay: self.get("audio-delay").parse().unwrap_or_default(),
            source: self.get("video-params/gamma"),
            target: self.get("video-target-params/gamma"),
        }
    }

    fn select(&mut self, kind: &str, value: f64) -> Result<(), String> {
        if !value.is_finite() {
            return Err("无效参数".into());
        }
        let (key, arg) = match kind {
            "sub" if value == 0. => ("sid", "no".to_owned()),
            "sub" | "audio" => {
                if !self
                    .tracks()
                    .tracks
                    .iter()
                    .any(|t| t.kind == kind && f64::from(t.id) == value)
                {
                    return Err("找不到该轨道".into());
                }
                (if kind == "sub" { "sid" } else { "aid" }, value.to_string())
            }
            "sub-delay" | "audio-delay" => (kind, value.clamp(-30., 30.).to_string()),
            _ => return Err("未知轨道选项".into()),
        };
        self.cmd(&["set", key, &arg])?;
        if kind == "sub" {
            self.manual_sub = true;
        }
        Ok(())
    }

    fn add_subtitle(&self, path: &Path, select: bool) -> Result<(), String> {
        let title = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("字幕名称无效")?;
        self.cmd(&[
            "sub-add",
            path.to_str().ok_or("字幕路径无效")?,
            if select { "cached" } else { "auto" },
            title,
        ])
        .map_err(|_| "字幕无法加载，请检查格式和文件内容".to_owned())
    }
}

fn allowed(p: &Path) -> bool {
    p.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| SUBTITLES.iter().any(|e| ext.eq_ignore_ascii_case(e)))
}
fn local_sub(p: &Path) -> Option<PathBuf> {
    if !allowed(p) {
        return None;
    }
    let path = library::canonical(p)?;
    let meta = path.metadata().ok()?;
    (allowed(&path) && meta.is_file() && (1..=128 * 1024 * 1024).contains(&meta.len()))
        .then_some(path)
}

// Only the same film, optionally followed by language/variant tags, e.g. Film.zh-Hans.ass.
fn subtitle_rank(stem: &str, candidate: &str) -> Option<u8> {
    let tail = candidate.strip_prefix(stem)?;
    if tail.is_empty() {
        return Some(0);
    }
    let mut chinese = false;
    for part in tail.strip_prefix('.')?.split(['.', '-', '_']) {
        match part {
            "zh" | "zho" | "chi" | "chs" | "cht" | "cn" | "hans" | "hant" | "简中" | "繁中"
            | "中文" | "双语" | "简体" | "繁体" | "简英" | "繁英" | "中英" | "简体中文"
            | "繁体中文" => chinese = true,
            "forced" | "default" | "sdh" | "cc" | "eng" | "english" => (),
            _ if (2..=3).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphabetic()) => {
                ()
            }
            _ => return None,
        }
    }
    Some(if chinese { 1 } else { 2 })
}
fn sidecars(video: &Path) -> Vec<PathBuf> {
    let Some(parent) = video.parent() else {
        return vec![];
    };
    let Some(stem) = video.file_stem().and_then(|s| s.to_str()) else {
        return vec![];
    };
    let stem = stem.to_lowercase();
    let mut found: Vec<_> = parent
        .read_dir()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !allowed(&path) {
                return None;
            }
            let rank = subtitle_rank(&stem, &path.file_stem()?.to_str()?.to_lowercase())?;
            let path = local_sub(&path)?;
            (path.parent() == Some(parent)).then_some((rank, path))
        })
        .collect();
    found.sort();
    found.dedup();
    found.into_iter().take(16).map(|(_, p)| p).collect()
}

#[tauri::command]
pub async fn playback_tracks(engine: State<'_, Engine>, session_id: u64) -> Result<Tracks, String> {
    let p = engine.player.lock().unwrap();
    p.check_session(session_id)?;
    Ok(p.tracks())
}
#[tauri::command]
pub async fn set_picture(
    engine: State<'_, Engine>,
    session_id: u64,
    picture: Picture,
) -> Result<(), String> {
    let p = engine.player.lock().unwrap();
    p.check_session(session_id)?;
    if p.video_path.is_none() {
        return Err("当前不是视频".into());
    }
    p.apply_picture(&picture)
}
#[tauri::command]
pub async fn set_track(
    engine: State<'_, Engine>,
    session_id: u64,
    kind: String,
    value: f64,
) -> Result<Tracks, String> {
    let mut p = engine.player.lock().unwrap();
    p.check_session(session_id)?;
    p.select(&kind, value)?;
    Ok(p.tracks())
}

#[tauri::command]
pub async fn subtitle_files(
    engine: State<'_, Engine>,
    session_id: u64,
    automatic: bool,
) -> Result<usize, String> {
    let video = {
        let p = engine.player.lock().unwrap();
        p.check_session(session_id)?;
        p.video_path.clone().ok_or("当前不是视频")?
    };
    let paths = tauri::async_runtime::spawn_blocking(move || -> Result<Vec<PathBuf>, String> {
        if automatic {
            return Ok(sidecars(&video));
        }
        let Some(path) = rfd::FileDialog::new()
            .add_filter("字幕文件", SUBTITLES)
            .pick_file()
        else {
            return Ok(vec![]);
        };
        Ok(vec![
            local_sub(&path).ok_or("请选择本地字幕文件（最大 128 MB）")?
        ])
    })
    .await
    .map_err(|e| e.to_string())??;
    let mut added = 0;
    for path in paths {
        let mut p = engine.player.lock().unwrap();
        p.check_session(session_id)?;
        if automatic && p.manual_sub {
            break;
        }
        match p.add_subtitle(&path, added == 0) {
            Ok(()) => {
                added += 1;
                if !automatic {
                    p.manual_sub = true;
                }
            }
            Err(e) if !automatic => return Err(e),
            _ => (),
        }
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subtitle_names_are_bounded() {
        assert_eq!(subtitle_rank("ep.1", "ep.1"), Some(0));
        assert_eq!(subtitle_rank("ep.1", "ep.1.zh-hans"), Some(1));
        assert_eq!(subtitle_rank("ep.1", "ep.1.en.forced"), Some(2));
        for wrong in ["ep.11", "ep.1.2", "ep.1.preview", "ep.1extra", "ep.1.2026"] {
            assert_eq!(subtitle_rank("ep.1", wrong), None);
        }
    }

    #[test]
    #[ignore = "Requires QING_TRACK_FIXTURE"]
    fn real_tracks() {
        let file = std::path::PathBuf::from(std::env::var_os("QING_TRACK_FIXTURE").unwrap());
        let subs = sidecars(&file);
        assert_eq!(subs.len(), 2);
        let mut p = Player::new(0).unwrap();
        p.apply_picture(&Picture::default()).unwrap();
        p.load(file.to_str().unwrap(), true).unwrap();
        for _ in 0..100 {
            p.drain();
            if p.loaded && p.get("video-params/gamma") == "pq" {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        p.cmd(&["set", "pause", "yes"]).unwrap();
        assert_eq!(p.tracks().source, "pq");
        assert_eq!(p.tracks().tracks.len(), 3);
        p.select("audio", 2.).unwrap();
        assert_eq!(p.get("aid"), "2");
        assert!(p.select("audio", 55.).is_err());
        p.add_subtitle(&subs[0], true).unwrap();
        p.add_subtitle(&subs[1], false).unwrap();
        p.add_subtitle(&subs[0], true).unwrap();
        let list = p.tracks();
        assert_eq!(list.tracks.len(), 5);
        assert!(list
            .tracks
            .iter()
            .any(|t| t.external && t.selected && t.title.ends_with(".srt")));
        assert!(list
            .tracks
            .iter()
            .any(|t| t.kind == "audio" && t.id == 2 && t.selected));
        p.session_id = Some(9);
        assert!(p.check_session(8).is_err());
        assert!(p.check_session(9).is_ok());
        p.select("sub", 1.).unwrap();
        assert_eq!(p.get("sid"), "1");
        p.select("sub", 0.).unwrap();
        assert_eq!(p.get("sid"), "no");
        p.select("audio-delay", -0.2).unwrap();
        p.select("sub-delay", 1.5).unwrap();
        assert_eq!(p.tracks().audio_delay, -0.2);
        assert_eq!(p.tracks().sub_delay, 1.5);
        for (output, trc) in [
            (Output::Sdr, "srgb"),
            (Output::Hdr, "pq"),
            (Output::Auto, "auto"),
        ] {
            p.apply_picture(&Picture {
                output,
                brightness: 15,
                ..Default::default()
            })
            .unwrap();
            assert_eq!(p.get("target-trc"), trc);
            assert_eq!(p.get("brightness").parse::<f64>().unwrap(), 15.);
        }
        p.apply_picture(&Picture::default()).unwrap();
        p.load(file.to_str().unwrap(), false).unwrap();
        assert!(p.check_session(9).is_err());
        assert_eq!(p.tracks().audio_delay, 0.);
        assert_eq!(p.tracks().sub_delay, 0.);
    }
}
