use crate::{library, media::Files};
use serde::Serialize;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Serialize, Debug, PartialEq)]
pub struct Line {
    at: i64,
    text: String,
}

#[tauri::command]
pub async fn lyrics(files: tauri::State<'_, Files>, id: usize) -> Result<Vec<Line>, ()> {
    let Some(path) = files.get(id) else {
        return Ok(vec![]);
    };
    tauri::async_runtime::spawn_blocking(move || load(&path).unwrap_or_default())
        .await
        .map_err(|_| ())
}

fn base(name: &str) -> String {
    let normalized = name
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '_')
        .flat_map(char::to_lowercase)
        .collect::<String>();
    // A number alone can be a song title. Strip an export ID only after both fields.
    let mut parts: Vec<_> = normalized.split('-').collect();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if parts.len() >= 4 {
        let id = parts[parts.len() - 2];
        let rate = parts[parts.len() - 1];
        if id.len() >= 5 && digits(id) && rate.len() <= 4 && digits(rate) {
            parts.pop();
        }
    }
    if parts.len() >= 3 && parts.last().is_some_and(|id| id.len() >= 5 && digits(id)) {
        parts.pop();
    }
    parts.join("-")
}

fn find(audio: &Path) -> Option<PathBuf> {
    let exact = audio.with_extension("lrc");
    if exact.is_file() {
        return Some(exact);
    }
    let key = base(audio.file_stem()?.to_str()?);
    let reverse = key
        .split_once('-')
        .filter(|(a, b)| !a.is_empty() && !b.is_empty() && !b.contains('-'))
        .map(|(a, b)| format!("{b}-{a}"));
    let mut best = None;
    let mut rank = 0;
    for entry in fs::read_dir(audio.parent()?).ok()?.flatten() {
        let p = entry.path();
        if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lrc")) {
            continue;
        }
        let Some(name) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let candidate = base(name);
        let score = if candidate == key {
            2
        } else if Some(&candidate) == reverse.as_ref() {
            1
        } else {
            continue;
        };
        if score > rank {
            rank = score;
            best = Some(p);
        } else if score == rank {
            best = None;
        } // Never guess between alternate releases.
    }
    best
}

fn load(audio: &Path) -> Option<Vec<Line>> {
    if library::kind(audio) != Some("audio") || library::canonical(audio)? != audio {
        return None;
    }
    let file = find(audio)?;
    if fs::symlink_metadata(&file).ok()?.file_type().is_symlink()
        || library::canonical(&file)? != file
    {
        return None;
    }
    let f = fs::File::open(file).ok()?;
    const LIMIT: u64 = 1024 * 1024;
    if f.metadata().ok()?.len() > LIMIT {
        return None;
    }
    let mut bytes = vec![];
    f.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    Some(parse(&decode(&bytes)?))
}

fn decode(bytes: &[u8]) -> Option<String> {
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let words = bytes[2..]
            .chunks_exact(2)
            .map(|b| {
                if bytes[0] == 0xff {
                    u16::from_le_bytes([b[0], b[1]])
                } else {
                    u16::from_be_bytes([b[0], b[1]])
                }
            })
            .collect::<Vec<_>>();
        return String::from_utf16(&words).ok();
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Some(text.trim_start_matches('\u{feff}').into());
    }
    // GB18030 also covers legacy GBK exports. Don't depend on Windows UI language.
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, MB_ERR_INVALID_CHARS};
    let mut out = vec![0u16; bytes.len()];
    let n = unsafe {
        MultiByteToWideChar(
            54936,
            MB_ERR_INVALID_CHARS,
            bytes.as_ptr(),
            bytes.len() as i32,
            out.as_mut_ptr(),
            out.len() as i32,
        )
    };
    (n > 0).then(|| String::from_utf16_lossy(&out[..n as usize]))
}

fn timestamp(s: &str) -> Option<i64> {
    let (m, rest) = s.split_once(':')?;
    let (s, frac) = rest.split_once(['.', ':']).unwrap_or((rest, ""));
    let m = m.parse::<u32>().ok()?;
    let s = s.parse::<u8>().ok()?;
    if s >= 60 || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let ms = frac
        .bytes()
        .zip([100, 10, 1])
        .map(|(n, scale)| i64::from(n - b'0') * scale)
        .sum::<i64>();
    Some((i64::from(m) * 60 + i64::from(s)) * 1000 + ms)
}
#[tauri::command]
pub fn music_lyrics(text: String) -> Vec<Line> {
    if text.len() > 262144 { return vec![]; }
    parse(&text)
}
fn parse(text: &str) -> Vec<Line> {
    let mut offset = 0;
    let mut lines = Vec::new();
    let mut budget = 2 * 1024 * 1024;
    for raw in text.lines() {
        let mut body = raw.trim();
        let mut times = vec![];
        while let Some((tag, tail)) = body.strip_prefix('[').and_then(|s| s.split_once(']')) {
            if let Some(t) = timestamp(tag) {
                times.push(t)
            } else if let Some((_, value)) = tag
                .split_once(':')
                .filter(|(k, _)| k.eq_ignore_ascii_case("offset"))
            {
                offset = value.trim().parse::<i32>().unwrap_or(0);
            } else {
                break;
            }
            body = tail.trim_start();
        }
        for at in times {
            if lines.len() >= 10000 || body.len() > budget {
                return vec![];
            }
            budget -= body.len();
            lines.push(Line {
                at,
                text: body.into(),
            });
        }
    }
    lines.sort_by_key(|l| l.at);
    let mut merged: Vec<Line> = vec![];
    for mut line in lines {
        line.at -= i64::from(offset);
        if let Some(prev) = merged.last_mut().filter(|p| p.at == line.at) {
            if !line.text.is_empty() && prev.text != line.text {
                if !prev.text.is_empty() {
                    prev.text.push('\n')
                }
                prev.text.push_str(&line.text)
            }
        } else {
            merged.push(line)
        }
    }
    if merged.iter().all(|l| l.text.is_empty()) {
        return vec![];
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encodings_and_times() {
        assert_eq!(decode(&[0xd6, 0xd0, 0xce, 0xc4]).unwrap(), "中文");
        assert_eq!(decode(&[0xff, 0xfe, 0x2d, 0x4e]).unwrap(), "中");
        let rows=parse(&decode(b"\xef\xbb\xbf[00:02.000][00:01.1]one\n[ar:test]\n[00:01.10]two\n[00:03]\n[offset:100]").unwrap());
        assert_eq!(
            rows.iter().map(|s| s.at).collect::<Vec<_>>(),
            [1000, 1900, 2900]
        );
        assert_eq!(rows[0].text, "one\ntwo");
        assert!(rows[2].text.is_empty());
    }
    #[test]
    fn filename_precedence() {
        let dir = std::env::temp_dir().join(format!("qing-lyrics-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let audio = dir.join("Track-Artist-1234567-2000.flac");
        for name in [
            "Artist-Track (Live).lrc",
            "Artist - Track.lrc",
            "Artist-Track.lrc",
            "Track-Artist-1234567-2000.lrc",
        ] {
            fs::write(dir.join(name), b"").unwrap();
            if name.contains("Live") || name == "Artist-Track.lrc" {
                assert!(find(&audio).is_none())
            } else {
                assert_eq!(find(&audio), Some(dir.join(name)))
            }
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    #[ignore = "requires QING_MUSIC_DIR"]
    fn local_library() {
        let mut count = 0;
        let mut found = 0;
        let mut timed = 0;
        for e in fs::read_dir(std::env::var_os("QING_MUSIC_DIR").unwrap())
            .unwrap()
            .flatten()
        {
            let p = e.path();
            if library::kind(&p) != Some("audio") {
                continue;
            }
            count += 1;
            if find(&p).is_some() {
                found += 1
            }
            if load(&p).is_some_and(|rows| !rows.is_empty()) {
                timed += 1
            }
        }
        println!("audio={count}, matched={found}, timed={timed}");
        assert!(timed > 0);
    }
}
