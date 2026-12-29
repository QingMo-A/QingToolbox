use serde::Serialize;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};
use winreg::{enums::HKEY_CURRENT_USER, RegKey};

pub const FORMATS: &[(&str, &str)] = &[
    ("video", "mp4 m4v webm mov mkv avi wmv flv ts m2ts mpg mpeg mts m2t m2v mpv mpv2 m1v vob vro evo tod trp tp dvr-ms wtv 3gp 3g2 3gpp 3gp2 f4v asf divx qt ogv ogm rm rmvb mxf dv nut y4m ivf h264 264 avc h265 265 hevc h266 vvc av1"),
    ("audio", "mp3 flac m4a aac wav ogg opus wma oga ape wv tta tak alac aif aiff aifc caf au snd w64 mka m4b m4r weba mp2 mp1 mpa ac3 eac3 ec3 dts dtshd thd truehd mlp dsf dff amr awb ra mpc spx aob adts loas"),
    ("image", "jpg jpeg png webp gif bmp avif ico jfif"),
];

pub fn kind(p: &Path) -> Option<&'static str> {
    let ext = p.extension()?.to_str()?;
    FORMATS
        .iter()
        .find(|(_, list)| {
            list.split_ascii_whitespace()
                .any(|v| ext.eq_ignore_ascii_case(v))
        })
        .map(|v| v.0)
}

pub fn local(p: &Path) -> bool {
    use std::path::{Component, Prefix};
    matches!(p.components().next(),Some(Component::Prefix(c)) if matches!(c.kind(),Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        && p.is_absolute()
        && !p
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .get(2..)
            .unwrap_or("")
            .contains(':')
}
pub fn canonical(p: &Path) -> Option<PathBuf> {
    if !local(p) {
        return None;
    }
    let result = dunce::canonicalize(p).ok()?;
    local(&result).then_some(result)
}
#[derive(Clone, Serialize)]
pub struct Entry {
    pub path: PathBuf,
    pub title: String,
    pub kind: &'static str,
    pub ext: String,
    pub size: u64,
    pub modified: u64,
    pub cover: Option<PathBuf>,
    pub workshop: Option<String>,
    pub tags: String,
}
impl Entry {
    pub fn new(path: &Path) -> Option<Self> {
        let kind = kind(path)?;
        let path = canonical(path)?;
        if Some(kind) != self::kind(&path) {
            return None;
        }
        let meta = path.metadata().ok()?;
        if !meta.is_file() || meta.len() == 0 {
            return None;
        }
        Some(Self {
            title: path.file_stem()?.to_string_lossy().into_owned(),
            kind,
            ext: path.extension()?.to_str()?.to_ascii_lowercase(),
            size: meta.len(),
            modified: meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|t| t.as_secs())
                .unwrap_or(0),
            cover: None,
            workshop: None,
            tags: String::new(),
            path,
        })
    }
}
fn inside(dir: &Path, name: &str) -> Option<PathBuf> {
    use std::path::Component;
    if name.is_empty()
        || !name
            .split(['/', '\\'])
            .all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains(':'))
        || !Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return None;
    }
    let p = canonical(&dir.join(name))?;
    (p.starts_with(dir) && p.is_file()).then_some(p)
}
#[derive(Default, Serialize)]
pub struct Scan {
    pub items: Vec<Entry>,
    pub scenes: usize,
    pub other: usize,
    pub roots: Vec<PathBuf>,
    pub failed: usize,
}

fn workshop(root: &Path, scan: &mut Scan) {
    let Ok(dirs) = root.read_dir() else {
        scan.failed += 1;
        return;
    };
    for d in dirs.flatten() {
        let id = d.file_name().to_string_lossy().into_owned();
        if !id.bytes().all(|x| x.is_ascii_digit()) {
            continue;
        }
        let Some(dir) = canonical(&d.path()).filter(|p| p.starts_with(root) && p.is_dir()) else {
            continue;
        };
        let meta = inside(&dir, "project.json")
            .filter(|p| p.metadata().is_ok_and(|m| m.len() < 4 * 1024 * 1024))
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| {
                serde_json::from_str::<serde_json::Value>(s.trim_start_matches('\u{feff}')).ok()
            });
        let Some(m) = meta else {
            scan.other += 1;
            continue;
        };
        let field = |k: &str| m[k].as_str().unwrap_or("").trim();
        match field("type").to_ascii_lowercase().as_str() {
            "scene" => {
                scan.scenes += 1;
                continue;
            }
            "video" => {}
            _ => {
                scan.other += 1;
                continue;
            }
        }
        let Some(mut row) = inside(&dir, field("file"))
            .and_then(|p| Entry::new(&p))
            .filter(|e| e.kind == "video")
        else {
            scan.failed += 1;
            continue;
        };
        if !field("title").is_empty() {
            row.title = field("title").chars().take(240).collect()
        }
        row.tags = m["tags"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t.as_str())
            .take(32)
            .collect::<Vec<_>>()
            .join(" ");
        row.workshop = Some(id);
        row.cover = inside(&dir, field("preview")).filter(|p| kind(p) == Some("image"));
        scan.items.push(row);
    }
}

pub fn steam_roots() -> Vec<PathBuf> {
    let steam = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Valve\Steam")
        .ok()
        .and_then(|k| k.get_value::<String, _>("SteamPath").ok())
        .map(PathBuf::from);
    let mut libs = Vec::new();
    if let Some(base) = steam.filter(|s| local(s)) {
        if let Ok(text) = fs::read_to_string(base.join("steamapps/libraryfolders.vdf")) {
            for line in text.lines() {
                let mut fields = line.split('"');
                if fields.nth(1) == Some("path") {
                    if let Some(path) = fields.nth(1) {
                        libs.push(PathBuf::from(path.replace(r"\\", r"\")))
                    }
                }
            }
        }
        libs.push(base)
    }
    libs.push(PathBuf::from(r"D:\SteamLibrary"));
    libs.into_iter()
        .filter_map(|p| canonical(&p.join("steamapps/workshop/content/431960")))
        .collect()
}

pub fn scan(roots: Vec<PathBuf>, is_workshop: bool) -> Scan {
    let mut scan = Scan::default();
    let mut seen = HashSet::new();
    for root in roots {
        let Some(dir) = canonical(&root).filter(|d| d.is_dir()) else {
            scan.failed += 1;
            continue;
        };
        if scan.roots.contains(&dir) {
            continue;
        }
        scan.roots.push(dir.clone());
        if is_workshop {
            workshop(&dir, &mut scan)
        } else if let Ok(entries) = dir.read_dir() {
            scan.items.extend(
                entries
                    .flatten()
                    .filter_map(|e| Entry::new(&e.path()))
                    .filter(|e| e.path.starts_with(&dir)),
            )
        } else {
            scan.failed += 1
        }
    }
    scan.items.retain(|e| seen.insert(e.path.clone()));
    scan.items.sort_by_cached_key(|e| e.title.to_lowercase());
    scan
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn media_extensions_are_unique_and_match_case_insensitively() {
        let mut seen = HashSet::new();
        for (group, extensions) in FORMATS {
            for ext in extensions.split_ascii_whitespace() {
                assert!(seen.insert(ext));
                assert_eq!(
                    kind(Path::new(&format!("clip.{}", ext.to_uppercase()))),
                    Some(*group)
                );
            }
        }
        for skip in ["list.m3u8", "link.url", "not-video.mkv.exe", "project.mpp"] {
            assert_eq!(kind(Path::new(skip)), None);
        }
    }
    #[test]
    fn merges_directories_without_duplicate_or_nested_files() {
        let base = std::env::temp_dir().join(format!("qing-folders-{}", std::process::id()));
        let a = base.join("一");
        let b = base.join("二");
        fs::create_dir_all(a.join("nested")).unwrap();
        fs::create_dir_all(&b).unwrap();
        for file in [
            a.join("example.mp4"),
            b.join("example.mp4"),
            a.join("skip.txt"),
            a.join("nested/skip.jpg"),
        ] {
            fs::write(file, b"test").unwrap();
        }
        let result = scan(vec![a.clone(), a, b, base.join("missing")], false);
        assert_eq!(
            (result.items.len(), result.roots.len(), result.failed),
            (2, 2, 1)
        );
        assert_ne!(result.items[0].path, result.items[1].path);
        fs::remove_dir_all(base).unwrap();
    }
    #[test]
    fn confines_workshop() {
        let base = std::env::temp_dir().join(format!("qing-test-{}", std::process::id()));
        let root = base.join("431960");
        for (id, kind, file) in [
            ("1", "video", "clip.mp4"),
            ("2", "video", "../../outside.mp4"),
            ("3", "scene", "clip.mp4"),
            ("4", "video", "clip.exe"),
        ] {
            let dir = root.join(id);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("project.json"),serde_json::json!({"type":kind,"file":file,"preview":"../1/clip.mp4","title":"青影"}).to_string()).unwrap();
            fs::write(dir.join("clip.mp4"), b"test").unwrap();
            fs::write(dir.join("clip.exe"), b"test").unwrap();
        }
        fs::write(base.join("outside.mp4"), b"test").unwrap();
        let scan = scan(vec![root.clone(), root], true);
        assert_eq!((scan.items.len(), scan.scenes, scan.failed), (1, 1, 2));
        assert_eq!(scan.items[0].title, "青影");
        assert!(scan.items[0].cover.is_none());
        assert!(!local(Path::new(r"\\server\share\clip.mp4")));
        assert!(!local(Path::new(r"C:\file.txt:clip.mp4")));
    }
    #[test]
    #[ignore]
    fn local_workshop() {
        let result = scan(steam_roots(), true);
        println!(
            "roots={} playable={} scenes={} presets/other={} broken={} covers={}",
            result.roots.len(),
            result.items.len(),
            result.scenes,
            result.other,
            result.failed,
            result.items.iter().filter(|x| x.cover.is_some()).count()
        );
        assert!(!result.items.is_empty());
    }
}
