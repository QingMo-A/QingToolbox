//! Local-only adapter to the official Android SDK platform-tools.
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, Read, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const MAX_OUTPUT: u64 = 128 * 1024;
type Result<T> = std::result::Result<T, (&'static str, &'static str)>;

pub fn schema() -> Value {
    json!({
        "transport":"local_official_adb",
        "authorization":"android_wireless_debugging",
        "deviceSelector":["transportId", "serial"],
        "commands":{
            "discover":{"argv":["adb","discover"],"effect":"read"},
            "list":{"argv":["adb","list"],"effect":"read"},
            "pair":{"argv":["adb","pair","<pairing-ip:port>","[wireless-debugging-ip:port]"],"stdin":"six_digit_android_pairing_code","effect":"authorize_debugging"},
            "connect":{"argv":["adb","connect","<wireless-debugging-ip:port>"],"effect":"connect"},
            "info":{"argv":["adb","info","<transport-id>","<serial>"],"effect":"read"},
            "install":{"argv":["adb","install","<transport-id>","<serial>","<local-apk-path>"],"effect":"install_or_update_app","retryOnMissingResult":false},
            "open":{"argv":["adb","open","<transport-id>","<serial>","<package-name>"],"effect":"open_app"}
        }
    })
}

pub fn run(args: &[String]) -> Value {
    match dispatch(args) {
        Ok(value) => json!({"version":1,"result":value}),
        Err((code, message)) => json!({"version":1,"error":code,"message":message}),
    }
}

#[derive(Serialize, PartialEq, Eq, Clone)]
#[serde(rename_all = "camelCase")]
struct Service<'a> {
    instance: &'a str,
    kind: &'static str,
    endpoint: SocketAddr,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Device<'a> {
    serial: &'a str,
    state: &'a str,
    model: Option<&'a str>,
    transport_id: u64,
}

fn endpoint(value: &str) -> Result<SocketAddr> {
    value.parse::<SocketAddr>().ok().filter(|addr| {
        addr.port() != 0 && addr.port() != 5555 && match addr.ip() {
            std::net::IpAddr::V4(ip) => ip.is_private() || ip.is_link_local(),
            std::net::IpAddr::V6(ip) => ip.segments()[0] & 0xfe00 == 0xfc00,
        }
    }).ok_or(("invalid_endpoint", "Use an explicit LAN address and port shown in Android Wireless debugging. Legacy port 5555 is not supported."))
}

fn parse_services(text: &str) -> Vec<Service<'_>> {
    let mut result = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(instance), Some(kind), Some(addr)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let kind = match kind.trim_end_matches('.') {
            "_adb-tls-pairing._tcp" => "pairing",
            "_adb-tls-connect._tcp" => "connect",
            _ => continue,
        };
        if let Ok(addr) = endpoint(addr) {
            let service = Service {
                instance,
                kind,
                endpoint: addr,
            };
            if !result.contains(&service) {
                result.push(service);
            }
        }
    }
    result
}

fn wireless_serial(serial: &str) -> bool {
    if endpoint(serial).is_ok() {
        return true;
    }
    let serial = serial.trim_end_matches('.');
    serial.len() <= 160
        && serial.starts_with("adb-")
        && (serial.ends_with("._adb-tls-connect._tcp")
            || serial.ends_with("._adb-tls-connect._tcp.local"))
        && serial
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
}

fn parse_devices(text: &str) -> Vec<Device<'_>> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let serial = parts.next().filter(|serial| wireless_serial(serial))?;
            let state = parts.next()?;
            let mut model = None;
            let mut transport_id = None;
            for detail in parts {
                if let Some(value) = detail.strip_prefix("model:") {
                    model = Some(value);
                }
                if let Some(value) = detail.strip_prefix("transport_id:") {
                    transport_id = value.parse::<u64>().ok();
                }
            }
            Some(Device {
                serial,
                state,
                model,
                transport_id: transport_id.filter(|id| *id > 0)?,
            })
        })
        .collect()
}

fn require_online(text: &str, id: u64, serial: &str) -> Result<()> {
    if !wireless_serial(serial) {
        return Err((
            "invalid_device",
            "Select a wireless serial from qing-device adb list.",
        ));
    }
    if parse_devices(text)
        .iter()
        .any(|d| d.transport_id == id && d.serial == serial && d.state == "device")
    {
        Ok(())
    } else {
        Err((
            "device_not_online",
            "Refresh the wireless device list and select the exact current transport.",
        ))
    }
}

fn package_name(value: &str) -> bool {
    value.len() <= 255
        && value.contains('.')
        && value.split('.').all(|part| {
            part.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        })
}

fn read_pair_code() -> Result<String> {
    let mut code = String::new();
    io::stdin()
        .lock()
        .take(16)
        .read_line(&mut code)
        .map_err(|_| {
            (
                "invalid_pairing_code",
                "Could not read six-digit Android pairing code from stdin.",
            )
        })?;
    let code = code.trim_end_matches(['\r', '\n']);
    if code.len() != 6 || !code.bytes().all(|c| c.is_ascii_digit()) {
        return Err((
            "invalid_pairing_code",
            "Provide the six-digit Android pairing code on stdin.",
        ));
    }
    Ok(format!("{code}\n"))
}

fn paired_guid(text: &str) -> Option<&str> {
    text.lines().find_map(|line| {
        let (_, guid) = line
            .strip_prefix("Successfully paired to ")?
            .rsplit_once(" [guid=")?;
        let guid = guid.strip_suffix(']')?;
        (guid.starts_with("adb-")
            && guid.len() <= 100
            && guid
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'))
        .then_some(guid)
    })
}

fn pair_connection<'a>(text: &'a str, guid: &str) -> Option<Device<'a>> {
    let serial = format!("{guid}._adb-tls-connect._tcp");
    parse_devices(text).into_iter().find(|d| {
        d.state == "device"
            && (d.serial.trim_end_matches('.') == serial
                || d.serial.trim_end_matches('.').strip_suffix(".local") == Some(&serial))
    })
}

fn dispatch(args: &[String]) -> Result<Value> {
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    let limit = Duration::from_secs(10);
    match args.as_slice() {
        ["discover"] => {
            let output = adb(&["mdns", "services"], None, limit)?;
            Ok(json!({"services":parse_services(&output)}))
        }
        ["list"] => {
            let output = adb(&["devices", "-l"], None, limit)?;
            Ok(json!({"devices":parse_devices(&output)}))
        }
        ["pair", address, fallback @ ..] if fallback.len() <= 1 => {
            let pairing = endpoint(address)?;
            let fallback = fallback.first().map(|value| endpoint(value)).transpose()?;
            if fallback.is_some_and(|addr| addr == pairing || addr.ip() != pairing.ip()) {
                return Err(("invalid_connection_endpoint", "Provide the same phone's separate connection address from the main Wireless debugging screen."));
            }
            let address = pairing.to_string();
            let code = read_pair_code()?;
            let output =
                adb(&["pair", &address], Some(&code), Duration::from_secs(30)).map_err(|err| {
                    if err.0 == "adb_command_failed" {
                        (
                            "pairing_failed",
                            "Check the current pairing address and code on the phone.",
                        )
                    } else {
                        err
                    }
                })?;
            // ADB prompts on stdout without a newline when fed via stdin.
            let output = output.trim().trim_start_matches("Enter pairing code: ");
            if output.starts_with("Failed:")
                || output.starts_with("Failed to ")
                || output.starts_with("error:")
            {
                return Err((
                    "pairing_failed",
                    "Check the current pairing address and code on the phone.",
                ));
            }
            let guid = paired_guid(output).ok_or((
                "pairing_unconfirmed",
                "ADB did not confirm pairing. Check the phone's paired devices before retrying.",
            ))?;
            // ADB itself auto-connects the authenticated GUID when mDNS resolves its TLS service.
            // Never infer identity from IP alone or connect to the temporary pairing port.
            let devices = adb(&["devices", "-l"], None, limit).unwrap_or_default();
            let device = pair_connection(&devices, guid);
            let fallback = fallback.filter(|_| device.is_none()).map(connect_phone);
            Ok(json!({"paired":true,"guid":guid,"device":device,
                "fallbackConnection":fallback.as_ref().and_then(|r| r.as_ref().ok()),
                "connectionError":fallback.as_ref().and_then(|r| r.as_ref().err()).map(|e| e.0),
                "nextIfDisconnected":"Run adb list again, or connect to the address on the main Wireless debugging screen."}))
        }
        ["connect", address] => connect_phone(endpoint(address)?),
        [operation @ ("info" | "install" | "open"), id, serial, tail @ ..] => {
            let id: u64 = id.parse().map_err(|_| {
                (
                    "invalid_device",
                    "Provide the transportId and serial from adb list.",
                )
            })?;
            let output = adb(&["devices", "-l"], None, limit)?;
            require_online(&output, id, serial)?;
            let id = id.to_string();
            target_operation(operation, &id, serial, tail)
        }
        _ => Err((
            "invalid_arguments",
            "See qing-device schema for wireless ADB commands.",
        )),
    }
}

fn connect_phone(address: SocketAddr) -> Result<Value> {
    let endpoint = address;
    let address = endpoint.to_string();
    let limit = Duration::from_secs(10);
    let discovery = adb(&["mdns", "services"], None, limit).unwrap_or_default();
    if parse_services(&discovery)
        .iter()
        .any(|s| s.kind == "pairing" && s.endpoint == endpoint)
    {
        return Err(("pairing_port", "Use the connection address on the main Wireless debugging screen, not the pairing dialog."));
    }
    let output = adb(&["connect", &address], None, Duration::from_secs(20))?;
    if !output.lines().any(|line| {
        line == format!("connected to {address}")
            || line == format!("already connected to {address}")
    }) {
        return Err((
            "connection_failed",
            "ADB could not connect. Check the Android connection port and the Wi-Fi network.",
        ));
    }
    let devices = adb(&["devices", "-l"], None, limit)?;
    let match_device = parse_devices(&devices)
        .into_iter()
        .find(|d| d.serial.parse::<SocketAddr>() == Ok(endpoint) && d.state == "device");
    Ok(
        json!({"address":address,"connectionRequested":true,"device":match_device,"nextIfDisconnected":"Run adb list to check the current connection."}),
    )
}

fn target_operation(operation: &str, id: &str, serial: &str, tail: &[&str]) -> Result<Value> {
    let limit = Duration::from_secs(10);
    match (operation, tail) {
        ("info", []) => {
            let model = adb(
                &["-t", &id, "shell", "getprop", "ro.product.model"],
                None,
                limit,
            )?;
            let release = adb(
                &["-t", &id, "shell", "getprop", "ro.build.version.release"],
                None,
                limit,
            )?;
            Ok(
                json!({"serial":serial,"transportId":id.parse::<u64>().unwrap_or_default(),"model":model.trim(),"androidVersion":release.trim()}),
            )
        }
        ("install", [apk]) => {
            let path = local_apk(apk)?;
            let output = adb(
                &["-t", &id, "install", "-r", &path],
                None,
                Duration::from_secs(180),
            )
            .map_err(|err| {
                if err.0 == "adb_timeout" {
                    (
                        "install_result_unknown",
                        "ADB timed out. Check the phone before retrying.",
                    )
                } else {
                    err
                }
            })?;
            if output.lines().any(|line| line.trim() == "Success") {
                Ok(json!({"serial":serial,"installed":true}))
            } else {
                Err((
                    "install_result_unknown",
                    "ADB did not confirm installation. Check the phone before retrying.",
                ))
            }
        }
        ("open", [package]) if package_name(package) => {
            let output = adb(
                &[
                    "-t",
                    &id,
                    "shell",
                    "am",
                    "start",
                    "-a",
                    "android.intent.action.MAIN",
                    "-c",
                    "android.intent.category.LAUNCHER",
                    "-p",
                    package,
                ],
                None,
                limit,
            )?;
            if output.contains("Error:")
                || output.contains("Exception")
                || !output.contains("Starting: Intent")
            {
                return Err((
                    "app_open_failed",
                    "Check that the package is installed and has a launcher activity.",
                ));
            }
            Ok(json!({"serial":serial,"opened":true,"packageName":package}))
        }
        _ => Err((
            "invalid_arguments",
            "See qing-device schema for command arguments.",
        )),
    }
}

fn local_apk(value: &str) -> Result<String> {
    let failure = ("invalid_apk", "Select an existing .apk on a local drive.");
    // Reject a UNC or special device prefix before resolving/statting it as well.
    if value.starts_with("\\\\") || value.starts_with("//") {
        return Err(failure);
    }
    let path = Path::new(value).canonicalize().map_err(|_| failure)?;
    #[cfg(windows)]
    let path = {
        use std::path::{Component, Prefix};
        match path.components().next() {
            Some(Component::Prefix(prefix))
                if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) =>
            {
                ()
            }
            _ => return Err(failure),
        }
        path
    };
    if !path.is_file()
        || !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("apk"))
    {
        return Err(failure);
    }
    let path = path.to_str().ok_or(failure)?;
    Ok(path.strip_prefix("\\\\?\\").unwrap_or(path).into())
}

fn platform_tools_adb() -> Result<PathBuf> {
    let executable = if cfg!(windows) { "adb.exe" } else { "adb" };
    let sdk_paths = ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|dir| PathBuf::from(dir).join("platform-tools"));
    let path = std::env::var_os("PATH").unwrap_or_default();
    sdk_paths.chain(std::env::split_paths(&path)).filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(executable)).find(|candidate| candidate.is_file())
        .ok_or(("adb_not_found", "Install official Android SDK Platform-Tools and set ANDROID_HOME or add platform-tools to PATH."))
}

fn adb(args: &[&str], input: Option<&str>, timeout: Duration) -> Result<String> {
    let mut command = Command::new(platform_tools_adb()?);
    command
        .args(["-P", "5037"])
        .args(args)
        .env_remove("ADB_SERVER_SOCKET")
        .env_remove("ANDROID_ADB_SERVER_ADDRESS")
        .env_remove("ANDROID_ADB_SERVER_PORT")
        .env_remove("ANDROID_SERIAL")
        .env_remove("ADB_TRACE")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let mut child = command
        .spawn()
        .map_err(|_| ("adb_start_failed", "Could not start local adb."))?;
    if let Some(code) = input {
        if child
            .stdin
            .take()
            .map_or(true, |mut pipe| pipe.write_all(code.as_bytes()).is_err())
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(("adb_start_failed", "Could not send the code to local adb."));
        }
    }
    fn drain(mut pipe: impl Read) -> io::Result<String> {
        let mut bytes = Vec::new();
        pipe.by_ref().take(MAX_OUTPUT).read_to_end(&mut bytes)?;
        io::copy(&mut pipe, &mut io::sink())?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
    let out = child.stdout.take().expect("stdout piped");
    let err = child.stderr.take().expect("stderr piped");
    let reader = thread::spawn(move || drain(out));
    let errors = thread::spawn(move || drain(err));
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(("adb_timeout", "Local adb did not finish in time."));
            }
        }
    }?;
    // A newly spawned background ADB server must not make us wait indefinitely for pipe EOF.
    while !(reader.is_finished() && errors.is_finished()) {
        if Instant::now() >= deadline {
            return Err(("adb_timeout", "Local adb did not finish in time."));
        }
        thread::sleep(Duration::from_millis(10));
    }
    let output = reader
        .join()
        .ok()
        .and_then(io::Result::ok)
        .unwrap_or_default();
    let stderr = errors
        .join()
        .ok()
        .and_then(io::Result::ok)
        .unwrap_or_default();
    if !status.success() {
        if args.get(2) == Some(&"install") {
            let diagnostic = format!("{output}\n{stderr}");
            for (marker, code) in [
                ("INSTALL_FAILED_UPDATE_INCOMPATIBLE", "apk_signing_conflict"),
                ("INSTALL_FAILED_VERSION_DOWNGRADE", "apk_version_downgrade"),
                ("INSTALL_FAILED_USER_RESTRICTED", "install_blocked"),
                (
                    "INSTALL_FAILED_INSUFFICIENT_STORAGE",
                    "insufficient_storage",
                ),
            ] {
                if diagnostic.contains(marker) {
                    return Err((code, "Android rejected the APK installation."));
                }
            }
            if !diagnostic.contains("Failure [") && !diagnostic.contains("INSTALL_FAILED_") {
                return Err((
                    "install_result_unknown",
                    "Connection or result lost during install. Check the phone before retrying.",
                ));
            }
        }
        return Err(("adb_command_failed", "Official adb reported a failure."));
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_pairing_and_connection_and_ignores_legacy() {
        let text = concat!(
            "List of discovered mdns services\n",
            "adb-guid\t_adb-tls-pairing._tcp\t192.168.1.4:34333\n",
            "adb-guid\t_adb-tls-connect._tcp.\t192.168.1.4:42887\n",
            "legacy\t_adb._tcp\t192.168.1.4:5555\n"
        );
        let services = parse_services(text);
        assert_eq!(
            services.iter().map(|x| x.kind).collect::<Vec<_>>(),
            ["pairing", "connect"]
        );
        for addr in [
            "192.168.1.4:5555",
            "host.local:1234",
            "8.8.8.8:9000",
            "127.0.0.1:9000",
            "192.168.1.4:0",
            "-a",
        ] {
            assert!(endpoint(addr).is_err());
        }
    }

    #[test]
    fn refuses_usb_offline_and_stale_targets() {
        let text = concat!(
            "List of devices attached\n",
            "usb\tdevice model:Phone transport_id:1\n",
            "adb-guid._adb-tls-connect._tcp\tdevice model:Phone transport_id:2\n",
            "192.168.1.4:42887\toffline transport_id:3\n"
        );
        assert_eq!(parse_devices(text).len(), 2);
        assert!(require_online(text, 2, "adb-guid._adb-tls-connect._tcp").is_ok());
        assert!(require_online(text, 1, "usb").is_err());
        assert!(require_online(text, 3, "192.168.1.4:42887").is_err());
        assert!(require_online(text, 1, "adb-guid._adb-tls-connect._tcp").is_err());
        assert_eq!(pair_connection(text, "adb-guid").unwrap().transport_id, 2);
        assert!(pair_connection(text, "adb-guide").is_none());
        assert_eq!(
            paired_guid("Successfully paired to 192.168.1.4:44000 [guid=adb-guid]"),
            Some("adb-guid")
        );
        assert!(!package_name("com.example;id"));
    }
}
