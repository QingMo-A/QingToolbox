//! Official companion software is installed per user, never loaded as a module.
use crate::host_update::{parse_version, DownloadFailure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{Manager, WebviewWindow};

const BASE: &str = "https://raw.githubusercontent.com/QingMo-A/QingToolbox/apps/apps/qing.player/";
const BUNDLED: &str = include_str!("player-release.json");
static ACTIVE: Mutex<()> = Mutex::new(());
static REMOTE: Mutex<Option<Release>> = Mutex::new(None);
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Release {
    id: String,
    version: String,
    size: u64,
    sha256: String,
}
fn stable(v: &str) -> bool {
    v.len() <= 32 && v.bytes().all(|b| b.is_ascii_digit() || b == b'.') && parse_version(v).is_ok()
}
impl Release {
    fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r: Self = serde_json::from_slice(bytes).map_err(|_| "invalid")?;
        if r.id != "qing.player"
            || !stable(&r.version)
            || !(1..=100 * 1024 * 1024).contains(&r.size)
            || r.sha256.len() != 64
            || !r.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("invalid");
        }
        r.sha256.make_ascii_lowercase();
        Ok(r)
    }
    fn filename(&self) -> String {
        format!("QingPlayer-{}-win-x64-setup.exe", self.version)
    }
}
pub(crate) fn parse_url(url: &str) -> std::result::Result<(String, String), DownloadFailure> {
    let name = url
        .strip_prefix(BASE)
        .ok_or(DownloadFailure::UntrustedRedirect)?;
    if name != "latest.json"
        && !name
            .strip_prefix("QingPlayer-")
            .and_then(|v| v.strip_suffix("-win-x64-setup.exe"))
            .is_some_and(stable)
    {
        return Err(DownloadFailure::UntrustedRedirect);
    }
    Ok((
        "raw.githubusercontent.com".into(),
        format!("/QingMo-A/QingToolbox/apps/apps/qing.player/{name}"),
    ))
}

fn latest() -> Result<Release> {
    if let Some(r) = REMOTE.lock().map_err(|_| "busy")?.clone() {
        return Ok(r);
    }
    Release::parse(BUNDLED.as_bytes())
}
#[cfg(windows)]
fn check() -> Result<()> {
    let mut data = Vec::new();
    crate::host_update::fetch_companion(
        &format!("{BASE}latest.json"),
        16384,
        false,
        &mut |chunk, _| {
            data.extend_from_slice(chunk);
            Ok(())
        },
    )
    .map_err(|_| "offline")?;
    let next = Release::parse(&data)?;
    let mut remote = REMOTE.lock().map_err(|_| "busy")?;
    let current = remote
        .clone()
        .unwrap_or(Release::parse(BUNDLED.as_bytes())?);
    if parse_version(&next.version) < parse_version(&current.version)
        || (current.version == next.version && current != next)
    {
        return Err("invalid");
    }
    *remote = Some(next);
    Ok(())
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Snapshot {
    installed: Option<String>,
    present: bool,
    registered: bool,
    update: bool,
    release: Release,
    cached: bool,
    busy: bool,
}
struct Paths {
    dir: PathBuf,
    cache: PathBuf,
}
impl Paths {
    fn new(w: &WebviewWindow) -> Result<Self> {
        crate::ensure_main_window(w).map_err(|_| "denied")?;
        let local = w
            .app_handle()
            .path()
            .local_data_dir()
            .map_err(|_| "storage")?;
        Ok(Self {
            dir: local.join("Programs/QingPlayer"),
            cache: crate::paths::user_data_root()
                .ok_or("storage")?
                .join("Apps/Cache/qing.player"),
        })
    }
    fn exe(&self) -> PathBuf {
        self.dir.join("QingPlayer.exe")
    }
    #[cfg(windows)]
    fn registration(&self) -> Option<(String, PathBuf)> {
        use winreg::{enums::HKEY_CURRENT_USER, RegKey};
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(
                r"Software\Microsoft\Windows\CurrentVersion\Uninstall\QingMo.QingPlayer_is1",
            )
            .ok()?;
        let location: String = key.get_value("InstallLocation").ok()?;
        let version: String = key.get_value("DisplayVersion").ok()?;
        let uninstall: String = key.get_value("UninstallString").ok()?;
        let path = self.dir.join("unins000.exe");
        (Path::new(&location) == self.dir
            && stable(&version)
            && uninstall.trim_matches('"') == path.to_string_lossy()
            && path.is_file())
        .then_some((version, path))
    }
    #[cfg(not(windows))]
    fn registration(&self) -> Option<(String, PathBuf)> {
        None
    }
    fn snapshot(&self) -> Result<Snapshot> {
        let release = latest()?;
        let installed = self.registration().map(|v| v.0);
        let present = self.exe().is_file() && self.dir.join("libmpv-2.dll").is_file();
        let update = installed
            .as_ref()
            .is_some_and(|v| parse_version(v) < parse_version(&release.version));
        let cached = self
            .cache
            .join(release.filename())
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() == release.size);
        Ok(Snapshot {
            registered: installed.is_some(),
            installed,
            present,
            update,
            release,
            cached,
            busy: ACTIVE.try_lock().is_err(),
        })
    }
}
#[cfg(windows)]
fn verified(path: &Path, r: &Release) -> Result<fs::File> {
    use sha2::{Digest, Sha256};
    use std::os::windows::fs::OpenOptionsExt;
    let mut locked = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(path)
        .map_err(|_| "storage")?;
    if locked.metadata().map_err(|_| "storage")?.len() != r.size {
        return Err("invalid");
    }
    let mut sha = Sha256::new();
    std::io::copy(&mut locked, &mut sha).map_err(|_| "storage")?;
    if format!("{:x}", sha.finalize()) != r.sha256 {
        return Err("invalid");
    }
    Ok(locked)
}

#[cfg(windows)]
fn prepare(paths: &Paths, r: &Release, w: &WebviewWindow) -> Result<(PathBuf, fs::File)> {
    use std::io::Write;
    use tauri::Emitter;
    fs::create_dir_all(&paths.cache).map_err(|_| "storage")?;
    let installer = paths.cache.join(r.filename());
    if let Ok(file) = verified(&installer, r) {
        return Ok((installer, file));
    }
    let tmp = installer.with_extension("part");
    let mut file = fs::File::options()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .or_else(|_| {
            fs::remove_file(&tmp)?;
            fs::File::options().write(true).create_new(true).open(&tmp)
        })
        .map_err(|_| "storage")?;
    let mut percent = 0;
    let result = crate::host_update::fetch_companion(
        &format!("{BASE}{}", r.filename()),
        r.size,
        true,
        &mut |chunk, total| {
            file.write_all(chunk)
                .map_err(|_| DownloadFailure::StorageUnavailable)?;
            if total * 100 / r.size != percent {
                percent = total * 100 / r.size;
                let _ = w.emit("companion-progress", percent);
            }
            Ok(())
        },
    );
    drop(file);
    let install = result
        .map_err(|e| match e {
            DownloadFailure::StorageUnavailable => "storage",
            DownloadFailure::SizeMismatch => "invalid",
            _ => "offline",
        })
        .and_then(|_| {
            drop(verified(&tmp, r)?);
            fs::rename(&tmp, &installer).map_err(|_| "storage")
        });
    if let Err(e) = install {
        let _ = fs::remove_file(tmp);
        return Err(e);
    }
    let guard = verified(&installer, r)?;
    Ok((installer, guard))
}

#[cfg(windows)]
fn run(paths: &Paths, w: &WebviewWindow, action: &str, expected: &str) -> Result<()> {
    use std::{os::windows::fs::OpenOptionsExt, process::Command};
    use tauri::Emitter;
    if action == "check" {
        return check();
    }
    let state = paths.snapshot()?;
    if action == "defaults" {
        if !state.registered {
            return Err("missing");
        }
        let uri: Vec<u16> = "ms-settings:defaultapps?registeredAppUser=QingPlayer"
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let opened = unsafe {
            windows_sys::Win32::UI::Shell::ShellExecuteW(
                std::ptr::null_mut(),
                std::ptr::null(),
                uri.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            )
        };
        return if opened as usize > 32 {
            Ok(())
        } else {
            Err("failed")
        };
    }
    if paths.exe().is_file()
        && fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(paths.exe())
            .is_err()
    {
        return Err("running");
    }
    match action {
        "install" => {
            let release = state.release;
            if expected != release.sha256
                || state
                    .installed
                    .is_some_and(|v| parse_version(&v) > parse_version(&release.version))
            {
                return Err("changed");
            }
            let (setup, _guard) = prepare(paths, &release, w)?;
            let _ = w.emit("companion-progress", 101u64);
            let status = Command::new(&setup)
                .current_dir(&paths.cache)
                .args([
                    "/VERYSILENT",
                    "/SP-",
                    "/NORESTART",
                    "/SUPPRESSMSGBOXES",
                    "/NOCLOSEAPPLICATIONS",
                ])
                .arg(format!("/DIR={}", paths.dir.display()))
                .status()
                .map_err(|_| "failed")?;
            let after = paths.snapshot()?;
            if !status.success() || !after.present || after.installed != Some(release.version) {
                return Err("failed");
            }
        }
        "uninstall" => {
            let (version, uninstall) = paths.registration().ok_or("missing")?;
            if version != expected {
                return Err("changed");
            }
            // The per-user Inno uninstaller only removes its own installed files.
            let status = Command::new(uninstall)
                .current_dir(&paths.dir)
                .args(["/VERYSILENT", "/NORESTART", "/SUPPRESSMSGBOXES"])
                .status()
                .map_err(|_| "failed")?;
            if !status.success() || paths.exe().exists() || paths.registration().is_some() {
                return Err("failed");
            }
        }
        _ => return Err("denied"),
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn companion_status(window: WebviewWindow) -> Result<Snapshot> {
    Paths::new(&window)?.snapshot()
}

#[tauri::command]
pub(crate) async fn companion_action(
    window: WebviewWindow,
    action: String,
    expected: String,
) -> Result<Snapshot> {
    let paths = Paths::new(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _lock = ACTIVE.try_lock().map_err(|_| "busy")?;
        #[cfg(windows)]
        run(&paths, &window, &action, &expected)?;
        drop(_lock);
        paths.snapshot()
    })
    .await
    .map_err(|_| "failed")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_release() {
        let r = Release::parse(BUNDLED.as_bytes()).unwrap();
        assert!(parse_url(&format!("{BASE}{}", r.filename())).is_ok());
        assert!(parse_url(&format!("{BASE}latest.json")).is_ok());
        for bad in [
            "../other.exe",
            "latest.json?a",
            "QingPlayer-1.2.0/evil-win-x64-setup.exe",
            "QingPlayer-01.2.0-win-x64-setup.exe",
        ] {
            assert!(parse_url(&format!("{BASE}{bad}")).is_err());
        }
        assert!(parse_url("https://example.org/latest.json").is_err());
        for field in ["sha256", "id", "size", "version"] {
            let mut invalid = serde_json::to_value(&r).unwrap();
            invalid[field] = if field == "size" {
                0.into()
            } else {
                "../oops".into()
            };
            assert!(Release::parse(&serde_json::to_vec(&invalid).unwrap()).is_err())
        }
        assert!(parse_version("0.10.0") > parse_version("0.9.9"));
    }

    #[cfg(windows)]
    #[test]
    fn verify_corruption() {
        let mut r = Release::parse(BUNDLED.as_bytes()).unwrap();
        let path = std::env::temp_dir().join(format!("qing-verify-{}.tmp", std::process::id()));
        fs::write(&path, b"abc").unwrap();
        r.size = 3;
        r.sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into();
        let file = verified(&path, &r).unwrap();
        assert!(fs::write(&path, b"xyz").is_err());
        drop(file);
        fs::write(&path, b"xyz").unwrap();
        assert!(verified(&path, &r).is_err());
        fs::remove_file(path).unwrap();
    }
}
