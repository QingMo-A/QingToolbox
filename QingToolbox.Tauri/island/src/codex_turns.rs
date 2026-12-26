//! Local fallback for desktop turns outside the account-only app server.
//! Retain only a per-file cursor and opaque turn ID, never conversation text.
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Default)]
struct Cursor {
    pos: u64,
    turn: Option<String>,
    prefix: Vec<u8>,
    skip: bool,
}

impl Cursor {
    fn event(&mut self, line: &[u8]) -> bool {
        let s = String::from_utf8_lossy(line);
        let Some((header, body)) = s.split_once(r#""type":"event_msg","payload":{"type":""#) else {
            return false;
        };
        if !header.starts_with(r#"{"timestamp":""#) || header.len() > 64 {
            return false;
        }
        let kind = body.split('"').next().unwrap_or("");
        let id = body
            .split_once(r#""turn_id":""#)
            .and_then(|(_, s)| s.split_once('"'))
            .map(|v| v.0)
            .filter(|v| {
                !v.is_empty()
                    && v.len() <= 80
                    && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            });
        match kind {
            "task_started" => self.turn = id.map(str::to_owned),
            "task_complete" | "turn_aborted" | "task_failed" => {
                if id.is_some() && id != self.turn.as_deref() {
                    return false;
                }
                return self.turn.take().is_some() && id.is_some() && kind == "task_complete";
            }
            _ => {}
        }
        false
    }
    fn update(&mut self, path: &Path, len: u64) -> std::io::Result<bool> {
        if self.pos == len {
            return Ok(false);
        }
        if len < self.pos {
            *self = Self::default();
        }
        let mut file = fs::File::open(path)?;
        // On attach seek backwards to the last lifecycle record. A single
        // turn may contain many megabytes of embedded images or tool output.
        if self.pos == 0 && len > 1024 * 1024 {
            let mut end = len;
            let mut block = vec![0; 1024 * 1024 + 512];
            'scan: while end > 0 {
                let start = end.saturating_sub(1024 * 1024);
                let n = (len.min(end + 512) - start) as usize;
                file.seek(SeekFrom::Start(start))?;
                file.read_exact(&mut block[..n])?;
                let mut offset = n;
                for line in block[..n].rsplit(|b| *b == b'\n') {
                    offset -= line.len();
                    if (offset != 0 || start == 0) && line.starts_with(br#"{"timestamp":""#) {
                        let prefix = &line[..line.len().min(512)];
                        {
                            let s = String::from_utf8_lossy(prefix);
                            if let Some((_, body)) =
                                s.split_once(r#""type":"event_msg","payload":{"type":""#)
                            {
                                if matches!(
                                    body.split('"').next(),
                                    Some(
                                        "task_started"
                                            | "task_complete"
                                            | "turn_aborted"
                                            | "task_failed"
                                    )
                                ) {
                                    self.pos = start + offset as u64;
                                    break 'scan;
                                }
                            }
                        }
                    }
                    offset = offset.saturating_sub(1);
                }
                end = start;
            }
        }
        file.seek(SeekFrom::Start(self.pos))?;
        let mut file = file.take(len - self.pos);
        let mut buf = [0u8; 16384];
        let mut done = false;
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            self.pos += n as u64;
            for part in buf[..n].split_inclusive(|b| *b == b'\n') {
                if !self.skip && self.prefix.len() < 512 {
                    self.prefix
                        .extend_from_slice(&part[..part.len().min(512 - self.prefix.len())]);
                }
                if part.ends_with(b"\n") {
                    let mut line = std::mem::take(&mut self.prefix);
                    if !self.skip && self.event(&line) {
                        done = true;
                    }
                    line.clear();
                    self.prefix = line;
                    self.skip = false;
                }
            }
        }
        Ok(done)
    }
}

#[derive(Default)]
pub struct Monitor {
    files: BTreeMap<PathBuf, Cursor>,
    root: Option<PathBuf>,
    last_scan: Option<std::time::Instant>,
}
fn collect(dir: &Path, depth: u8, files: &mut BTreeMap<PathBuf, Cursor>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if depth > 0
            && kind.is_dir()
            && entry
                .file_name()
                .to_string_lossy()
                .bytes()
                .all(|b| b.is_ascii_digit())
        {
            collect(&path, depth - 1, files);
        } else if kind.is_file()
            && entry.file_name().to_string_lossy().starts_with("rollout-")
            && path.extension().is_some_and(|v| v == "jsonl")
        {
            if entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok()?.elapsed().ok())
                .is_some_and(|age| age < Duration::from_secs(900))
            {
                files.entry(path).or_default();
            }
        }
    }
}
impl Monitor {
    pub fn poll(&mut self) -> (Option<usize>, bool) {
        if self.root.is_none() {
            self.root = std::env::var_os("CODEX_HOME")
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".codex"))
                })
                .map(|p| p.join("sessions"));
        }
        let Some(root) = self.root.as_deref() else {
            return (None, false);
        };
        if !root.is_dir() {
            return (None, false);
        }
        if self
            .last_scan
            .map_or(true, |t| t.elapsed() >= Duration::from_secs(2))
        {
            collect(root, 3, &mut self.files);
            self.last_scan = Some(std::time::Instant::now());
        }
        let mut completed = false;
        let mut lost = false;
        self.files.retain(|path, c| {
            let old = c.turn.clone();
            let Some(m) = fs::metadata(path).ok().filter(|m| {
                m.modified()
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|a| a < Duration::from_secs(900))
            }) else {
                lost |= old.is_some();
                return false;
            };
            let Ok(done) = c.update(path, m.len()) else {
                lost |= old.is_some();
                return false;
            };
            if old.is_some() && c.turn.is_none() {
                completed |= done;
                lost |= !done;
            }
            true
        });
        let count = self.files.values().filter(|v| v.turn.is_some()).count();
        (Some(count), count == 0 && completed && !lost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a running desktop turn"]
    fn observe_live_count() {
        let (count, done) = Monitor::default().poll();
        eprintln!("active={count:?} done={done}");
        assert!(count.unwrap_or_default() > 0 && !done);
    }
    #[test]
    fn detects_active_turn_before_large_attachment() {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("qing-large-turn-{}.jsonl", std::process::id()));
        let mut file = fs::File::create(&path).unwrap();
        writeln!(file, r#"{{"timestamp":"now","type":"event_msg","payload":{{"type":"task_started","turn_id":"abc"}}}}"#).unwrap();
        file.write_all(&vec![b'x'; 5 * 1024 * 1024]).unwrap();
        writeln!(file).unwrap();
        let mut cursor = Cursor::default();
        assert!(!cursor.update(&path, file.metadata().unwrap().len()).unwrap());
        assert_eq!(cursor.turn.as_deref(), Some("abc"));
        writeln!(file, r#"{{"timestamp":"now","type":"event_msg","payload":{{"type":"task_complete","turn_id":"abc"}}}}"#).unwrap();
        assert!(cursor.update(&path, file.metadata().unwrap().len()).unwrap());
        drop(file);
        fs::remove_file(path).unwrap();
    }
    #[test]
    fn only_last_session_draws_check() {
        use std::io::Write;
        let root = std::env::temp_dir().join(format!(
            "qing-turns-{}-{}",
            std::process::id(),
            crate::activity::now_millis()
        ));
        fs::create_dir(&root).unwrap();
        let mut m = Monitor {
            root: Some(root.clone()),
            ..Default::default()
        };
        let event = |id: &str, kind: &str| {
            let mut f = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(root.join(format!("rollout-{id}.jsonl")))
                .unwrap();
            writeln!(f,r#"{{"timestamp":"now","type":"event_msg","payload":{{"type":"{kind}","turn_id":"{id}"}}}}"#).unwrap();
        };
        event("a", "task_started");
        event("b", "task_started");
        assert_eq!(m.poll(), (Some(2), false));
        event("a", "task_complete");
        assert_eq!(m.poll(), (Some(1), false));
        event("b", "task_complete");
        assert_eq!(m.poll(), (Some(0), true));
        assert_eq!(m.poll(), (Some(0), false));
        event("a", "task_started");
        assert_eq!(m.poll(), (Some(1), false));
        event("a", "turn_aborted");
        assert_eq!(m.poll(), (Some(0), false));
        for id in ["a", "b"] {
            fs::remove_file(root.join(format!("rollout-{id}.jsonl"))).unwrap();
        }
        fs::remove_dir(root).unwrap();
    }
    #[test]
    fn only_matching_success_completes_a_turn() {
        let mut c = Cursor::default();
        let mut event = |kind: &str, id: &str| {
            c.event(format!(r#"{{"timestamp":"now","type":"event_msg","payload":{{"type":"{kind}","turn_id":"{id}"}}}}"#).as_bytes())
        };
        assert!(!event("task_complete", "1"));
        assert!(!event("task_started", "2"));
        assert!(!event("task_complete", "1"));
        assert!(!event("turn_aborted", "2"));
        assert!(!event("task_complete", "2"));
        assert!(!event("task_started", "3"));
        assert!(event("task_complete", "3"));
        assert!(!event("task_complete", "3"));
    }
}
