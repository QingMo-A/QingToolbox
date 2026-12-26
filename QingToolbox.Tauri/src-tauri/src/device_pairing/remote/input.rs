use super::adb;
use std::{io::{BufRead, BufReader}, path::Path, sync::mpsc};

const IME: &str = "com.qingtoolbox.android/.QingInputService";
fn current(dir: &Path, serial: &str) -> Result<String, String> {
    adb(dir, &["-s", serial, "shell", "settings", "get", "secure", "default_input_method"])
}
fn ours(id: &str) -> bool {
    id == IME || id == "com.qingtoolbox.android/com.qingtoolbox.android.QingInputService"
}
pub(super) struct Restore<'a> {
    dir: &'a Path, serial: &'a str, previous: Option<String>,
}
impl Drop for Restore<'_> {
    fn drop(&mut self) {
        if let Some(previous) = &self.previous {
            if current(self.dir, self.serial).is_ok_and(|s| ours(&s)) {
                let _ = adb(self.dir, &["-s", self.serial, "shell", "ime", "set", previous]);
            }
        }
    }
}
pub(super) fn activate<'a>(dir: &'a Path, serial: &'a str, mode: &[u8]) -> Result<Restore<'a>, String> {
    let mut restore = Restore { dir, serial, previous: None };
    if mode == b"selected" { return Ok(restore); }
    if mode != b"auto" { return Err("请在手机设备页启用 Qing Input，并选为当前输入法或允许自动切换。".into()); }
    let old = current(dir, serial)?;
    if ours(&old) { return Ok(restore); }
    if !old.contains('/') || !old.bytes().all(|b| b.is_ascii_alphanumeric() || b"._/".contains(&b)) {
        return Err("无法安全恢复原输入法，请手动选择 Qing Input。".into());
    }
    restore.previous = Some(old);
    adb(dir, &["-s", serial, "shell", "ime", "set", IME])?;
    if !ours(&current(dir, serial)?) { return Err("系统未允许切换，请在手机上选择 Qing Input。".into()); }
    Ok(restore)
}

fn decode(line: &str, tag: &str) -> Option<String> {
    let raw = line.strip_prefix(tag)?;
    if raw.is_empty() || raw.len() > 131072 || raw.len() % 2 != 0 || !raw.is_ascii() { return None; }
    let bytes = (0..raw.len()).step_by(2).map(|i| u8::from_str_radix(&raw[i..i+2], 16).ok()).collect::<Option<Vec<_>>>()?;
    String::from_utf8(bytes).ok()
}
pub(super) fn listen(pipe: std::process::ChildStdout, tag: String) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::sync_channel(64);
    std::thread::spawn(move || {
        for line in BufReader::new(pipe).lines().map_while(Result::ok) {
            if let Some(text) = decode(&line, &tag) {
                if tx.send(text).is_err() { break; }
            }
        }
    });
    rx
}

pub(super) fn submit(text: &str, exchange: &mut impl FnMut(&[u8]) -> Result<Vec<u8>, String>) -> Result<bool, String> {
    // Assemble bytes on Android before decoding: a frame may split a UTF-8 character.
    let mut chunks = text.as_bytes().chunks(1007).peekable();
    while let Some(chunk) = chunks.next() {
        let mut frame = vec![if chunks.peek().is_some() { 4 } else { 5 }];
        frame.extend_from_slice(chunk);
        if exchange(&frame)? != b"ok" { return Ok(false); }
    }
    Ok(true)
}

#[test]
fn direct_text_is_framed_without_clipboard_or_split_characters() {
    assert_eq!(decode("t6162", "t").unwrap(), "ab");
    assert!(decode("log", "t").is_none());
    assert!(decode("tfff", "t").is_none());
    let text = "中文🌙\r\n".repeat(500);
    let mut bytes = Vec::new();
    assert!(submit(&text, &mut |frame| {
        assert!(frame.len() <= 1008);
        bytes.extend_from_slice(&frame[1..]);
        assert_eq!(frame[0], if bytes.len() == text.len() {5} else {4});
        Ok(b"ok".to_vec())
    }).unwrap());
    assert_eq!(bytes, text.as_bytes());
}
