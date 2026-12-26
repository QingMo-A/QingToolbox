use serde::{Deserialize, Serialize};
use std::{env, fs, path::PathBuf};
use tauri::http::Response;
use winreg::{enums::HKEY_CURRENT_USER, RegKey};

#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Style {
    theme_mode: String,
    appearance_preset_id: String,
    font_id: String,
    font_source: String,
    font_family_name: Option<String>,
}

#[tauri::command]
pub async fn toolbox_style() -> Option<Style> {
    read_style()
}
fn read_style() -> Option<Style> {
    let path = PathBuf::from(env::var_os("APPDATA")?).join(r"QingToolbox\settings.json");
    if path.metadata().ok()?.len() > 2 * 1024 * 1024 {
        return None;
    }
    let mut style: Style = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    if style.theme_mode == "system" {
        let light = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
            .and_then(|k| k.get_value::<u32, _>("AppsUseLightTheme"))
            .unwrap_or(0);
        style.theme_mode = if light == 0 { "dark" } else { "light" }.into();
    }
    Some(style)
}

// Only serve the imported font selected by the toolbox, never arbitrary paths.
pub fn font(path: &str) -> Response<Vec<u8>> {
    let load = || {
        let hash = path.strip_prefix('/')?;
        let style = read_style()?;
        if style.font_source != "imported" || style.font_id.strip_prefix("imported:") != Some(hash)
        {
            return None;
        }
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let root = PathBuf::from(env::var_os("LOCALAPPDATA")?).join(r"QingToolbox\Fonts\Imported");
        let root = crate::library::canonical(&root)?;
        let file = ["ttf", "otf", "ttc"]
            .into_iter()
            .find_map(|ext| crate::library::canonical(&root.join(format!("font-{hash}.{ext}"))))?;
        if !file.starts_with(root) || file.metadata().ok()?.len() > 32 * 1024 * 1024 {
            return None;
        }
        Some(fs::read(file).ok()?)
    };
    let data = load();
    Response::builder()
        .status(if data.is_some() { 200 } else { 404 })
        .header("Access-Control-Allow-Origin", "http://tauri.localhost")
        .header("Content-Type", "application/octet-stream")
        .body(data.unwrap_or_default())
        .unwrap()
}
