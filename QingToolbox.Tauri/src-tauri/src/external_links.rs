//! Only explicit web URLs can be passed to the OS browser association.
pub fn validated_url(value: &str) -> Option<tauri::Url> {
    if value.len() > 4096
        || value
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
        || !value
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
            && !value
                .get(..8)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
    {
        return None;
    }
    let url = tauri::Url::parse(value).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

pub fn open(value: &str) -> Result<(), ()> {
    let url = validated_url(value).ok_or(())?;
    open_validated(url.as_str())
}

#[cfg(windows)]
fn open_validated(url: &str) -> Result<(), ()> {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let url: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    // No shell command, arguments, or executable/file/custom scheme is accepted.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            url.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize > 32 {
        Ok(())
    } else {
        Err(())
    }
}
#[cfg(not(windows))]
fn open_validated(_: &str) -> Result<(), ()> {
    Err(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_explicit_web_links_without_credentials_or_control_characters() {
        for good in [
            "https://github.com/QingMo-A/QingToolbox",
            "HTTP://example.com/news?q=1#x",
            "https://example.com/中文",
        ] {
            assert!(validated_url(good).is_some(), "{good}");
        }
        for bad in [
            "javascript:alert(1)",
            "data:text/html,x",
            "file:///C:/app.exe",
            "codex://x",
            "https:example.com",
            "//example.com",
            "https://user:pass@example.com",
            "https://example.com\0evil",
            "https://example.com\n",
            "https://example.com\\file",
            "https://",
            "https://example.com/a b",
        ] {
            assert!(validated_url(bad).is_none(), "{bad:?}");
        }
        assert!(validated_url(&format!("https://example.com/{}", "x".repeat(4096))).is_none());
    }
}
