//! QDC1 provides bounded, typed requests over an authenticated device connection.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const MARKER: &[u8; 4] = b"QDC1";
pub const PROLOGUE: &[u8] = b"QingToolbox device commands v1";
pub const APK_INSTALL: &str = "android.apk.install";
pub const APK_CHUNK: usize = 32 * 1024;
const MAX_APK_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApkRequest<'a> {
    version: u8,
    method: &'static str,
    apk_name: &'a str,
    pub apk_size: u64,
}

impl<'a> ApkRequest<'a> {
    pub fn new(apk_name: &'a str, apk_size: u64) -> Result<Self, String> {
        if apk_name.len() > 240
            || !apk_name.to_ascii_lowercase().ends_with(".apk")
            || apk_name.chars().any(|c| {
                c.is_control() || matches!(c, '/' | '\\' | '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
        {
            return Err("请选择名称有效的 APK 文件。".into());
        }
        if !(1..=MAX_APK_BYTES).contains(&apk_size) {
            return Err("APK 必须非空且不超过 256 MiB。".into());
        }
        Ok(Self { version: 1, method: APK_INSTALL, apk_name, apk_size })
    }
}

pub fn cli_schema() -> Value {
    json!({
        "version": 1,
        "executable": "qing-device.exe",
        "output": { "stdout": "single_json", "exitCodeSuccess": 0, "exitCodeFailure": 1 },
        "deviceListing": ["list"],
        "invocation": ["<paired-id>", "<method>", "<optional-argument>"],
        "relationshipRequired": "intimate",
        "remoteCommandsOptIn": true,
        "methods": {
            "device.logs.tail": {"platforms":["android"],"effect":"read","requiresPerDeviceOptIn":true,"argument":{"name":"lines","type":"integer","minimum":1,"maximum":256,"default":30}},
            "device.logs.export": {"platforms":["android"],"effect":"read","requiresPerDeviceOptIn":true,"maxEntries":256},
            "device.service.health": {"platforms":["android"],"effect":"read","requiresPerDeviceOptIn":true},
            "device.discovery.refresh": {"platforms":["android"],"effect":"refresh","requiresPerDeviceOptIn":true},
            "device.capabilities.get": {"platforms":["windows","android"],"effect":"read"},
            "device.info.get": {"platforms":["windows","android"],"effect":"read"},
            "device.battery.get": {"platforms":["windows","android"],"effect":"read"},
            "android.apps.list": {"platforms":["android"],"effect":"read","argument":{"name":"offset","type":"integer","minimum":0,"maximum":4096,"required":false}},
            "android.app.open": {"platforms":["android"],"effect":"open_app","argument":{"name":"packageName","type":"string","required":true},"phoneConfirmation":true},
            "android.adb.setup.request": {"platforms":["android"],"effect":"post_setup_notification","relationshipRequired":"paired","requiresPerDeviceOptIn":true,"changesDebuggingSettings":false},
            (APK_INSTALL): {
                "platforms":["android"],"effect":"install_app",
                "argument":{"name":"localApkPath","type":"string","required":true,"format":"local-apk-path"},
                "maxBytes":MAX_APK_BYTES,"phoneConfirmation":true,"androidSystemConfirmation":true,
                "result":{"installed":"boolean","packageName":"string?"},
                "retryOnMissingResult":false
            }
        }
    })
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
pub enum Method {
    #[serde(rename = "device.logs.tail")]
    LogsTail,
    #[serde(rename = "device.logs.export")]
    LogsExport,
    #[serde(rename = "device.service.health")]
    Health,
    #[serde(rename = "device.discovery.refresh")]
    Refresh,
    #[serde(rename = "device.capabilities.get")]
    Capabilities,
    #[serde(rename = "device.info.get")]
    Info,
    #[serde(rename = "device.battery.get")]
    Battery,
    #[serde(rename = "android.apps.list")]
    Apps,
    #[serde(rename = "android.app.open")]
    OpenApp,
    #[serde(rename = "android.adb.setup.request")]
    AdbSetup,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u8,
    pub method: Method,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u16>,
    #[serde(
        rename = "packageName",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub package_name: Option<String>,
}

impl Request {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != 1 {
            return Err("unsupported_version");
        }
        if self
            .offset
            .is_some_and(|offset| match self.method {
                Method::Apps => offset > 4096,
                Method::LogsTail => !(1..=256).contains(&offset),
                _ => true,
            })
        {
            return Err("invalid_parameters");
        }
        match (&self.method, &self.package_name) {
            (Method::OpenApp, Some(name)) if valid_package_name(name) => (),
            (Method::OpenApp, _) | (_, Some(_)) => return Err("invalid_parameters"),
            _ => (),
        }
        Ok(())
    }
}

fn valid_package_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name.split('.').all(|part| {
            part.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub version: u8,
    pub result: Option<Value>,
    pub error: Option<String>,
}

impl Response {
    pub fn ok(result: Value) -> Self {
        Self {
            version: 1,
            result: Some(result),
            error: None,
        }
    }

    pub fn error(code: &str) -> Self {
        Self {
            version: 1,
            result: None,
            error: Some(code.into()),
        }
    }

    pub fn validate(self) -> Result<Self, String> {
        if self.version != 1
            || self.result.is_some() == self.error.is_some()
            || self
                .result
                .as_ref()
                .is_some_and(|result| !result.is_object())
            || self.error.as_ref().is_some_and(|error| {
                error.is_empty()
                    || error.len() > 48
                    || !error.bytes().all(|c| c.is_ascii_lowercase() || c == b'_')
            })
        {
            return Err("无效的设备指令响应。".into());
        }
        Ok(self)
    }
}

pub fn consent_path(profile: &Path) -> PathBuf {
    profile.join("Devices").join("allow-device-commands")
}

pub fn enabled(path: &Path) -> bool {
    use std::io::Read;
    let mut value = Vec::with_capacity(2);
    std::fs::File::open(path)
        .and_then(|file| file.take(2).read_to_end(&mut value))
        .is_ok()
        && value == b"1"
}

pub fn set_enabled(path: &Path, value: bool) -> Result<(), String> {
    std::fs::write(path, if value { b"1" } else { b"0" })
        .map_err(|error| format!("无法保存设备指令权限：{error}"))
}

pub fn respond(data: &[u8], name: &str) -> Response {
    let Ok(request) = serde_json::from_slice::<Request>(data) else {
        return Response::error("invalid_request");
    };
    if let Err(code) = request.validate() {
        return Response::error(code);
    }
    match request.method {
        Method::Capabilities => Response::ok(
            json!({"platform":"windows","methods":[Method::Capabilities, Method::Info, Method::Battery]}),
        ),
        Method::Info => Response::ok(
            json!({"platform":"windows","name":name,"arch":std::env::consts::ARCH,"toolboxVersion":env!("CARGO_PKG_VERSION")}),
        ),
        Method::Battery => battery(),
        _ => Response::error("unsupported_method"),
    }
}

#[cfg(windows)]
fn battery() -> Response {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut status) } == 0 || status.BatteryFlag == 255 {
        return Response::error("unavailable");
    }
    let present = status.BatteryFlag & 128 == 0;
    Response::ok(json!({
        "present": present,
        "percent": (present && status.BatteryLifePercent <= 100).then_some(status.BatteryLifePercent),
        "charging": present && status.BatteryFlag & 8 != 0,
    }))
}

#[cfg(not(windows))]
fn battery() -> Response {
    Response::error("unavailable")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_requests_are_bounded() {
        for (method, count, valid) in [
            (Method::LogsTail, 0, false), (Method::LogsTail, 256, true),
            (Method::LogsTail, 257, false), (Method::LogsExport, 1, false),
            (Method::Refresh, 1, false), (Method::Health, 1, false),
        ] {
            let req = Request { version: 1, method, offset: Some(count), package_name: None };
            assert_eq!(req.validate().is_ok(), valid);
        }
    }

    #[test]
    fn apk_request_is_bounded_and_contains_no_local_path() {
        assert_eq!(cli_schema()["methods"][APK_INSTALL]["maxBytes"], MAX_APK_BYTES);
        let request = ApkRequest::new("工具箱.apk", 123).unwrap();
        assert_eq!(serde_json::to_value(request).unwrap(),
            json!({"version":1,"method":"android.apk.install","apkName":"工具箱.apk","apkSize":123}));
        for name in ["../app.apk", "C:\\file.apk", "app.zip", "fake\u{202e}.apk"] {
            assert!(ApkRequest::new(name, 123).is_err());
        }
        assert!(ApkRequest::new("app.apk", 0).is_err());
        assert!(ApkRequest::new("app.apk", MAX_APK_BYTES + 1).is_err());
    }

    #[test]
    fn command_parameters_cannot_smuggle_shell_syntax_or_extra_fields() {
        for payload in [
            r#"{"version":1,"method":"android.app.open","packageName":"com.example; id"}"#,
            r#"{"version":1,"method":"device.info.get","offset":1}"#,
            r#"{"version":1,"method":"device.info.get","command":"id"}"#,
            r#"{"version":1,"method":"android.adb.setup.request","packageName":"com.android.settings"}"#,
            r#"{"version":1,"method":"shell"}"#,
        ] {
            assert!(serde_json::from_str::<Request>(payload)
                .map_or(true, |request| request.validate().is_err()));
        }
        let request = serde_json::from_str::<Request>(
            r#"{"version":1,"method":"android.app.open","packageName":"com.android.settings"}"#,
        )
        .unwrap();
        assert!(request.validate().is_ok());
    }
}
