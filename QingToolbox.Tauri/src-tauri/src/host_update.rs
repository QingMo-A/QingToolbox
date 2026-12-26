use std::{
    cmp::Ordering,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering as AtomicOrdering},
};

#[cfg(windows)]
use std::env;
#[cfg(windows)]
use std::io::Write;

use serde::{Deserialize, Serialize};
use serde_json::Value;

const OFFICIAL_RELEASES_API: &str = "https://api.github.com/repos/QingMo-A/QingToolbox/releases";
const MAX_RELEASE_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_RELEASES: usize = 64;
const MAX_ASSETS_PER_RELEASE: usize = 64;
const MAX_TEXT_CHARS: usize = 320;
const MAX_ASSET_NAME_CHARS: usize = 256;
const MAX_ASSET_URL_CHARS: usize = 2048;
pub const MAX_INSTALLER_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_CHECKSUM_BYTES: u64 = 4 * 1024;
const MAX_REDIRECTS: usize = 5;
const MAX_MANIFEST_BYTES: u64 = 2 * 1024 * 1024;
const MAX_MANIFEST_FILES: usize = 16 * 1024;

const TAURI_INSTALLER_APP_ID: &str = "{C9E5A4D1-1E8E-4F39-8F70-9D8D1C4B7A61}";
const TAURI_UNINSTALL_KEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{C9E5A4D1-1E8E-4F39-8F70-9D8D1C4B7A61}_is1";
const PRODUCT_INSTALLER_APP_ID: &str = "{9F2E7B13-3A62-4F66-B88C-5B6DBD8AE7C4}";
const PRODUCT_UNINSTALL_KEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{9F2E7B13-3A62-4F66-B88C-5B6DBD8AE7C4}_is1";
const TAURI_MARKER_KEY: &str = "Software\\QingMo-A\\QingToolbox\\Tauri";
const TAURI_MARKER_INSTALL_KIND: &str = "tauri-production";
const TAURI_MARKER_CONTRACT_VERSION: &str = "1";
const TAURI_EXECUTABLE_NAME: &str = "QingToolbox.exe";
const TAURI_MANIFEST_NAME: &str = "portable-manifest.json";
const UPDATE_HANDOFF_TOKEN_VALUE: &str = "UpdateHandoffToken";
pub const UPDATE_HANDOFF_ARGUMENT_PREFIX: &str = "--qing-update-shutdown=";

/// The host-update contract is intentionally backend-owned. The Vue shell
/// receives this projection and never receives a release download URL or
/// installer path.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostUpdateSnapshot {
    pub generated_at: String,
    pub state: String,
    pub current_version: String,
    pub latest_version: String,
    pub published_at: String,
    pub last_checked: String,
    pub summary: String,
    pub show_banner: bool,
    pub download_state: String,
    pub bytes_received: u64,
    pub expected_bytes: u64,
    pub download_error: String,
    pub can_check: bool,
    pub can_download: bool,
    pub can_cancel_download: bool,
    pub can_install: bool,
    pub installation_supported: bool,
    pub install_message: String,
}

impl HostUpdateSnapshot {
    pub fn ready(current_version: impl Into<String>, generated_at: impl Into<String>) -> Self {
        Self {
            generated_at: generated_at.into(),
            state: "NotChecked".to_string(),
            current_version: current_version.into(),
            latest_version: String::new(),
            published_at: String::new(),
            last_checked: String::new(),
            summary: "可以检查 QingToolbox 官方更新。".to_string(),
            show_banner: false,
            download_state: "NotDownloaded".to_string(),
            bytes_received: 0,
            expected_bytes: 0,
            download_error: String::new(),
            can_check: true,
            can_download: false,
            can_cancel_download: false,
            can_install: false,
            installation_supported: false,
            install_message: String::new(),
        }
    }

    pub fn unavailable(
        current_version: impl Into<String>,
        generated_at: impl Into<String>,
    ) -> Self {
        Self {
            generated_at: generated_at.into(),
            state: "DisabledByEnvironment".to_string(),
            current_version: current_version.into(),
            latest_version: String::new(),
            published_at: String::new(),
            last_checked: String::new(),
            summary: "当前环境已禁用工具箱更新。".to_string(),
            show_banner: false,
            download_state: "DisabledByEnvironment".to_string(),
            bytes_received: 0,
            expected_bytes: 0,
            download_error: String::new(),
            can_check: false,
            can_download: false,
            can_cancel_download: false,
            can_install: false,
            installation_supported: false,
            install_message: String::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct HostUpdateState {
    snapshot: HostUpdateSnapshot,
    generation: u64,
    release: Option<HostReleaseInfo>,
}

impl HostUpdateState {
    pub fn new(current_version: impl Into<String>, generated_at: impl Into<String>) -> Self {
        Self {
            snapshot: HostUpdateSnapshot::ready(current_version, generated_at),
            generation: 0,
            release: None,
        }
    }

    pub fn disabled(current_version: impl Into<String>, generated_at: impl Into<String>) -> Self {
        Self {
            snapshot: HostUpdateSnapshot::unavailable(current_version, generated_at),
            generation: 0,
            release: None,
        }
    }

    pub fn snapshot(&self) -> HostUpdateSnapshot {
        self.snapshot.clone()
    }

    pub fn begin_check(&mut self, generated_at: impl Into<String>) -> u64 {
        self.generation = self.generation.saturating_add(1);
        self.snapshot.state = "Checking".to_string();
        self.snapshot.generated_at = generated_at.into();
        self.snapshot.summary = "正在检查官方更新…".to_string();
        self.snapshot.latest_version.clear();
        self.snapshot.published_at.clear();
        self.snapshot.download_error.clear();
        self.snapshot.can_check = false;
        self.snapshot.show_banner = false;
        self.snapshot.download_state = "NotDownloaded".to_string();
        self.snapshot.bytes_received = 0;
        self.snapshot.expected_bytes = 0;
        self.snapshot.can_download = false;
        self.snapshot.can_cancel_download = false;
        self.snapshot.can_install = false;
        self.snapshot.installation_supported = false;
        self.snapshot.install_message.clear();
        self.release = None;
        self.generation
    }

    pub fn finish_check(
        &mut self,
        generation: u64,
        current_version: &str,
        checked_at: impl Into<String>,
        result: Result<Option<HostReleaseInfo>, String>,
    ) -> HostUpdateSnapshot {
        if generation != self.generation {
            return self.snapshot();
        }
        let checked_at = checked_at.into();
        self.snapshot.generated_at = checked_at.clone();
        self.snapshot.last_checked = checked_at;
        self.snapshot.current_version = current_version.to_string();
        self.snapshot.can_check = true;
        self.snapshot.download_state = "NotDownloaded".to_string();
        self.snapshot.can_download = false;
        self.snapshot.can_cancel_download = false;
        self.snapshot.can_install = false;
        self.snapshot.installation_supported = false;
        self.snapshot.show_banner = false;
        self.snapshot.bytes_received = 0;
        self.snapshot.expected_bytes = 0;
        self.snapshot.download_error.clear();
        self.snapshot.install_message.clear();

        match result {
            Ok(Some(release)) => {
                self.snapshot.state = "UpdateAvailable".to_string();
                self.snapshot.latest_version = release.version.clone();
                self.snapshot.published_at = release.published_at.clone();
                self.snapshot.summary = if release.summary.is_empty() {
                    "发现新的 QingToolbox 版本。".to_string()
                } else {
                    release.summary.clone()
                };
                self.snapshot.install_message =
                    "可由工具箱下载、校验并覆盖安装此版本。".to_string();
                self.snapshot.show_banner = true;
                self.snapshot.can_download = true;
                self.release = Some(release);
            }
            Ok(None) => {
                self.snapshot.state = "UpToDate".to_string();
                self.snapshot.latest_version.clear();
                self.snapshot.published_at.clear();
                self.snapshot.summary = "当前已是最新版本。".to_string();
                self.release = None;
            }
            Err(_) => {
                self.snapshot.state = "Failed".to_string();
                self.snapshot.latest_version.clear();
                self.snapshot.published_at.clear();
                self.snapshot.summary = "无法检查官方更新。".to_string();
                self.release = None;
            }
        }
        self.snapshot()
    }

    /// Begin a download and return an opaque generation plus the backend-owned
    /// release metadata. The caller never serializes this metadata to Vue.
    pub fn begin_download(&mut self) -> Option<(u64, HostReleaseInfo)> {
        let release = self.release.clone()?;
        if self.snapshot.state != "UpdateAvailable"
            || matches!(
                self.snapshot.download_state.as_str(),
                "Downloading" | "Verifying"
            )
        {
            return None;
        }
        self.generation = self.generation.saturating_add(1);
        self.snapshot.download_state = "Downloading".to_string();
        self.snapshot.bytes_received = 0;
        self.snapshot.expected_bytes = release.installer.size;
        self.snapshot.download_error.clear();
        self.snapshot.can_check = false;
        self.snapshot.can_download = false;
        self.snapshot.can_cancel_download = true;
        self.snapshot.can_install = false;
        self.snapshot.installation_supported = false;
        self.snapshot.install_message = "下载完成后将再次校验安装包。".to_string();
        Some((self.generation, release))
    }

    pub fn report_download_progress(&mut self, generation: u64, bytes_received: u64) {
        if generation != self.generation || self.snapshot.download_state != "Downloading" {
            return;
        }
        self.snapshot.bytes_received = bytes_received.min(self.snapshot.expected_bytes);
    }

    pub fn mark_download_verifying(&mut self, generation: u64) {
        if generation != self.generation {
            return;
        }
        self.snapshot.download_state = "Verifying".to_string();
        self.snapshot.can_cancel_download = true;
    }

    pub fn finish_download(
        &mut self,
        generation: u64,
        result: Result<(), DownloadFailure>,
        installation_supported: bool,
    ) -> HostUpdateSnapshot {
        if generation != self.generation {
            return self.snapshot();
        }
        self.snapshot.can_cancel_download = false;
        self.snapshot.can_check = true;
        self.snapshot.can_install = false;
        self.snapshot.installation_supported = false;
        self.snapshot.can_download = false;
        match result {
            Ok(()) => {
                self.snapshot.download_state = "ReadyToInstall".to_string();
                self.snapshot.bytes_received = self.snapshot.expected_bytes;
                self.snapshot.download_error.clear();
                self.snapshot.installation_supported = installation_supported;
                self.snapshot.can_install = installation_supported;
                self.snapshot.install_message = if installation_supported {
                    "安装包已校验，可以交接给当前 Tauri Production 安装器。".to_string()
                } else {
                    "当前安装环境不支持宿主更新交接。".to_string()
                };
            }
            Err(DownloadFailure::Cancelled) => {
                self.snapshot.download_state = "Cancelled".to_string();
                self.snapshot.bytes_received = 0;
                self.snapshot.download_error.clear();
                self.snapshot.can_download = true;
                self.snapshot.install_message.clear();
            }
            Err(_) => {
                self.snapshot.download_state = "Failed".to_string();
                self.snapshot.bytes_received = 0;
                self.snapshot.download_error = "下载或校验失败。".to_string();
                self.snapshot.can_download = true;
                self.snapshot.install_message.clear();
            }
        }
        self.snapshot()
    }

    pub fn is_installing(&self) -> bool {
        self.snapshot.download_state == "Installing"
    }

    /// Reserve one verified release for the installer handoff. This state
    /// transition is the in-memory concurrency gate; a second request cannot
    /// reserve the same release while the first request is validating it.
    pub fn begin_install(&mut self) -> Option<(u64, HostReleaseInfo)> {
        let release = self.release.clone()?;
        if self.snapshot.download_state != "ReadyToInstall"
            || !self.snapshot.can_install
            || !self.snapshot.installation_supported
        {
            return None;
        }
        self.generation = self.generation.saturating_add(1);
        self.snapshot.state = "Installing".to_string();
        self.snapshot.download_state = "Installing".to_string();
        self.snapshot.can_check = false;
        self.snapshot.can_download = false;
        self.snapshot.can_cancel_download = false;
        self.snapshot.can_install = false;
        self.snapshot.install_message = "正在启动更新安装程序。".to_string();
        Some((self.generation, release))
    }

    pub fn finish_install(
        &mut self,
        generation: u64,
        result: Result<(), InstallFailure>,
    ) -> HostUpdateSnapshot {
        if generation != self.generation {
            return self.snapshot();
        }
        self.snapshot.can_check = true;
        self.snapshot.can_download = false;
        self.snapshot.can_cancel_download = false;
        self.snapshot.can_install = false;
        match result {
            Ok(()) => {
                self.snapshot.download_state = "Installing".to_string();
                self.snapshot.install_message = "更新安装程序已启动，宿主即将退出。".to_string();
            }
            Err(_) => {
                self.snapshot.state = "UpdateAvailable".to_string();
                self.snapshot.download_state = "Failed".to_string();
                self.snapshot.download_error = "无法启动更新安装程序。".to_string();
                self.snapshot.installation_supported = false;
                self.snapshot.install_message.clear();
                self.snapshot.can_download = true;
            }
        }
        self.snapshot()
    }

    #[cfg(test)]
    fn release(&self) -> Option<&HostReleaseInfo> {
        self.release.as_ref()
    }
}

#[derive(Debug, Clone)]
pub struct HostUpdateCheck {
    pub checked_at: String,
    pub release: Option<HostReleaseInfo>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum DownloadFailure {
    Cancelled,
    SourceUnavailable,
    SourceInvalid,
    UntrustedRedirect,
    StorageUnavailable,
    SizeMismatch,
    HashMismatch,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum InstallFailure {
    UnsupportedInstallation,
    CacheUnavailable,
    CacheInvalid,
    InstallerLaunchFailed,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct HostReleaseInfo {
    pub version: String,
    pub published_at: String,
    pub summary: String,
    installer: HostReleaseAsset,
    checksum: HostReleaseAsset,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
struct HostReleaseAsset {
    id: u64,
    name: String,
    url: String,
    size: u64,
}

#[derive(Debug, Clone)]
struct ReleaseRecord {
    tag_name: String,
    draft: bool,
    published_at: String,
    body: Option<String>,
    assets: Vec<HostReleaseAsset>,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Option<Vec<VersionIdentifier>>,
    build: Option<String>,
}

#[derive(Debug, Clone, Eq, PartialEq)]
enum VersionIdentifier {
    Numeric(u64),
    Text(String),
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then(self.minor.cmp(&other.minor))
            .then(self.patch.cmp(&other.patch))
            .then_with(|| match (&self.prerelease, &other.prerelease) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(left), Some(right)) => {
                    for (left, right) in left.iter().zip(right) {
                        let ordering = match (left, right) {
                            (VersionIdentifier::Numeric(a), VersionIdentifier::Numeric(b)) => {
                                a.cmp(b)
                            }
                            (VersionIdentifier::Numeric(_), VersionIdentifier::Text(_)) => {
                                Ordering::Less
                            }
                            (VersionIdentifier::Text(_), VersionIdentifier::Numeric(_)) => {
                                Ordering::Greater
                            }
                            (VersionIdentifier::Text(a), VersionIdentifier::Text(b)) => a.cmp(b),
                        };
                        if ordering != Ordering::Equal {
                            return ordering;
                        }
                    }
                    left.len().cmp(&right.len())
                }
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(parts) = &self.prerelease {
            write!(
                formatter,
                "-{}",
                parts
                    .iter()
                    .map(|part| match part {
                        VersionIdentifier::Numeric(value) => value.to_string(),
                        VersionIdentifier::Text(value) => value.clone(),
                    })
                    .collect::<Vec<_>>()
                    .join(".")
            )?;
        }
        if let Some(build) = &self.build {
            write!(formatter, "+{build}")?;
        }
        Ok(())
    }
}

pub fn check_official_release(
    current_version: &str,
    checked_at: String,
) -> Result<HostUpdateCheck, ()> {
    let current = parse_version(current_version)?;
    let json = fetch_official_releases()?;
    let records = parse_releases(&json)?;
    Ok(HostUpdateCheck {
        checked_at,
        release: select_best_release(&records, &current),
    })
}

pub(crate) fn parse_version(raw: &str) -> Result<Version, ()> {
    if raw.is_empty() || raw.chars().count() > 128 || raw.chars().any(char::is_whitespace) {
        return Err(());
    }
    let (without_build, build) = match raw.split_once('+') {
        Some((core, build)) if !build.is_empty() && valid_identifiers(build, false) => {
            (core, Some(build.to_string()))
        }
        Some(_) => return Err(()),
        None => (raw, None),
    };
    let (core, prerelease) = match without_build.split_once('-') {
        Some((core, prerelease))
            if !prerelease.is_empty() && valid_identifiers(prerelease, true) =>
        {
            (core, Some(parse_identifiers(prerelease)?))
        }
        Some(_) => return Err(()),
        None => (without_build, None),
    };
    let mut parts = core.split('.');
    let major = parse_core_number(parts.next().ok_or(())?)?;
    let minor = parse_core_number(parts.next().ok_or(())?)?;
    let patch = parse_core_number(parts.next().ok_or(())?)?;
    if parts.next().is_some() {
        return Err(());
    }
    Ok(Version {
        major,
        minor,
        patch,
        prerelease,
        build,
    })
}

fn parse_core_number(raw: &str) -> Result<u64, ()> {
    if raw.is_empty() || (raw.len() > 1 && raw.starts_with('0')) {
        return Err(());
    }
    raw.parse().map_err(|_| ())
}

fn valid_identifiers(raw: &str, reject_numeric_leading_zero: bool) -> bool {
    raw.split('.').all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            && (!reject_numeric_leading_zero
                || part.len() == 1
                || !part.bytes().all(|byte| byte.is_ascii_digit())
                || !part.starts_with('0'))
    })
}

fn parse_identifiers(raw: &str) -> Result<Vec<VersionIdentifier>, ()> {
    raw.split('.')
        .map(|part| {
            if part.bytes().all(|byte| byte.is_ascii_digit()) {
                Ok(VersionIdentifier::Numeric(part.parse().map_err(|_| ())?))
            } else {
                Ok(VersionIdentifier::Text(part.to_string()))
            }
        })
        .collect()
}

fn release_channel(version: &Version) -> u8 {
    let Some(VersionIdentifier::Text(label)) =
        version.prerelease.as_ref().and_then(|parts| parts.first())
    else {
        return 3;
    };
    if label.starts_with("rc") {
        2
    } else if label.starts_with("beta") {
        1
    } else {
        0
    }
}

fn parse_releases(json: &str) -> Result<Vec<ReleaseRecord>, ()> {
    if json.len() > MAX_RELEASE_RESPONSE_BYTES {
        return Err(());
    }
    let root: Value = serde_json::from_str(json).map_err(|_| ())?;
    let releases = root.as_array().ok_or(())?;
    if releases.len() > MAX_RELEASES {
        return Err(());
    }
    let mut result = Vec::with_capacity(releases.len());
    for release in releases {
        let Some(tag_name) = release.get("tag_name").and_then(Value::as_str) else {
            continue;
        };
        if tag_name.chars().count() > 128 {
            continue;
        }
        let Some(assets_value) = release.get("assets").and_then(Value::as_array) else {
            continue;
        };
        if assets_value.len() > MAX_ASSETS_PER_RELEASE {
            continue;
        }
        let assets = assets_value
            .iter()
            .filter_map(parse_asset)
            .collect::<Vec<_>>();
        let published_at = release
            .get("published_at")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if published_at.chars().count() > 128 {
            continue;
        }
        result.push(ReleaseRecord {
            tag_name: tag_name.to_string(),
            draft: release
                .get("draft")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            published_at: published_at.to_string(),
            body: release
                .get("body")
                .and_then(Value::as_str)
                .map(str::to_string),
            assets,
        });
    }
    Ok(result)
}

fn parse_asset(value: &Value) -> Option<HostReleaseAsset> {
    let name = value.get("name").and_then(Value::as_str)?;
    let url = value.get("browser_download_url").and_then(Value::as_str)?;
    let id = value.get("id").and_then(Value::as_u64)?;
    let size = value.get("size").and_then(Value::as_u64)?;
    if id == 0
        || size == 0
        || name.is_empty()
        || name.chars().count() > MAX_ASSET_NAME_CHARS
        || url.chars().count() > MAX_ASSET_URL_CHARS
        || !is_official_asset_url(url)
    {
        return None;
    }
    Some(HostReleaseAsset {
        id,
        name: name.to_string(),
        url: url.to_string(),
        size,
    })
}

fn is_official_asset_url(url: &str) -> bool {
    url.starts_with("https://github.com/QingMo-A/QingToolbox/releases/download/")
        && !url.contains(['?', '#'])
}

fn select_best_release(records: &[ReleaseRecord], current: &Version) -> Option<HostReleaseInfo> {
    let current_channel = release_channel(current);
    records
        .iter()
        .filter_map(|record| {
            if record.draft {
                return None;
            }
            let tag = record
                .tag_name
                .strip_prefix('v')
                .or_else(|| record.tag_name.strip_prefix('V'))
                .unwrap_or(&record.tag_name);
            let version = parse_version(tag).ok()?;
            if version <= *current || release_channel(&version) < current_channel {
                return None;
            }
            let version_text = version.to_string();
            // The migration installer has its own asset identity. Never
            // select the legacy WPF setup artifact, even if a release contains
            // both installers.
            let installer_name = format!("QingToolbox-{version_text}-win-x64-tauri-setup.exe");
            let checksum_name = format!("{installer_name}.sha256");
            let installers = record
                .assets
                .iter()
                .filter(|asset| asset.name == installer_name && asset.size <= MAX_INSTALLER_BYTES)
                .collect::<Vec<_>>();
            let checksums = record
                .assets
                .iter()
                .filter(|asset| asset.name == checksum_name && asset.size <= MAX_CHECKSUM_BYTES)
                .collect::<Vec<_>>();
            if installers.len() != 1 || checksums.len() != 1 {
                return None;
            }
            Some((
                version,
                HostReleaseInfo {
                    version: version_text,
                    published_at: record.published_at.clone(),
                    summary: summarize(record.body.as_deref()),
                    installer: installers[0].clone(),
                    checksum: checksums[0].clone(),
                },
            ))
        })
        .max_by(|left, right| left.0.cmp(&right.0))
        .map(|(_, release)| release)
}

fn summarize(body: Option<&str>) -> String {
    let Some(body) = body else {
        return String::new();
    };
    let plain = body.replace(['\r', '\n'], " ").replace(['#', '*', '`'], "");
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = plain.chars();
    let mut result = chars.by_ref().take(MAX_TEXT_CHARS).collect::<String>();
    if chars.next().is_some() {
        // The limit counts Unicode scalar values, not UTF-8 bytes. Pop one
        // complete character to reserve space for the ellipsis; byte-indexed
        // String::truncate can panic on Chinese/emoji release notes.
        result.pop();
        result.push('…');
    }
    result
}

fn is_safe_asset_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= MAX_ASSET_NAME_CHARS
        && Path::new(name).file_name().and_then(|value| value.to_str()) == Some(name)
        && !name.contains(['/', '\\', ':', '\0'])
}

fn cache_paths(
    release: &HostReleaseInfo,
    cache_root: &Path,
) -> Result<(PathBuf, PathBuf, PathBuf, PathBuf), DownloadFailure> {
    if !is_safe_asset_name(&release.installer.name) || !is_safe_asset_name(&release.checksum.name) {
        return Err(DownloadFailure::SourceInvalid);
    }
    let directory = cache_root
        .join(&release.version)
        .join(format!("{}-{}", release.installer.id, release.checksum.id));
    let installer = directory.join(&release.installer.name);
    let checksum = directory.join(&release.checksum.name);
    let installer_part = directory.join(format!("{}.part", release.installer.name));
    let checksum_part = directory.join(format!("{}.part", release.checksum.name));
    if installer.parent() != Some(directory.as_path())
        || checksum.parent() != Some(directory.as_path())
        || installer_part.parent() != Some(directory.as_path())
        || checksum_part.parent() != Some(directory.as_path())
    {
        return Err(DownloadFailure::SourceInvalid);
    }
    Ok((directory, installer, checksum, installer_part))
}

fn resolve_checksum_part(directory: &Path, name: &str) -> PathBuf {
    directory.join(format!("{name}.part"))
}

fn parse_sidecar(bytes: &[u8], installer_name: &str) -> Result<String, DownloadFailure> {
    if bytes.is_empty()
        || bytes.len() as u64 > MAX_CHECKSUM_BYTES
        || !is_safe_asset_name(installer_name)
    {
        return Err(DownloadFailure::SourceInvalid);
    }
    let mut text = std::str::from_utf8(bytes).map_err(|_| DownloadFailure::SourceInvalid)?;
    if let Some(value) = text.strip_suffix('\n') {
        text = value.strip_suffix('\r').unwrap_or(value);
    }
    let Some((hash, name)) = text.split_once("  ") else {
        return Err(DownloadFailure::SourceInvalid);
    };
    if hash.len() != 64
        || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        || name != installer_name
        || !is_safe_asset_name(name)
    {
        return Err(DownloadFailure::SourceInvalid);
    }
    Ok(hash.to_ascii_uppercase())
}

fn validate_release_for_handoff(release: &HostReleaseInfo) -> Result<(), InstallFailure> {
    let version = parse_version(&release.version).map_err(|_| InstallFailure::CacheInvalid)?;
    let version_text = version.to_string();
    if version_text != release.version {
        return Err(InstallFailure::CacheInvalid);
    }
    let installer_name = format!("QingToolbox-{version_text}-win-x64-tauri-setup.exe");
    let checksum_name = format!("{installer_name}.sha256");
    if release.installer.name != installer_name
        || release.checksum.name != checksum_name
        || release.installer.id == 0
        || release.checksum.id == 0
        || release.installer.size == 0
        || release.installer.size > MAX_INSTALLER_BYTES
        || release.checksum.size == 0
        || release.checksum.size > MAX_CHECKSUM_BYTES
        || !is_release_asset_url(&release.installer.url, &installer_name)
        || !is_release_asset_url(&release.checksum.url, &checksum_name)
    {
        return Err(InstallFailure::CacheInvalid);
    }
    Ok(())
}

fn is_release_asset_url(url: &str, asset_name: &str) -> bool {
    is_official_asset_url(url)
        && url
            .strip_prefix("https://github.com/QingMo-A/QingToolbox/releases/download/")
            .is_some_and(|path| path.ends_with(&format!("/{asset_name}")))
}

fn hash_file(path: &Path, cancel: &AtomicBool) -> Result<String, DownloadFailure> {
    use sha2::{Digest, Sha256};
    let mut input = fs::File::open(path).map_err(|_| DownloadFailure::StorageUnavailable)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        if cancel.load(AtomicOrdering::Relaxed) {
            return Err(DownloadFailure::Cancelled);
        }
        let read = std::io::Read::read(&mut input, &mut buffer)
            .map_err(|_| DownloadFailure::StorageUnavailable)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:X}", hasher.finalize()))
}

fn verify_cached(
    release: &HostReleaseInfo,
    installer: &Path,
    checksum: &Path,
    cancel: &AtomicBool,
) -> Result<bool, DownloadFailure> {
    let installer_len = match fs::symlink_metadata(installer) {
        Ok(metadata) if metadata.file_type().is_file() && !metadata.file_type().is_symlink() => {
            metadata
        }
        Ok(_) => return Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err(DownloadFailure::StorageUnavailable),
    };
    let checksum_len = match fs::symlink_metadata(checksum) {
        Ok(metadata) if metadata.file_type().is_file() && !metadata.file_type().is_symlink() => {
            metadata
        }
        Ok(_) => return Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err(DownloadFailure::StorageUnavailable),
    };
    if installer_len.len() != release.installer.size
        || checksum_len.len() != release.checksum.size
        || checksum_len.len() > MAX_CHECKSUM_BYTES
    {
        return Ok(false);
    }
    let sidecar = match fs::read(checksum) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err(DownloadFailure::StorageUnavailable),
    };
    // A corrupt or stale sidecar is a cache miss. This lets a subsequent
    // download replace the whole cache entry instead of permanently wedging
    // the updater on a malformed file.
    let expected = match parse_sidecar(&sidecar, &release.installer.name) {
        Ok(value) => value,
        Err(_) => return Ok(false),
    };
    match hash_file(installer, cancel) {
        Ok(actual) => Ok(actual == expected),
        Err(DownloadFailure::Cancelled) => Err(DownloadFailure::Cancelled),
        Err(DownloadFailure::StorageUnavailable) => Err(DownloadFailure::StorageUnavailable),
        Err(_) => Ok(false),
    }
}

fn remove_best_effort(path: &Path) {
    let _ = fs::remove_file(path);
}

/// Download, verify and atomically publish one installer into the backend-owned
/// cache. The progress callback carries only byte counts and is never exposed
/// as a path or URL.
pub fn download_official_release<F, V>(
    release: &HostReleaseInfo,
    cache_root: &Path,
    cancel: &AtomicBool,
    mut progress: F,
    mut verifying: V,
) -> Result<PathBuf, DownloadFailure>
where
    F: FnMut(u64),
    V: FnMut(),
{
    if release.installer.size == 0
        || release.installer.size > MAX_INSTALLER_BYTES
        || release.checksum.size == 0
        || release.checksum.size > MAX_CHECKSUM_BYTES
    {
        return Err(DownloadFailure::SourceInvalid);
    }
    let (directory, installer, checksum, installer_part) = cache_paths(release, cache_root)?;
    let checksum_part = resolve_checksum_part(&directory, &release.checksum.name);
    fs::create_dir_all(&directory).map_err(|_| DownloadFailure::StorageUnavailable)?;
    if verify_cached(release, &installer, &checksum, cancel)? {
        progress(release.installer.size);
        return Ok(installer);
    }
    remove_best_effort(&installer);
    remove_best_effort(&checksum);
    remove_best_effort(&installer_part);
    remove_best_effort(&checksum_part);
    if cancel.load(AtomicOrdering::Relaxed) {
        return Err(DownloadFailure::Cancelled);
    }

    let outcome = (|| {
        let sidecar = download_asset_bytes(&release.checksum, cancel)?;
        let expected_hash = parse_sidecar(&sidecar, &release.installer.name)
            .map_err(|_| DownloadFailure::SourceInvalid)?;
        fs::write(&checksum_part, &sidecar).map_err(|_| DownloadFailure::StorageUnavailable)?;
        progress(0);
        download_asset_file(&release.installer, &installer_part, cancel, &mut progress)?;
        verifying();
        let actual_hash = hash_file(&installer_part, cancel)?;
        if actual_hash != expected_hash {
            return Err(DownloadFailure::HashMismatch);
        }
        if cancel.load(AtomicOrdering::Relaxed) {
            return Err(DownloadFailure::Cancelled);
        }
        fs::rename(&checksum_part, &checksum).map_err(|_| DownloadFailure::StorageUnavailable)?;
        fs::rename(&installer_part, &installer).map_err(|_| DownloadFailure::StorageUnavailable)?;
        Ok(installer.clone())
    })();
    if outcome.is_err() {
        remove_best_effort(&installer_part);
        remove_best_effort(&checksum_part);
    }
    outcome
}

/// Revalidate a cached installer immediately before handoff. This is kept
/// separate from the download state machine so a caller cannot rely solely on
/// an earlier `ReadyToInstall` snapshot after the cache or release metadata
/// may have changed.
pub fn prepare_installer_for_handoff(
    release: &HostReleaseInfo,
    cache_root: &Path,
) -> Result<PathBuf, InstallFailure> {
    validate_release_for_handoff(release)?;
    let (_, installer, checksum, _) =
        cache_paths(release, cache_root).map_err(|_| InstallFailure::CacheInvalid)?;
    let cancel = AtomicBool::new(false);
    match verify_cached(release, &installer, &checksum, &cancel) {
        Ok(true) => Ok(installer),
        Ok(false) => Err(InstallFailure::CacheInvalid),
        Err(_) => Err(InstallFailure::CacheUnavailable),
    }
}

/// Generate a one-session token used only by the installed Inno Setup package
/// to ask the already-running host to shut down cleanly. The token is not an
/// authorization boundary for installation; the installer is independently
/// verified before handoff. It prevents accidental or stale secondary-instance
/// arguments from closing the host.
pub fn new_update_handoff_token() -> Option<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub fn update_handoff_token_from_args(args: &[String]) -> Option<&str> {
    let mut tokens = args
        .iter()
        .filter_map(|arg| arg.strip_prefix(UPDATE_HANDOFF_ARGUMENT_PREFIX));
    let token = tokens.next()?;
    if tokens.next().is_some() || !valid_update_handoff_token(token) {
        return None;
    }
    Some(token)
}

pub fn update_handoff_token_matches(expected: &str, actual: &str) -> bool {
    if !valid_update_handoff_token(expected) || !valid_update_handoff_token(actual) {
        return false;
    }
    expected
        .as_bytes()
        .iter()
        .zip(actual.as_bytes())
        .fold(0u8, |difference, (left, right)| difference | (left ^ right))
        == 0
}

#[cfg(windows)]
pub fn registered_update_handoff_token_matches(actual: &str) -> bool {
    if !valid_update_handoff_token(actual) {
        return false;
    }
    registry_string(TAURI_MARKER_KEY, UPDATE_HANDOFF_TOKEN_VALUE)
        .ok()
        .is_some_and(|expected| update_handoff_token_matches(expected.trim(), actual))
}

#[cfg(not(windows))]
pub fn registered_update_handoff_token_matches(_actual: &str) -> bool {
    false
}

fn valid_update_handoff_token(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(windows)]
pub fn publish_update_handoff_token(token: &str) -> bool {
    use std::ffi::c_void;
    use windows_sys::Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ},
    };

    if !valid_update_handoff_token(token) {
        return false;
    }
    let key = wide_registry_text(TAURI_MARKER_KEY);
    let value = wide_registry_text(UPDATE_HANDOFF_TOKEN_VALUE);
    let data = wide_registry_text(token);
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            REG_SZ,
            data.as_ptr() as *const c_void,
            (data.len() * std::mem::size_of::<u16>()) as u32,
        ) == ERROR_SUCCESS
    }
}

#[cfg(not(windows))]
pub fn publish_update_handoff_token(_token: &str) -> bool {
    false
}

#[cfg(windows)]
pub fn clear_update_handoff_token(expected: &str) {
    use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, HKEY_CURRENT_USER};

    if !valid_update_handoff_token(expected) {
        return;
    }
    let Ok(current) = registry_string(TAURI_MARKER_KEY, UPDATE_HANDOFF_TOKEN_VALUE) else {
        return;
    };
    if !update_handoff_token_matches(expected, current.trim()) {
        return;
    }
    let key = wide_registry_text(TAURI_MARKER_KEY);
    let value = wide_registry_text(UPDATE_HANDOFF_TOKEN_VALUE);
    unsafe {
        RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr());
    }
}

#[cfg(not(windows))]
pub fn clear_update_handoff_token(_expected: &str) {}

#[cfg(windows)]
fn wide_registry_text(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
pub fn is_supported_tauri_production_installation() -> bool {
    verify_installed_tauri_production().is_ok()
}

#[cfg(not(windows))]
pub fn is_supported_tauri_production_installation() -> bool {
    false
}

/// Closing a registered host is a recovery operation, not permission to install
/// a downloaded payload. Stale version metadata or a dirty build manifest must
/// not disable the authenticated shutdown channel needed to repair that install.
#[cfg(windows)]
pub fn is_supported_update_shutdown_target() -> bool {
    current_registered_tauri_installation().is_ok()
}

#[cfg(not(windows))]
pub fn is_supported_update_shutdown_target() -> bool {
    false
}

#[cfg(windows)]
struct RegisteredTauriInstallation {
    executable: PathBuf,
    install_root: PathBuf,
    uninstall_key: &'static str,
}

#[cfg(windows)]
fn current_registered_tauri_installation() -> Result<RegisteredTauriInstallation, InstallFailure> {
    verify_registered_tauri_installation(
        &env::current_exe().map_err(|_| InstallFailure::UnsupportedInstallation)?,
        registry_string,
    )
}

#[cfg(windows)]
fn verify_registered_tauri_installation(
    executable: &Path,
    registry_value: impl Fn(&str, &str) -> Result<String, InstallFailure>,
) -> Result<RegisteredTauriInstallation, InstallFailure> {
    let executable =
        fs::canonicalize(executable).map_err(|_| InstallFailure::UnsupportedInstallation)?;
    if executable.file_name().and_then(|value| value.to_str()) != Some(TAURI_EXECUTABLE_NAME) {
        return Err(InstallFailure::UnsupportedInstallation);
    }
    let install_root = executable
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .ok_or(InstallFailure::UnsupportedInstallation)?;
    if is_true_unc_path(&install_root.to_string_lossy()) {
        return Err(InstallFailure::UnsupportedInstallation);
    }

    // Merely finding a legacy WPF uninstall record is insufficient: require the
    // Tauri marker, exact installed executable and matching uninstall identity.
    let installer_id = registry_value(TAURI_MARKER_KEY, "AppId")?;
    let (uninstall_key, expected_display_name) = match installer_id.as_str() {
        TAURI_INSTALLER_APP_ID => (TAURI_UNINSTALL_KEY, "QingToolbox Tauri"),
        PRODUCT_INSTALLER_APP_ID => (PRODUCT_UNINSTALL_KEY, "QingToolbox"),
        _ => return Err(InstallFailure::UnsupportedInstallation),
    };
    let marker_location = registry_value(TAURI_MARKER_KEY, "InstallLocation")?;
    let uninstall_location = registry_value(uninstall_key, "InstallLocation")?;
    let marker_root = canonical_local_path(&marker_location)?;
    let uninstall_root = canonical_local_path(&uninstall_location)?;
    let executable_root =
        fs::canonicalize(install_root).map_err(|_| InstallFailure::UnsupportedInstallation)?;
    if marker_root != uninstall_root || marker_root != executable_root {
        return Err(InstallFailure::UnsupportedInstallation);
    }

    for (name, expected) in [
        ("InstallKind", TAURI_MARKER_INSTALL_KIND),
        ("InstallerContractVersion", TAURI_MARKER_CONTRACT_VERSION),
        ("Distribution", "production"),
        ("Backend", "rust"),
        ("Framework", "tauri-2"),
        ("Frontend", "vue-3"),
        ("BuildProfile", "release"),
        ("ExecutableName", TAURI_EXECUTABLE_NAME),
        ("ManifestFileName", TAURI_MANIFEST_NAME),
    ] {
        if registry_value(TAURI_MARKER_KEY, name)?.trim() != expected {
            return Err(InstallFailure::UnsupportedInstallation);
        }
    }

    let display_name = registry_value(uninstall_key, "DisplayName")?;
    if display_name != expected_display_name {
        return Err(InstallFailure::UnsupportedInstallation);
    }
    let display_icon = registry_value(uninstall_key, "DisplayIcon")?;
    let display_icon =
        registered_command_path(&display_icon).ok_or(InstallFailure::UnsupportedInstallation)?;
    if fs::canonicalize(display_icon).map_err(|_| InstallFailure::UnsupportedInstallation)?
        != executable
    {
        return Err(InstallFailure::UnsupportedInstallation);
    }
    let uninstall_string = registry_value(uninstall_key, "UninstallString")?;
    let uninstall_executable = registered_command_path(&uninstall_string)
        .ok_or(InstallFailure::UnsupportedInstallation)?;
    let expected_uninstaller = install_root.join("unins000.exe");
    if fs::canonicalize(uninstall_executable)
        .map_err(|_| InstallFailure::UnsupportedInstallation)?
        != fs::canonicalize(expected_uninstaller)
            .map_err(|_| InstallFailure::UnsupportedInstallation)?
    {
        return Err(InstallFailure::UnsupportedInstallation);
    }

    Ok(RegisteredTauriInstallation {
        install_root: install_root.to_path_buf(),
        executable,
        uninstall_key,
    })
}

#[cfg(windows)]
fn verify_installed_tauri_production() -> Result<(), InstallFailure> {
    let installation = current_registered_tauri_installation()?;
    verify_production_payload(&installation, registry_string)
}

#[cfg(windows)]
fn verify_production_payload(
    installation: &RegisteredTauriInstallation,
    registry_value: impl Fn(&str, &str) -> Result<String, InstallFailure>,
) -> Result<(), InstallFailure> {
    let RegisteredTauriInstallation {
        executable,
        install_root,
        uninstall_key,
    } = installation;
    let manifest_path = install_root.join(TAURI_MANIFEST_NAME);
    let manifest_metadata = fs::symlink_metadata(&manifest_path)
        .map_err(|_| InstallFailure::UnsupportedInstallation)?;
    if !manifest_metadata.file_type().is_file() || manifest_metadata.file_type().is_symlink() {
        return Err(InstallFailure::UnsupportedInstallation);
    }
    let manifest_bytes =
        fs::read(&manifest_path).map_err(|_| InstallFailure::UnsupportedInstallation)?;
    if manifest_bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(InstallFailure::UnsupportedInstallation);
    }
    // Windows PowerShell 5 historically wrote these manifests as UTF-8+BOM.
    // Accept that encoding without relaxing any identity or payload checks.
    let json_bytes = manifest_bytes
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(&manifest_bytes);
    let manifest: ProductionManifest =
        serde_json::from_slice(json_bytes).map_err(|_| InstallFailure::UnsupportedInstallation)?;
    if manifest.schema_version != 1
        || manifest.product_name != "QingToolbox"
        || manifest.distribution != "production"
        || manifest.backend != "rust"
        || manifest.framework != "tauri-2"
        || manifest.frontend != "vue-3"
        || manifest.build_profile != "release"
        || manifest.target != "x86_64-pc-windows-msvc"
        || manifest.source_dirty
        || manifest.executable != TAURI_EXECUTABLE_NAME
        || manifest.files.len() > MAX_MANIFEST_FILES
    {
        return Err(InstallFailure::UnsupportedInstallation);
    }
    let installed_version = registry_value(TAURI_MARKER_KEY, "InstalledVersion")?;
    let display_version = registry_value(uninstall_key, "DisplayVersion")?;
    if !is_running_version(&manifest.version)
        || installed_version != manifest.version
        || display_version != manifest.version
    {
        return Err(InstallFailure::UnsupportedInstallation);
    }

    let mut executable_entry = None;
    for file in manifest.files {
        if file.path != TAURI_EXECUTABLE_NAME {
            continue;
        }
        if executable_entry.is_some()
            || file.size > MAX_INSTALLER_BYTES
            || !is_sha256_hex(&file.sha256)
        {
            return Err(InstallFailure::UnsupportedInstallation);
        }
        executable_entry = Some(file);
    }
    let executable_entry = executable_entry.ok_or(InstallFailure::UnsupportedInstallation)?;
    let executable_metadata =
        fs::symlink_metadata(executable).map_err(|_| InstallFailure::UnsupportedInstallation)?;
    if !executable_metadata.file_type().is_file()
        || executable_metadata.file_type().is_symlink()
        || executable_metadata.len() != executable_entry.size
    {
        return Err(InstallFailure::UnsupportedInstallation);
    }
    let actual_hash = hash_file(executable, &AtomicBool::new(false))
        .map_err(|_| InstallFailure::UnsupportedInstallation)?;
    if actual_hash != executable_entry.sha256.to_ascii_uppercase() {
        return Err(InstallFailure::UnsupportedInstallation);
    }

    Ok(())
}

#[cfg(not(windows))]
pub fn launch_installer(_installer: &Path) -> Result<(), InstallFailure> {
    Err(InstallFailure::UnsupportedInstallation)
}

#[cfg(windows)]
pub fn launch_installer(installer: &Path) -> Result<(), InstallFailure> {
    use std::os::windows::process::CommandExt;

    if installer.extension().and_then(|value| value.to_str()) != Some("exe") {
        return Err(InstallFailure::InstallerLaunchFailed);
    }
    let host_pid = format!("/QINGHOSTPID={}", std::process::id());
    std::process::Command::new(installer)
        .args([
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/NOICONS",
            "/QINGRELAUNCH=1",
            host_pid.as_str(),
        ])
        .current_dir(
            installer
                .parent()
                .ok_or(InstallFailure::InstallerLaunchFailed)?,
        )
        .creation_flags(0x0800_0000)
        .spawn()
        .map(|_| ())
        .map_err(|_| InstallFailure::InstallerLaunchFailed)
}

#[cfg(windows)]
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProductionManifest {
    schema_version: u32,
    product_name: String,
    distribution: String,
    version: String,
    backend: String,
    framework: String,
    frontend: String,
    build_profile: String,
    target: String,
    source_dirty: bool,
    executable: String,
    files: Vec<ProductionManifestFile>,
}

#[cfg(windows)]
#[derive(Debug, Deserialize)]
struct ProductionManifestFile {
    path: String,
    size: u64,
    sha256: String,
}

#[cfg(windows)]
fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn is_running_version(version: &str) -> bool {
    version == env!("CARGO_PKG_VERSION") && parse_version(version).is_ok()
}

fn is_true_unc_path(value: &str) -> bool {
    let value = value.trim().trim_matches('"');
    let verbatim_prefix = "\\\\?\\";
    if let Some(rest) = value.strip_prefix(verbatim_prefix) {
        return rest
            .get(..4)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("UNC\\"));
    }
    value.starts_with("\\\\")
}

#[cfg(windows)]
fn canonical_local_path(value: &str) -> Result<PathBuf, InstallFailure> {
    let path = PathBuf::from(value.trim().trim_matches('"'));
    if path.as_os_str().is_empty() || is_true_unc_path(&path.to_string_lossy()) {
        return Err(InstallFailure::UnsupportedInstallation);
    }
    fs::canonicalize(path).map_err(|_| InstallFailure::UnsupportedInstallation)
}

#[cfg(windows)]
fn registered_command_path(value: &str) -> Option<PathBuf> {
    let value = value.trim();
    let candidate = if let Some(quoted) = value.strip_prefix('"') {
        quoted.split_once('"')?.0
    } else {
        value.split_whitespace().next()?
    };
    let candidate = candidate.strip_suffix(",0").unwrap_or(candidate);
    (!candidate.is_empty()).then(|| PathBuf::from(candidate))
}

#[cfg(windows)]
fn registry_string(key: &str, value: &str) -> Result<String, InstallFailure> {
    use std::{ffi::c_void, ptr};
    use windows_sys::Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{RegGetValueW, HKEY_CURRENT_USER, REG_VALUE_TYPE, RRF_RT_REG_SZ},
    };

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }
    unsafe {
        let key = wide(key);
        let value = wide(value);
        let mut value_type: REG_VALUE_TYPE = 0;
        let mut bytes = 0u32;
        if RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            &mut value_type,
            ptr::null_mut(),
            &mut bytes,
        ) != ERROR_SUCCESS
            || bytes == 0
            || bytes > 32 * 1024
            || bytes % 2 != 0
        {
            return Err(InstallFailure::UnsupportedInstallation);
        }
        let mut buffer = vec![0u16; (bytes as usize / 2).saturating_add(1)];
        let mut actual = bytes;
        if RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            &mut value_type,
            buffer.as_mut_ptr() as *mut c_void,
            &mut actual,
        ) != ERROR_SUCCESS
            || actual > bytes
        {
            return Err(InstallFailure::UnsupportedInstallation);
        }
        let units = (actual as usize / 2).min(buffer.len());
        let end = buffer[..units]
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(units);
        String::from_utf16(&buffer[..end]).map_err(|_| InstallFailure::UnsupportedInstallation)
    }
}

#[cfg(windows)]
fn download_asset_bytes(
    asset: &HostReleaseAsset,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, DownloadFailure> {
    let mut bytes = Vec::with_capacity(asset.size as usize);
    let mut sink = |chunk: &[u8], _received: u64| {
        bytes.extend_from_slice(chunk);
        Ok(())
    };
    let received = fetch_asset(&asset.url, asset.size, cancel, &mut sink)?;
    if received != asset.size || bytes.len() as u64 != asset.size {
        return Err(DownloadFailure::SizeMismatch);
    }
    Ok(bytes)
}

#[cfg(not(windows))]
fn download_asset_bytes(
    _asset: &HostReleaseAsset,
    _cancel: &AtomicBool,
) -> Result<Vec<u8>, DownloadFailure> {
    Err(DownloadFailure::SourceUnavailable)
}

#[cfg(windows)]
fn download_asset_file(
    asset: &HostReleaseAsset,
    path: &Path,
    cancel: &AtomicBool,
    progress: &mut impl FnMut(u64),
) -> Result<(), DownloadFailure> {
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|_| DownloadFailure::StorageUnavailable)?;
    let result = fetch_asset(&asset.url, asset.size, cancel, &mut |chunk, received| {
        output
            .write_all(chunk)
            .map_err(|_| DownloadFailure::StorageUnavailable)?;
        progress(received);
        Ok(())
    });
    if result.is_err() {
        remove_best_effort(path);
    }
    result.map(|_| ())
}

#[cfg(not(windows))]
fn download_asset_file(
    _asset: &HostReleaseAsset,
    _path: &Path,
    _cancel: &AtomicBool,
    _progress: &mut impl FnMut(u64),
) -> Result<(), DownloadFailure> {
    Err(DownloadFailure::SourceUnavailable)
}

#[cfg(windows)]
fn fetch_official_releases() -> Result<String, ()> {
    use std::{ffi::c_void, mem, ptr};
    use windows_sys::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
        WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetTimeouts, HTTP_STATUS_OK, INTERNET_DEFAULT_HTTPS_PORT,
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_STATUS_CODE,
    };

    struct Handle(*mut c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }
    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }
    unsafe {
        let agent = wide("QingToolbox");
        let session = Handle(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            ptr::null(),
            ptr::null(),
            0,
        ));
        if session.0.is_null() {
            return Err(());
        }
        if WinHttpSetTimeouts(session.0, 15_000, 15_000, 15_000, 15_000) == 0 {
            return Err(());
        }
        let host = wide("api.github.com");
        let connection = Handle(WinHttpConnect(
            session.0,
            host.as_ptr(),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        ));
        if connection.0.is_null() {
            return Err(());
        }
        let verb = wide("GET");
        let api_path = OFFICIAL_RELEASES_API
            .strip_prefix("https://api.github.com")
            .ok_or(())?;
        let path = wide(api_path);
        let request = Handle(WinHttpOpenRequest(
            connection.0,
            verb.as_ptr(),
            path.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if request.0.is_null() {
            return Err(());
        }
        let headers =
            wide("Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n");
        if WinHttpSendRequest(
            request.0,
            headers.as_ptr(),
            (headers.len() - 1) as u32,
            ptr::null(),
            0,
            0,
            0,
        ) == 0
            || WinHttpReceiveResponse(request.0, ptr::null_mut()) == 0
        {
            return Err(());
        }
        let mut status = 0u32;
        let mut status_len = mem::size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            ptr::null(),
            &mut status as *mut u32 as *mut c_void,
            &mut status_len,
            ptr::null_mut(),
        ) == 0
            || status != HTTP_STATUS_OK
        {
            return Err(());
        }
        let mut body = Vec::new();
        loop {
            let mut available = 0u32;
            if WinHttpQueryDataAvailable(request.0, &mut available) == 0 {
                return Err(());
            }
            if available == 0 {
                break;
            }
            if body.len().saturating_add(available as usize) > MAX_RELEASE_RESPONSE_BYTES {
                return Err(());
            }
            let start = body.len();
            body.resize(start + available as usize, 0);
            let mut read = 0u32;
            if WinHttpReadData(
                request.0,
                body[start..].as_mut_ptr() as *mut c_void,
                available,
                &mut read,
            ) == 0
            {
                return Err(());
            }
            if read == 0 {
                return Err(());
            }
            body.truncate(start + read as usize);
        }
        String::from_utf8(body).map_err(|_| ())
    }
}

#[cfg(windows)]
fn fetch_asset(
    initial_url: &str,
    expected_size: u64,
    cancel: &AtomicBool,
    sink: &mut impl FnMut(&[u8], u64) -> Result<(), DownloadFailure>,
) -> Result<u64, DownloadFailure> {
    fetch_http(initial_url, expected_size, true, Source::Release, cancel, sink)
}

/// Repository callers validate the immutable package URL before calling this.
/// Metadata has a size ceiling, packages require an exact byte count.
#[cfg(windows)]
pub(crate) fn fetch_repository(
    url: &str,
    size: u64,
    exact: bool,
    sink: &mut impl FnMut(&[u8], u64) -> Result<(), DownloadFailure>,
) -> Result<u64, DownloadFailure> {
    fetch_http(url, size, exact, Source::Modules, &AtomicBool::new(false), sink)
}

#[cfg(not(windows))]
pub(crate) fn fetch_repository(
    _url: &str,
    _size: u64,
    _exact: bool,
    _sink: &mut impl FnMut(&[u8], u64) -> Result<(), DownloadFailure>,
) -> Result<u64, DownloadFailure> {
    Err(DownloadFailure::SourceUnavailable)
}

#[cfg(windows)]
enum Source { Release, Modules, Companion }

#[cfg(windows)]
pub(crate) fn fetch_companion(
    url: &str, size: u64, exact: bool,
    sink: &mut impl FnMut(&[u8], u64) -> Result<(), DownloadFailure>,
) -> Result<u64, DownloadFailure> {
    fetch_http(url, size, exact, Source::Companion, &AtomicBool::new(false), sink)
}

#[cfg(windows)]
fn fetch_http(
    initial_url: &str,
    expected_size: u64,
    exact: bool,
    source: Source,
    cancel: &AtomicBool,
    sink: &mut impl FnMut(&[u8], u64) -> Result<(), DownloadFailure>,
) -> Result<u64, DownloadFailure> {
    use std::{ffi::c_void, mem, ptr};
    use windows_sys::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
        WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts, HTTP_STATUS_MOVED,
        HTTP_STATUS_OK, HTTP_STATUS_PERMANENT_REDIRECT, HTTP_STATUS_REDIRECT,
        HTTP_STATUS_REDIRECT_KEEP_VERB, HTTP_STATUS_REDIRECT_METHOD, INTERNET_DEFAULT_HTTPS_PORT,
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE,
        WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE,
    };

    struct Handle(*mut c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }
    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }
    fn query_header(handle: *mut c_void, info: u32) -> Result<Option<String>, DownloadFailure> {
        unsafe {
            let mut length = 0u32;
            let _ = WinHttpQueryHeaders(
                handle,
                info,
                ptr::null(),
                ptr::null_mut(),
                &mut length,
                ptr::null_mut(),
            );
            if length == 0 {
                return Ok(None);
            }
            let mut buffer = vec![0u16; (length as usize / 2).saturating_add(1)];
            let mut actual = (buffer.len() * 2) as u32;
            if WinHttpQueryHeaders(
                handle,
                info,
                ptr::null(),
                buffer.as_mut_ptr() as *mut c_void,
                &mut actual,
                ptr::null_mut(),
            ) == 0
            {
                return Err(DownloadFailure::SourceUnavailable);
            }
            let units = (actual as usize / 2).min(buffer.len());
            Ok(Some(
                String::from_utf16_lossy(&buffer[..units])
                    .trim_matches(|character: char| {
                        character == '\0' || character.is_ascii_whitespace()
                    })
                    .to_string(),
            ))
        }
    }
    fn parse_content_length(value: Option<String>) -> Result<Option<u64>, DownloadFailure> {
        value
            .map(|raw| {
                raw.parse::<u64>()
                    .map_err(|_| DownloadFailure::SourceInvalid)
            })
            .transpose()
    }

    let mut url = initial_url.to_string();
    for redirect in 0..=MAX_REDIRECTS {
        if cancel.load(AtomicOrdering::Relaxed) {
            return Err(DownloadFailure::Cancelled);
        }
        let (host_name, path) = match source {
            Source::Modules => parse_repository_url(&url)?,
            Source::Release => parse_allowed_download_url(&url)?,
            Source::Companion if redirect == 0 => crate::companion::parse_url(&url)?,
            Source::Companion => return Err(DownloadFailure::UntrustedRedirect),
        };
        unsafe {
            let agent = wide("QingToolbox");
            let session = Handle(WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                ptr::null(),
                ptr::null(),
                0,
            ));
            if session.0.is_null()
                || WinHttpSetTimeouts(session.0, 30_000, 30_000, 30_000, 30_000) == 0
            {
                return Err(DownloadFailure::SourceUnavailable);
            }
            let host = wide(&host_name);
            let connection = Handle(WinHttpConnect(
                session.0,
                host.as_ptr(),
                INTERNET_DEFAULT_HTTPS_PORT,
                0,
            ));
            if connection.0.is_null() {
                return Err(DownloadFailure::SourceUnavailable);
            }
            let verb = wide("GET");
            let request_path = wide(&path);
            let request = Handle(WinHttpOpenRequest(
                connection.0,
                verb.as_ptr(),
                request_path.as_ptr(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                WINHTTP_FLAG_SECURE,
            ));
            if request.0.is_null() {
                return Err(DownloadFailure::SourceUnavailable);
            }
            let disable_redirects = WINHTTP_DISABLE_REDIRECTS;
            if WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_DISABLE_FEATURE,
                &disable_redirects as *const u32 as *const c_void,
                mem::size_of::<u32>() as u32,
            ) == 0
            {
                return Err(DownloadFailure::SourceUnavailable);
            }
            let headers = wide(if matches!(source, Source::Modules) && host_name == "api.github.com" {
                "Accept: application/vnd.github.raw+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n"
            } else {
                "Accept: application/octet-stream\r\n"
            });
            if WinHttpSendRequest(
                request.0,
                headers.as_ptr(),
                (headers.len() - 1) as u32,
                ptr::null(),
                0,
                0,
                0,
            ) == 0
                || WinHttpReceiveResponse(request.0, ptr::null_mut()) == 0
            {
                return Err(DownloadFailure::SourceUnavailable);
            }
            let mut status = 0u32;
            let mut status_len = mem::size_of::<u32>() as u32;
            if WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                ptr::null(),
                &mut status as *mut u32 as *mut c_void,
                &mut status_len,
                ptr::null_mut(),
            ) == 0
            {
                return Err(DownloadFailure::SourceUnavailable);
            }
            if matches!(
                status,
                HTTP_STATUS_MOVED
                    | HTTP_STATUS_REDIRECT
                    | HTTP_STATUS_REDIRECT_METHOD
                    | HTTP_STATUS_REDIRECT_KEEP_VERB
                    | HTTP_STATUS_PERMANENT_REDIRECT
            ) {
                if redirect == MAX_REDIRECTS {
                    return Err(DownloadFailure::UntrustedRedirect);
                }
                let location = query_header(request.0, WINHTTP_QUERY_LOCATION)?
                    .ok_or(DownloadFailure::UntrustedRedirect)?;
                // Redirects are required to be absolute HTTPS URLs. This
                // avoids inheriting a path or host from an attacker-controlled
                // response and lets the next iteration revalidate the host.
                if !location.starts_with("https://") {
                    return Err(DownloadFailure::UntrustedRedirect);
                }
                url = location;
                continue;
            }
            if status != HTTP_STATUS_OK {
                return Err(DownloadFailure::SourceUnavailable);
            }
            let content_length =
                parse_content_length(query_header(request.0, WINHTTP_QUERY_CONTENT_LENGTH)?)?;
            if let Some(length) = content_length {
                if (exact && length != expected_size) || length > expected_size {
                    return Err(DownloadFailure::SizeMismatch);
                }
            }
            let mut total = 0u64;
            loop {
                if cancel.load(AtomicOrdering::Relaxed) {
                    return Err(DownloadFailure::Cancelled);
                }
                let mut available = 0u32;
                if WinHttpQueryDataAvailable(request.0, &mut available) == 0 {
                    return Err(DownloadFailure::SourceUnavailable);
                }
                if available == 0 {
                    break;
                }
                let next = total.saturating_add(available as u64);
                if next > expected_size {
                    return Err(DownloadFailure::SizeMismatch);
                }
                let mut buffer = vec![0u8; available as usize];
                let mut read = 0u32;
                if WinHttpReadData(
                    request.0,
                    buffer.as_mut_ptr() as *mut c_void,
                    available,
                    &mut read,
                ) == 0
                {
                    return Err(DownloadFailure::SourceUnavailable);
                }
                if read == 0 {
                    return Err(DownloadFailure::SourceUnavailable);
                }
                total = total.saturating_add(read as u64);
                sink(&buffer[..read as usize], total)?;
            }
            if exact && total != expected_size {
                return Err(DownloadFailure::SizeMismatch);
            }
            return Ok(total);
        }
    }
    Err(DownloadFailure::UntrustedRedirect)
}

// GitHub release redirects contain signed query strings. Accept them only on
// GitHub's asset hosts, never on arbitrary hosts or raw metadata URLs.
fn parse_repository_url(url: &str) -> Result<(String, String), DownloadFailure> {
    if url.len() > 16 * 1024 || url.contains(['#', '\\', '\0', '\r', '\n']) {
        return Err(DownloadFailure::UntrustedRedirect);
    }
    let rest = url
        .strip_prefix("https://")
        .ok_or(DownloadFailure::UntrustedRedirect)?;
    let slash = rest.find('/').ok_or(DownloadFailure::UntrustedRedirect)?;
    let host = &rest[..slash];
    let path = &rest[slash..];
    let allowed = match host {
        "raw.githubusercontent.com" => {
            let pinned = path
                .strip_prefix("/QingMo-A/QingToolbox/")
                .and_then(|rest| rest.split_once('/'))
                .is_some_and(|(commit, asset)| {
                    commit.len() == 40
                        && commit
                            .bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                        && asset.starts_with("modules/")
                        && asset.ends_with(".qmod")
                        && asset.split('/').all(|part| {
                            !part.is_empty()
                                && part != "."
                                && part != ".."
                                && part
                                    .bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
                        })
                });
            (path.starts_with("/QingMo-A/QingToolbox/modules/modules/") || pinned)
                && !path.contains('?')
        }
        "api.github.com" => {
            let pinned = path.split_once("?ref=").is_some_and(|(asset, commit)| {
                commit.len() == 40
                    && commit
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    && asset.starts_with("/repos/QingMo-A/QingToolbox/contents/modules/")
                    && asset.ends_with(".qmod")
                    && asset.split('/').skip(1).all(|part| {
                        !part.is_empty()
                            && part != "."
                            && part != ".."
                            && part
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
                    })
            });
            path.starts_with("/repos/QingMo-A/QingToolbox/contents/modules/")
                && (path.ends_with("?ref=modules") || pinned)
                && path.matches('?').count() == 1
        }
        "github.com" => {
            path.starts_with("/QingMo-A/QingToolbox/releases/download/") && !path.contains('?')
        }
        "objects.githubusercontent.com" | "release-assets.githubusercontent.com" => path != "/",
        _ => false,
    };
    if !allowed {
        return Err(DownloadFailure::UntrustedRedirect);
    }
    Ok((host.to_string(), path.to_string()))
}

#[cfg(not(windows))]
fn fetch_asset(
    _initial_url: &str,
    _expected_size: u64,
    _cancel: &AtomicBool,
    _sink: &mut impl FnMut(&[u8], u64) -> Result<(), DownloadFailure>,
) -> Result<u64, DownloadFailure> {
    Err(DownloadFailure::SourceUnavailable)
}

fn parse_allowed_download_url(url: &str) -> Result<(String, String), DownloadFailure> {
    const ALLOWED_HOSTS: [&str; 3] = [
        "github.com",
        "objects.githubusercontent.com",
        "release-assets.githubusercontent.com",
    ];
    if !url.starts_with("https://")
        || url.len() > MAX_ASSET_URL_CHARS
        || url.contains(['#', '\\'])
        || url
            .bytes()
            .any(|byte| byte.is_ascii_control() || byte == b' ')
    {
        return Err(DownloadFailure::UntrustedRedirect);
    }
    let rest = &url[8..];
    let slash = rest.find('/').ok_or(DownloadFailure::UntrustedRedirect)?;
    let host = &rest[..slash];
    if !ALLOWED_HOSTS
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
    {
        return Err(DownloadFailure::UntrustedRedirect);
    }
    let path = &rest[slash..];
    // GitHub signs CDN redirects with query parameters. Preserve those bytes;
    // never allow queries to broaden the original github.com Release URL.
    if path.split('?').next() == Some("/")
        || (host.eq_ignore_ascii_case("github.com")
            && (!path.starts_with("/QingMo-A/QingToolbox/releases/download/")
                || path.contains('?')))
    {
        return Err(DownloadFailure::UntrustedRedirect);
    }
    Ok((host.to_ascii_lowercase(), path.to_string()))
}

#[cfg(not(windows))]
fn fetch_official_releases() -> Result<String, ()> {
    Err(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn repository_network_policy_limits_hosts_and_accepts_signed_asset_redirects() {
        use super::parse_repository_url;
        assert!(parse_repository_url(
            "https://raw.githubusercontent.com/QingMo-A/QingToolbox/modules/modules/index.json"
        )
        .is_ok());
        assert!(parse_repository_url(
            "https://release-assets.githubusercontent.com/assets/test?sig=abc&expires=123"
        )
        .is_ok());
        let commit = "a".repeat(40);
        assert!(parse_repository_url(&format!("https://raw.githubusercontent.com/QingMo-A/QingToolbox/{commit}/modules/Launcher/packages/qing.launcher-0.3.1-tauri.qmod")).is_ok());
        assert!(parse_repository_url(&format!("https://api.github.com/repos/QingMo-A/QingToolbox/contents/modules/Launcher/packages/qing.launcher-0.3.1-tauri.qmod?ref={commit}")).is_ok());
        for bad in [format!("https://raw.githubusercontent.com/QingMo-A/QingToolbox/latest/modules/Launcher/packages/a.qmod"), format!("https://raw.githubusercontent.com/QingMo-A/QingToolbox/{commit}/modules/../a.qmod"), format!("https://api.github.com/repos/QingMo-A/QingToolbox/contents/modules/Launcher/packages/a.qmod?ref=abcd")] {
            assert!(parse_repository_url(&bad).is_err());
        }
        for url in [
            "http://github.com/test",
            "https://github.com.evil.test/file",
            "https://github.com/evil/project/file",
            "https://raw.githubusercontent.com/evil/repo/file",
            "https://raw.githubusercontent.com/QingMo-A/QingToolbox/modules/modules/index.json?x=1",
            "https://github.com:443/QingMo-A/QingToolbox/releases/download/x/y",
            "https://user@github.com/test",
        ] {
            assert!(parse_repository_url(url).is_err(), "{url}");
        }
    }
    use super::{
        cache_paths, download_official_release, is_running_version, is_true_unc_path,
        parse_releases, parse_sidecar, parse_version, select_best_release, summarize,
        update_handoff_token_from_args, update_handoff_token_matches, validate_release_for_handoff,
        verify_cached, DownloadFailure, HostUpdateSnapshot, HostUpdateState, InstallFailure,
        MAX_TEXT_CHARS, UPDATE_HANDOFF_ARGUMENT_PREFIX,
    };
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicBool, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };

    const RELEASES: &str = r##"[
      {"tag_name":"v0.2.10-alpha","draft":false,"published_at":"2026-08-30T00:00:00Z","body":"New *features*","assets":[
        {"id":10,"name":"QingToolbox-0.2.10-alpha-win-x64-tauri-setup.exe","browser_download_url":"https://github.com/QingMo-A/QingToolbox/releases/download/v0.2.10-alpha/QingToolbox-0.2.10-alpha-win-x64-tauri-setup.exe","size":1000},
        {"id":11,"name":"QingToolbox-0.2.10-alpha-win-x64-tauri-setup.exe.sha256","browser_download_url":"https://github.com/QingMo-A/QingToolbox/releases/download/v0.2.10-alpha/QingToolbox-0.2.10-alpha-win-x64-tauri-setup.exe.sha256","size":96}]},
      {"tag_name":"v0.3.0","draft":false,"published_at":"2026-08-30T00:00:00Z","body":"stable","assets":[]},
      {"tag_name":"v0.2.11-beta","draft":false,"published_at":"2026-08-30T00:00:00Z","body":"beta","assets":[]}
    ]"##;

    #[test]
    fn semver_parsing_and_channel_order_are_strict() {
        assert!(parse_version("0.2.10-alpha.1").is_ok());
        assert!(parse_version("0.2.01").is_err());
        assert!(parse_version("0.2.10-alpha.01").is_err());
        assert!(parse_version("0.2").is_err());
        let alpha = parse_version("0.2.10-alpha").expect("alpha");
        let stable = parse_version("0.2.10").expect("stable");
        assert!(stable > alpha);
    }

    #[test]
    fn installed_identity_requires_the_running_compile_time_version() {
        assert!(is_running_version(env!("CARGO_PKG_VERSION")));
        assert!(!is_running_version("999.999.999"));
    }

    #[cfg(windows)]
    #[test]
    fn registered_shutdown_survives_version_drift_and_dirty_payload_without_allowing_install() {
        use super::{verify_production_payload, verify_registered_tauri_installation};
        let fixture = InstalledFixture::new();
        let identity = verify_registered_tauri_installation(&fixture.executable(), |key, name| {
            fixture.registry(key, name)
        })
        .expect("registered host");
        assert!(
            verify_production_payload(&identity, |key, name| fixture.registry(key, name)).is_ok()
        );

        for field in ["InstalledVersion", "DisplayVersion"] {
            let read = |key: &str, name: &str| {
                if name == field {
                    Ok("0.3.2-alpha".into())
                } else {
                    fixture.registry(key, name)
                }
            };
            let identity = verify_registered_tauri_installation(&fixture.executable(), read)
                .expect("metadata drift must not prevent shutdown");
            assert_eq!(
                verify_production_payload(&identity, read),
                Err(InstallFailure::UnsupportedInstallation)
            );
        }
        fixture.write_manifest(true);
        let identity = verify_registered_tauri_installation(&fixture.executable(), |key, name| {
            fixture.registry(key, name)
        })
        .expect("dirty payload must not prevent shutdown");
        assert_eq!(
            verify_production_payload(&identity, |key, name| fixture.registry(key, name)),
            Err(InstallFailure::UnsupportedInstallation)
        );
        fixture.write_manifest(false);
        fs::write(fixture.executable(), b"tampered").unwrap();
        assert_eq!(
            verify_production_payload(&identity, |key, name| fixture.registry(key, name)),
            Err(InstallFailure::UnsupportedInstallation)
        );
    }

    #[cfg(windows)]
    #[test]
    fn shutdown_rejects_unregistered_wrong_identity_or_other_installation_paths() {
        use super::verify_registered_tauri_installation;
        let fixture = InstalledFixture::new();
        assert!(
            verify_registered_tauri_installation(&fixture.executable(), |_, _| Err(
                InstallFailure::UnsupportedInstallation
            ))
            .is_err()
        );
        for (field, wrong) in [
            ("AppId", "unknown"),
            ("Backend", "wpf"),
            ("InstallKind", "portable"),
            ("InstallerContractVersion", "2"),
            ("DisplayName", "Other App"),
            ("InstallLocation", r"\\server\share"),
        ] {
            assert!(
                verify_registered_tauri_installation(&fixture.executable(), |key, name| {
                    if name == field {
                        Ok(wrong.into())
                    } else {
                        fixture.registry(key, name)
                    }
                })
                .is_err(),
                "{field}"
            );
        }
        let other = InstalledFixture::new();
        for field in ["InstallLocation", "DisplayIcon", "UninstallString"] {
            assert!(
                verify_registered_tauri_installation(&fixture.executable(), |key, name| {
                    if name == field {
                        other.registry(key, name)
                    } else {
                        fixture.registry(key, name)
                    }
                })
                .is_err(),
                "{field}"
            );
        }
        assert!(
            verify_registered_tauri_installation(&other.executable(), |key, name| fixture
                .registry(key, name))
            .is_err()
        );
    }

    #[cfg(windows)]
    #[test]
    fn production_manifest_accepts_powershell_utf8_bom_but_rejects_invalid_json() {
        use super::{verify_production_payload, verify_registered_tauri_installation};
        let fixture = InstalledFixture::new();
        let identity = verify_registered_tauri_installation(&fixture.executable(), |key, name| {
            fixture.registry(key, name)
        })
        .unwrap();
        let path = fixture.root.join(super::TAURI_MANIFEST_NAME);
        let mut encoded = b"\xef\xbb\xbf".to_vec();
        encoded.extend(fs::read(&path).unwrap());
        fs::write(&path, encoded).unwrap();
        assert!(
            verify_production_payload(&identity, |key, name| fixture.registry(key, name)).is_ok()
        );
        fs::write(&path, b"\xef\xbb\xbfnot JSON").unwrap();
        assert_eq!(
            verify_production_payload(&identity, |key, name| fixture.registry(key, name)),
            Err(InstallFailure::UnsupportedInstallation)
        );
    }

    #[cfg(windows)]
    struct InstalledFixture {
        root: PathBuf,
    }

    #[cfg(windows)]
    impl InstalledFixture {
        fn new() -> Self {
            let fixture = Self {
                root: unique_test_directory(),
            };
            fs::create_dir_all(&fixture.root).unwrap();
            fs::write(fixture.executable(), b"host fixture").unwrap();
            fs::write(fixture.root.join("unins000.exe"), b"uninstaller fixture").unwrap();
            fixture.write_manifest(false);
            fixture
        }
        fn executable(&self) -> PathBuf {
            self.root.join(super::TAURI_EXECUTABLE_NAME)
        }
        fn write_manifest(&self, dirty: bool) {
            let hash = super::hash_file(&self.executable(), &AtomicBool::new(false)).unwrap();
            let manifest = serde_json::json!({
                "schemaVersion": 1, "productName": "QingToolbox", "distribution": "production",
                "version": env!("CARGO_PKG_VERSION"), "backend": "rust", "framework": "tauri-2",
                "frontend": "vue-3", "buildProfile": "release", "target": "x86_64-pc-windows-msvc",
                "sourceDirty": dirty, "executable": super::TAURI_EXECUTABLE_NAME,
                "files": [{ "path": super::TAURI_EXECUTABLE_NAME,
                    "size": fs::metadata(self.executable()).unwrap().len(), "sha256": hash }]
            });
            fs::write(
                self.root.join(super::TAURI_MANIFEST_NAME),
                serde_json::to_vec(&manifest).unwrap(),
            )
            .unwrap();
        }
        fn registry(&self, key: &str, name: &str) -> Result<String, InstallFailure> {
            use super::*;
            let value = match (key, name) {
                (TAURI_MARKER_KEY, "AppId") => PRODUCT_INSTALLER_APP_ID,
                (TAURI_MARKER_KEY | PRODUCT_UNINSTALL_KEY, "InstallLocation") => {
                    return Ok(self.root.to_string_lossy().into_owned())
                }
                (TAURI_MARKER_KEY, "InstallKind") => TAURI_MARKER_INSTALL_KIND,
                (TAURI_MARKER_KEY, "InstallerContractVersion") => TAURI_MARKER_CONTRACT_VERSION,
                (TAURI_MARKER_KEY, "Distribution") => "production",
                (TAURI_MARKER_KEY, "Backend") => "rust",
                (TAURI_MARKER_KEY, "Framework") => "tauri-2",
                (TAURI_MARKER_KEY, "Frontend") => "vue-3",
                (TAURI_MARKER_KEY, "BuildProfile") => "release",
                (TAURI_MARKER_KEY, "ExecutableName") => TAURI_EXECUTABLE_NAME,
                (TAURI_MARKER_KEY, "ManifestFileName") => TAURI_MANIFEST_NAME,
                (PRODUCT_UNINSTALL_KEY, "DisplayName") => "QingToolbox",
                (PRODUCT_UNINSTALL_KEY, "DisplayIcon") => {
                    return Ok(format!("\"{}\"", self.executable().display()))
                }
                (PRODUCT_UNINSTALL_KEY, "UninstallString") => {
                    return Ok(format!("\"{}\"", self.root.join("unins000.exe").display()))
                }
                (TAURI_MARKER_KEY, "InstalledVersion")
                | (PRODUCT_UNINSTALL_KEY, "DisplayVersion") => env!("CARGO_PKG_VERSION"),
                _ => return Err(InstallFailure::UnsupportedInstallation),
            };
            Ok(value.into())
        }
    }

    #[cfg(windows)]
    impl Drop for InstalledFixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn host_download_accepts_official_signed_cdn_redirects_but_no_untrusted_urls() {
        use super::parse_allowed_download_url;
        for host in [
            "objects.githubusercontent.com",
            "release-assets.githubusercontent.com",
        ] {
            let path = "/github-production-release-asset/file?sig=abc%2Bdef&se=2026&jwt=token";
            assert_eq!(
                parse_allowed_download_url(&format!("https://{host}{path}")).unwrap(),
                (host.to_string(), path.to_string())
            );
        }
        assert!(parse_allowed_download_url(
            "https://github.com/QingMo-A/QingToolbox/releases/download/v0.3.3-alpha/setup.exe"
        )
        .is_ok());
        for url in [
            "http://release-assets.githubusercontent.com/file?sig=abc",
            "https://release-assets.githubusercontent.com.evil.test/file?sig=abc",
            "https://user@release-assets.githubusercontent.com/file?sig=abc",
            "https://release-assets.githubusercontent.com:443/file",
            "https://release-assets.githubusercontent.com/?sig=abc",
            "https://release-assets.githubusercontent.com/file#fragment",
            "https://release-assets.githubusercontent.com/file\r\nHeader:evil",
            "https://github.com/QingMo-A/QingToolbox/releases/download/v0.3.3-alpha/setup.exe?redirect=evil",
            "https://github.com/other/repository/file",
        ] {
            assert_eq!(parse_allowed_download_url(url), Err(DownloadFailure::UntrustedRedirect), "{url}");
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "Downloads and verifies the official installer over the real network; never executes it"]
    fn live_official_installer_download_smoke() {
        let body = super::fetch_official_releases().expect("official Release metadata");
        let records = parse_releases(&body).expect("Release records");
        let release = select_best_release(&records, &parse_version("0.3.2-alpha").unwrap())
            .expect("new official installer");
        let root = unique_test_directory();
        let cancel = AtomicBool::new(false);
        let outcome = download_official_release(&release, &root, &cancel, |_| {}, || {});
        let verified = outcome.as_ref().is_ok_and(|installer| {
            let (_, _, checksum, _) = cache_paths(&release, &root).unwrap();
            verify_cached(&release, installer, &checksum, &cancel) == Ok(true)
        });
        let _ = fs::remove_dir_all(&root);
        outcome.expect("official installer download including signed redirect");
        assert!(
            verified,
            "downloaded installer must match its SHA-256 sidecar"
        );
        println!(
            "Verified official installer {} ({} bytes).",
            release.version, release.installer.size
        );
    }

    #[test]
    fn local_verbatim_windows_paths_are_not_rejected_as_unc() {
        assert!(is_true_unc_path(r"\\server\share\QingToolbox.exe"));
        assert!(is_true_unc_path(r"\\?\UNC\server\share\QingToolbox.exe"));
        assert!(is_true_unc_path(r"\\?\unc\server\share\QingToolbox.exe"));
        assert!(!is_true_unc_path(
            r"\\?\C:\Program Files\QingToolbox\QingToolbox.exe"
        ));
        assert!(!is_true_unc_path(
            r"C:\Program Files\QingToolbox\QingToolbox.exe"
        ));
    }

    #[test]
    fn release_selection_requires_exact_verified_assets_and_prefers_highest_allowed_version() {
        let records = parse_releases(RELEASES).expect("release payload");
        let current = parse_version("0.2.9-alpha").expect("current");
        let selected = select_best_release(&records, &current).expect("candidate");
        assert_eq!(selected.version, "0.2.10-alpha");
        assert!(selected.summary.contains("New features"));
    }

    #[test]
    fn release_summary_preserves_short_text_and_normalizes_markdown_whitespace() {
        assert_eq!(summarize(None), "");
        assert_eq!(summarize(Some("")), "");
        assert_eq!(summarize(Some(" \r\n\t ")), "");
        assert_eq!(
            summarize(Some("# 更新说明\r\n\n **中文** `emoji🙂`\t功能  ")),
            "更新说明 中文 emoji🙂 功能"
        );
    }

    #[test]
    fn release_summary_truncates_unicode_by_characters_including_ellipsis() {
        for alphabet in ["a", "中", "🙂", "é", "日本語", "Q青é🙂e\u{301}"] {
            for length in [
                0,
                1,
                MAX_TEXT_CHARS - 1,
                MAX_TEXT_CHARS,
                MAX_TEXT_CHARS + 1,
                1024,
            ] {
                let body = alphabet.chars().cycle().take(length).collect::<String>();
                let summary = summarize(Some(&body));
                let expected = if length > MAX_TEXT_CHARS {
                    let mut prefix = body.chars().take(MAX_TEXT_CHARS - 1).collect::<String>();
                    prefix.push('…');
                    prefix
                } else {
                    body
                };
                assert_eq!(summary, expected, "alphabet={alphabet:?}, length={length}");
                assert!(summary.chars().count() <= MAX_TEXT_CHARS);
            }
        }
    }

    #[test]
    fn actual_034_release_notes_are_safe_for_an_older_hosts_update_check() {
        // This published Chinese body crashed 0.3.3 on startup at a byte
        // truncation boundary. Exercise parsing, selection and the UI snapshot
        // together, without network access or changing installed settings.
        let body = include_str!("../../../docs/releases/0.3.4-alpha.md");
        let json = serde_json::json!([{
            "tag_name": "v0.3.4-alpha",
            "draft": false,
            "prerelease": true,
            "published_at": "2026-10-04T16:26:35Z",
            "body": body,
            "assets": [
                {
                    "id": 610177292,
                    "name": "QingToolbox-0.3.4-alpha-win-x64-tauri-setup.exe",
                    "browser_download_url": "https://github.com/QingMo-A/QingToolbox/releases/download/v0.3.4-alpha/QingToolbox-0.3.4-alpha-win-x64-tauri-setup.exe",
                    "size": 3782032
                },
                {
                    "id": 610177290,
                    "name": "QingToolbox-0.3.4-alpha-win-x64-tauri-setup.exe.sha256",
                    "browser_download_url": "https://github.com/QingMo-A/QingToolbox/releases/download/v0.3.4-alpha/QingToolbox-0.3.4-alpha-win-x64-tauri-setup.exe.sha256",
                    "size": 115
                }
            ]
        }]).to_string();
        let records = parse_releases(&json).expect("actual release payload");
        let current = parse_version("0.3.3-alpha").expect("previous installed host");
        let release = select_best_release(&records, &current).expect("update candidate");
        assert_eq!(release.version, "0.3.4-alpha");
        assert_eq!(release.summary.chars().count(), MAX_TEXT_CHARS);
        assert!(release.summary.ends_with('…'));

        let mut state = HostUpdateState::new("0.3.3-alpha", "initial");
        let generation = state.begin_check("check");
        let checked = state.finish_check(generation, "0.3.3-alpha", "checked", Ok(Some(release)));
        assert_eq!(checked.state, "UpdateAvailable");
        assert_eq!(checked.latest_version, "0.3.4-alpha");
        assert!(checked.show_banner);
        assert!(checked.can_download);
        assert_eq!(checked.summary.chars().count(), MAX_TEXT_CHARS);
        let serialized = serde_json::to_string(&checked).expect("valid UTF-8 snapshot");
        let decoded: HostUpdateSnapshot = serde_json::from_str(&serialized).unwrap();
        assert_eq!(decoded.summary, checked.summary);
    }

    #[test]
    fn legacy_wpf_asset_name_is_not_an_update_candidate() {
        let legacy = RELEASES.replace("-tauri-setup", "-setup");
        let records = parse_releases(&legacy).expect("release payload");
        assert!(select_best_release(&records, &parse_version("0.2.9-alpha").unwrap()).is_none());
    }

    #[test]
    fn host_update_state_ignores_stale_results() {
        let mut state = HostUpdateState::new("0.2.9-alpha", "initial");
        let first = state.begin_check("first");
        let second = state.begin_check("second");
        let stale = state.finish_check(first, "0.2.9-alpha", "stale", Ok(None));
        assert_eq!(stale.state, "Checking");
        let current = state.finish_check(second, "0.2.9-alpha", "done", Ok(None));
        assert_eq!(current.state, "UpToDate");
        assert_eq!(current.last_checked, "done");
        assert!(state.release().is_none());
    }

    #[test]
    fn unavailable_snapshot_is_bounded_and_uses_real_version() {
        let snapshot = HostUpdateSnapshot::unavailable("0.1.0", "2026-08-30T00:00:00Z");
        assert_eq!(snapshot.current_version, "0.1.0");
        assert_eq!(snapshot.state, "DisabledByEnvironment");
        assert!(!snapshot.can_check);
        assert!(!snapshot.show_banner);
        assert!(snapshot.latest_version.is_empty());
    }

    #[test]
    fn enabled_snapshot_allows_the_first_release_check() {
        let snapshot = HostUpdateState::new("0.3.2-alpha", "initial").snapshot();
        assert_eq!(snapshot.state, "NotChecked");
        assert_eq!(snapshot.download_state, "NotDownloaded");
        assert!(snapshot.can_check);
        assert!(!snapshot.can_download);
        assert!(!snapshot.can_install);
    }

    #[test]
    fn update_handoff_requires_one_exact_random_token_argument() {
        let token = "0123456789abcdef".repeat(4);
        let args = vec![
            "QingToolbox.exe".to_string(),
            format!("{UPDATE_HANDOFF_ARGUMENT_PREFIX}{token}"),
        ];
        assert_eq!(update_handoff_token_from_args(&args), Some(token.as_str()));
        assert!(update_handoff_token_matches(&token, &token));

        let wrong = format!("{}0", &token[..63]);
        assert!(!update_handoff_token_matches(&token, &wrong));
        assert!(update_handoff_token_from_args(&[
            format!("{UPDATE_HANDOFF_ARGUMENT_PREFIX}{token}"),
            format!("{UPDATE_HANDOFF_ARGUMENT_PREFIX}{token}"),
        ])
        .is_none());
        assert!(update_handoff_token_from_args(&[
            "QingToolbox.exe".to_string(),
            format!("{UPDATE_HANDOFF_ARGUMENT_PREFIX}../invalid"),
        ])
        .is_none());
    }

    #[test]
    fn checksum_sidecar_requires_exact_installer_name_and_sha256() {
        let name = "QingToolbox-0.2.10-alpha-win-x64-tauri-setup.exe";
        let hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(
            parse_sidecar(format!("{hash}  {name}\r\n").as_bytes(), name).unwrap(),
            hash.to_ascii_uppercase()
        );
        assert!(parse_sidecar(format!("{hash} {name}").as_bytes(), name).is_err());
        assert!(parse_sidecar(format!("{hash}  ..\\{name}").as_bytes(), name).is_err());
        assert!(parse_sidecar(format!("{}  {name}", &hash[..63]).as_bytes(), name).is_err());
    }

    #[test]
    fn download_state_exposes_progress_without_paths() {
        let mut state = HostUpdateState::new("0.2.9-alpha", "initial");
        let generation = state.begin_check("check");
        let records = parse_releases(RELEASES).expect("release payload");
        let release =
            select_best_release(&records, &parse_version("0.2.9-alpha").unwrap()).unwrap();
        let checked = state.finish_check(generation, "0.2.9-alpha", "checked", Ok(Some(release)));
        assert!(checked.show_banner);
        assert!(checked.can_download);
        let (download_generation, _) = state.begin_download().expect("download candidate");
        let snapshot = state.snapshot();
        assert_eq!(snapshot.download_state, "Downloading");
        assert!(snapshot.can_cancel_download);
        assert!(snapshot.expected_bytes > 0);
        state.report_download_progress(download_generation, snapshot.expected_bytes / 2);
        assert_eq!(state.snapshot().bytes_received, snapshot.expected_bytes / 2);
        let finished = state.finish_download(download_generation, Ok(()), false);
        assert_eq!(finished.download_state, "ReadyToInstall");
        assert!(!finished.can_install);
        assert!(!finished.summary.contains("http"));
    }

    #[test]
    fn install_state_is_single_use_and_rejects_a_failed_handoff_for_retry() {
        let mut state = HostUpdateState::new("0.2.9-alpha", "initial");
        let check_generation = state.begin_check("check");
        let records = parse_releases(RELEASES).expect("release payload");
        let release =
            select_best_release(&records, &parse_version("0.2.9-alpha").unwrap()).unwrap();
        state.finish_check(
            check_generation,
            "0.2.9-alpha",
            "checked",
            Ok(Some(release)),
        );
        let (download_generation, _) = state.begin_download().expect("download candidate");
        state.finish_download(download_generation, Ok(()), true);
        let (install_generation, _) = state.begin_install().expect("install candidate");
        assert!(state.begin_install().is_none());
        let snapshot = state.finish_install(install_generation, Err(InstallFailure::CacheInvalid));
        assert_eq!(snapshot.state, "UpdateAvailable");
        assert_eq!(snapshot.download_state, "Failed");
        assert!(snapshot.can_download);
        assert!(!snapshot.can_install);
    }

    #[test]
    fn corrupt_cache_sidecar_is_a_miss_and_cancel_cleans_partial_files() {
        let records = parse_releases(RELEASES).expect("release payload");
        let release =
            select_best_release(&records, &parse_version("0.2.9-alpha").unwrap()).unwrap();
        assert!(validate_release_for_handoff(&release).is_ok());
        let root = unique_test_directory();
        let (directory, installer, checksum, installer_part) =
            cache_paths(&release, &root).expect("cache paths");
        fs::create_dir_all(&directory).expect("cache directory");
        fs::write(&installer, vec![b'x'; 1000]).expect("installer");
        fs::write(&checksum, vec![b'!'; 96]).expect("corrupt sidecar");
        let cancel = AtomicBool::new(false);
        assert_eq!(
            verify_cached(&release, &installer, &checksum, &cancel),
            Ok(false)
        );

        let checksum_part = directory.join(format!("{}.part", release.checksum.name));
        fs::write(&installer_part, b"partial installer").expect("installer part");
        fs::write(&checksum_part, b"partial checksum").expect("checksum part");
        let cancelled = AtomicBool::new(true);
        let result = download_official_release(&release, &root, &cancelled, |_| {}, || {});
        assert_eq!(result, Err(DownloadFailure::Cancelled));
        assert!(!installer.exists());
        assert!(!checksum.exists());
        assert!(!installer_part.exists());
        assert!(!checksum_part.exists());
        let _ = fs::remove_dir_all(root);
        assert!(cancelled.load(Ordering::Relaxed));
    }

    fn unique_test_directory() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!("qingtoolbox-host-update-{nonce}"))
    }
}
