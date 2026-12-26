//! Persisted module preferences.
//!
//! The file lives in the host-provided module data directory. Every field is
//! validated on load and clamped on write, because a settings file is
//! user-editable text and a hand-edited `overlayScale: 9000` must degrade to
//! something sane rather than producing a 9000-pixel island.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Current settings schema. Bump when a field's meaning changes, not when a
/// field is added, so that additive changes stay forward-compatible.
pub const SETTINGS_VERSION: u32 = 6;
pub const DEFAULT_PEEK_TEXT: &str = "{date}";
pub const DEFAULT_EXPANDED_TEXT: &str = "{date}\n{time}";
pub const MAX_CUSTOM_TEXT_CHARS: usize = 1024;
pub const MAX_FALLBACK_CHARS: usize = 48;

fn legacy_settings_version() -> u32 {
    1
}
fn legacy_show_clock() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RgbColor {
    pub r: i32,
    pub g: i32,
    pub b: i32,
}
impl Default for RgbColor {
    fn default() -> Self {
        Self {
            r: 21,
            g: 26,
            b: 37,
        }
    }
}
impl RgbColor {
    fn normalize(&mut self) {
        self.r = self.r.clamp(0, 255);
        self.g = self.g.clamp(0, 255);
        self.b = self.b.clamp(0, 255);
    }
    pub fn is_light(self) -> bool {
        self.r as f64 * 0.2126 + self.g as f64 * 0.7152 + self.b as f64 * 0.0722 > 150.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SurfaceStyle {
    Solid,
    Translucent,
    Frosted,
    /// Liquid glass: clear, curved glass with thickness. The desktop is
    /// refracted outward at the rim, the edge is lit from the light (the
    /// pointer while it hovers) and the glass bulges gently towards it.
    /// Samples the desktop like frosted glass.
    Liquid,
    /// Jelly: not glass at all — a translucent, soft, elastic body with a
    /// visible inner colour, a wide soft highlight, an inner glow and
    /// squash-and-stretch motion. Never samples the desktop.
    Jelly,
}
impl SurfaceStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Translucent => "translucent",
            Self::Frosted => "frosted",
            Self::Liquid => "liquid",
            Self::Jelly => "jelly",
        }
    }
    /// Whether this material is drawn from a live sample of the desktop.
    pub fn samples_backdrop(self) -> bool {
        matches!(self, Self::Frosted | Self::Liquid)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MonitorStrategy {
    /// Always the Windows primary monitor. Predictable and DPI-simple.
    Primary,
    /// Whichever monitor currently holds the cursor.
    Active,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FullscreenPolicy {
    /// The island never hides.
    Always,
    /// Hide while any monitor is showing a fullscreen application.
    Hide,
    /// Hide, but let a user-blocking activity through briefly.
    Important,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Marquee {
    pub thickness: u32,
    pub brightness: u32,
    pub inset: u32,
    pub colors: Vec<u32>,
    pub custom: Vec<u32>,
}
impl Default for Marquee {
    fn default() -> Self {
        Self { thickness:100, brightness:100, inset:0,
            colors:vec![0x4285ff,0x734cff,0xd657ff,0xff418e,0xff7045,0xffcc57,0x42edac,0x29dfff],
            custom:vec![0x49caff,0x936aff,0xff71bc] }
    }
}
impl Marquee {
    fn normalize(&mut self) {
        self.thickness = self.thickness.clamp(40,180);
        self.brightness = self.brightness.clamp(10,100);
        self.inset = self.inset.min(5);
        for colors in [&mut self.colors,&mut self.custom] {
            colors.truncate(8);
            colors.retain(|c| *c<=0xffffff);
            if colors.is_empty() { *colors=Self::default().colors; }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    #[serde(default = "legacy_settings_version")]
    pub version: u32,
    pub enabled: bool,
    /// Screen edge the island docks to.
    pub anchor: Anchor,
    pub monitor_strategy: MonitorStrategy,
    pub fullscreen_policy: FullscreenPolicy,
    /// User scale multiplier applied on top of the monitor DPI.
    pub scale: f64,
    pub compact_width: u32,
    pub offset_x: i32,
    pub offset_y: i32,
    /// Whether hovering the compact island reveals the peek row.
    pub codex_satellite: bool,
    pub flow_border: bool,
    pub rgb_border: bool,
    pub marquee: Marquee,
    #[serde(skip)]
    pub brand: Option<u32>,
    #[serde(skip)]
    pub reduced_motion: bool,
    pub peek_on_hover: bool,
    pub smart_avoid: bool,
    pub ctrl_to_avoid: bool,
    pub avoid_keys: Vec<u16>,
    pub hide_while_held: bool,
    pub auto_scenes: bool,
    pub music_scene: bool,
    pub video_scene: bool,
    pub system_scene: bool,
    pub scene_devices: bool,
    pub quota_codex: bool,
    pub quota_claude: bool,
    pub quota_gemini: bool,
    pub quota_deepseek: bool,
    pub avoid_distance: u32,
    pub avoid_shrink_ms: u32,
    pub avoid_delay_ms: u32,
    pub avoid_restore_ms: u32,
    pub click_through: bool,
    /// Retired: timers used to append their own text. They now only fill the
    /// `{stopwatch}`/`{countdown}` placeholders, so these switches are kept
    /// for old settings files and pages but no longer change anything.
    pub show_stopwatch: bool,
    pub show_countdown: bool,
    pub countdown_seconds: u64,
    #[serde(default = "legacy_show_clock")]
    pub show_clock: bool,
    pub show_seconds: bool,
    pub clock_24_hour: bool,
    pub icon_text: String,
    pub right_text: String,
    pub custom_text: String,
    #[serde(default)]
    pub peek_text: String,
    #[serde(default)]
    pub expanded_text: String,
    pub placeholder_fallback: String,
    pub surface_style: SurfaceStyle,
    pub background_opacity: f64,
    pub background_color: RgbColor,
    /// Frosted glass blur radius in logical pixels (0–40, default 6): small
    /// enough that window titles and shapes behind the glass stay readable.
    pub frost_blur: u32,
    /// v1's connection switch migrates to visibility, never acquisition policy.
    #[serde(alias = "codexEnabled")]
    pub show_codex_data: bool,
    /// Retained for v1 profile/API compatibility; automatic mode ignores it.
    pub codex_idle_shutdown_seconds: u64,
    /// Runtime host selection, never persisted in the module's preferences.
    #[serde(skip)]
    pub host_font: crate::host_font::Selection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Anchor {
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl Anchor {
    /// Docked to the top edge means the stack grows downwards; docked to the
    /// bottom means it grows upwards. Used by the overlay for both placement
    /// and the direction the expansion animates in.
    pub fn grows_downward(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopCenter | Self::TopRight)
    }
    pub fn horizontal_fraction(self) -> f64 {
        match self {
            Self::TopLeft | Self::BottomLeft => 0.0,
            Self::TopCenter | Self::BottomCenter => 0.5,
            Self::TopRight | Self::BottomRight => 1.0,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            // Off by default. A module that paints an always-on-top surface
            // before the user has asked for one is hostile, and the module
            // page already requires explicit startup authorization.
            enabled: false,
            anchor: Anchor::TopCenter,
            monitor_strategy: MonitorStrategy::Primary,
            fullscreen_policy: FullscreenPolicy::Hide,
            scale: 1.0,
            compact_width: 232,
            offset_x: 0,
            offset_y: 0,
            codex_satellite: true,
            flow_border: true,
            rgb_border: false,
            marquee: Marquee::default(),
            brand: None,
            reduced_motion: false,
            peek_on_hover: true,
            smart_avoid: true,
            ctrl_to_avoid: true,
            avoid_keys: vec![17],
            hide_while_held: false,
            auto_scenes: true,
            music_scene: true,
            video_scene: true,
            system_scene: true,
            scene_devices: true,
            quota_codex: true,
            quota_claude: true,
            quota_gemini: true,
            quota_deepseek: true,
            avoid_distance: 20,
            avoid_shrink_ms: 200,
            avoid_delay_ms: 300,
            avoid_restore_ms: 200,
            click_through: false,
            show_stopwatch: true,
            show_countdown: true,
            countdown_seconds: 300,
            show_clock: false,
            show_seconds: false,
            clock_24_hour: true,
            icon_text: String::new(),
            right_text: String::new(),
            custom_text: String::new(),
            peek_text: String::new(),
            expanded_text: String::new(),
            placeholder_fallback: "暂无数据".into(),
            surface_style: SurfaceStyle::Translucent,
            background_opacity: 0.72,
            background_color: RgbColor::default(),
            frost_blur: 6,
            show_codex_data: true,
            codex_idle_shutdown_seconds: 300,
            host_font: Default::default(),
        }
    }
}

impl Settings {
    /// Clamp every field into its supported range.
    ///
    /// Applied both after load and before save, so the in-memory value and the
    /// persisted value can never disagree about what the overlay will do.
    pub fn normalize(&mut self) {
        self.marquee.normalize();
        self.avoid_keys.sort_unstable();
        self.avoid_keys.dedup();
        if self.avoid_keys.is_empty() || self.avoid_keys.len() > 5 ||
            self.avoid_keys.iter().any(|&k| !matches!(k, 8 | 9 | 13 | 16..=18 | 32..=40 | 45..=46 | 48..=57 | 65..=90 | 91 | 96..=107 | 109..=135 | 186..=192 | 219..=222)) {
            self.avoid_keys = vec![17];
        }
        self.avoid_distance = self.avoid_distance.min(200);
        self.avoid_shrink_ms = self.avoid_shrink_ms.min(2000);
        self.avoid_delay_ms = self.avoid_delay_ms.min(10000);
        self.avoid_restore_ms = self.avoid_restore_ms.min(2000);
        if !self.scale.is_finite() {
            self.scale = 1.0;
        }
        self.scale = self.scale.clamp(0.75, 1.5);
        self.compact_width = self.compact_width.clamp(200, 480);
        self.countdown_seconds = self
            .countdown_seconds
            .clamp(1, crate::timers::MAX_COUNTDOWN_SECONDS);
        self.offset_x = self.offset_x.clamp(-4096, 4096);
        self.offset_y = self.offset_y.clamp(-4096, 4096);
        if !self.background_opacity.is_finite() {
            self.background_opacity = 0.72;
        }
        self.background_opacity = self.background_opacity.clamp(0.35, 1.0);
        self.frost_blur = self.frost_blur.min(40);
        self.background_color.normalize();
        self.custom_text = normalize_text(&self.custom_text, false);
        self.peek_text = normalize_text(&self.peek_text, false);
        self.expanded_text = normalize_text(&self.expanded_text, true);
        // Older blank templates meant implicit clock/custom-text fallbacks.
        // Materialize those once so they are editable; v4 blanks stay blank.
        if self.version < 4 {
            if self.peek_text.is_empty() {
                self.peek_text = if !self.custom_text.is_empty() {
                    self.custom_text.clone()
                } else if self.show_clock {
                    DEFAULT_PEEK_TEXT.into()
                } else {
                    String::new()
                };
            }
            if self.expanded_text.is_empty() {
                self.expanded_text = if self.show_clock {
                    format!(
                        "{DEFAULT_EXPANDED_TEXT}{}{}",
                        if self.custom_text.is_empty() {
                            ""
                        } else {
                            "\n"
                        },
                        self.custom_text
                    )
                } else {
                    self.custom_text.clone()
                };
                self.expanded_text = normalize_text(&self.expanded_text, true);
            }
        }
        // Make the old uneditable clock/date/orb explicit exactly once. A v4
        // cleared hover/expanded template must stay cleared during this move.
        if self.version < 5 {
            if self.show_clock {
                if self.custom_text.is_empty() {
                    self.custom_text = "{date} · 周{weekday}".into();
                }
                if self.right_text.is_empty() {
                    self.right_text = "{time}".into();
                }
            }
            if self.icon_text.is_empty()
                && (self.show_clock
                    || !self.custom_text.is_empty()
                    || !self.peek_text.is_empty()
                    || !self.expanded_text.is_empty())
            {
                self.icon_text = "{icon.clock}".into();
            }
        }
        self.show_clock = false; // compatibility field, no implicit content
        self.icon_text = normalize_text(&self.icon_text, false)
            .chars()
            .take(32)
            .collect();
        self.right_text = normalize_text(&self.right_text, false);
        // v6 uses one inline Markdown template instead of independent slots.
        // Escape old literal punctuation once, then materialize their layout.
        if self.version < 6 {
            self.custom_text = crate::rich_text::escape_legacy(&self.custom_text);
            self.peek_text = crate::rich_text::escape_legacy(&self.peek_text);
            self.expanded_text = crate::rich_text::escape_legacy(&self.expanded_text);
            self.right_text = crate::rich_text::escape_legacy(&self.right_text);
            if !matches!(self.icon_text.as_str(), "{icon.clock}" | "{icon.status}") {
                self.icon_text = crate::rich_text::escape_legacy(&self.icon_text);
            }
        }
        if !self.icon_text.is_empty() {
            self.custom_text = format!(
                "{}{}{}",
                self.icon_text,
                if self.custom_text.is_empty() { "" } else { " " },
                self.custom_text
            );
        }
        if !self.right_text.is_empty() {
            self.custom_text.push_str("{space}");
            self.custom_text.push_str(&self.right_text);
        }
        self.icon_text.clear();
        self.right_text.clear();
        self.custom_text = normalize_text(&self.custom_text, false);
        self.placeholder_fallback = self
            .placeholder_fallback
            .chars()
            .filter_map(|c| {
                if c.is_whitespace() {
                    Some(' ')
                } else if c.is_control() {
                    None
                } else {
                    Some(c)
                }
            })
            .take(MAX_FALLBACK_CHARS)
            .collect::<String>()
            .trim()
            .to_string();
        if self.codex_idle_shutdown_seconds > 3600 {
            self.codex_idle_shutdown_seconds = 3600;
        }
        // Migrate both older and forward-compatible profiles without discarding choices.
        self.version = SETTINGS_VERSION;
    }

    pub fn load(path: &Path) -> Self {
        let mut settings = match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice::<Self>(&bytes).unwrap_or_else(|_| {
                crate::diagnostics::warning(
                    "settings",
                    "settings file was unreadable and has been reset to defaults",
                );
                Self::default()
            }),
            // First run: absent is normal, not an error worth reporting.
            Err(_) => Self::default(),
        };
        settings.normalize();
        settings
    }

    /// Write atomically via a temporary file, so an interrupted save cannot
    /// leave a truncated settings file that resets the user's preferences.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut normalized = self.clone();
        normalized.normalize();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let bytes = serde_json::to_vec_pretty(&normalized).map_err(|error| error.to_string())?;
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, &bytes).map_err(|error| error.to_string())?;
        std::fs::rename(&temporary, path).map_err(|error| error.to_string())
    }
}

fn normalize_text(text: &str, multiline: bool) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter_map(|c| {
            if multiline && c == '\n' {
                Some(c)
            } else if c.is_whitespace() {
                Some(' ')
            } else if c.is_control() {
                None
            } else {
                Some(c)
            }
        })
        .take(MAX_CUSTOM_TEXT_CHARS)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Merge a partial patch from the settings UI into current settings.
///
/// `None` fields are left alone, so the UI can send only what changed and a
/// field the UI does not know about cannot be clobbered by an older page.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsPatch {
    pub enabled: Option<bool>,
    pub anchor: Option<Anchor>,
    pub monitor_strategy: Option<MonitorStrategy>,
    pub fullscreen_policy: Option<FullscreenPolicy>,
    pub scale: Option<f64>,
    pub compact_width: Option<u32>,
    pub offset_x: Option<i32>,
    pub offset_y: Option<i32>,
    pub codex_satellite: Option<bool>,
    pub flow_border: Option<bool>,
    pub rgb_border: Option<bool>,
    pub marquee: Option<Marquee>,
    pub peek_on_hover: Option<bool>,
    pub smart_avoid: Option<bool>,
    pub ctrl_to_avoid: Option<bool>,
    pub avoid_keys: Option<Vec<u16>>,
    pub hide_while_held: Option<bool>,
    pub auto_scenes: Option<bool>,
    pub music_scene: Option<bool>,
    pub video_scene: Option<bool>,
    pub system_scene: Option<bool>,
    pub scene_devices: Option<bool>,
    pub quota_codex: Option<bool>,
    pub quota_claude: Option<bool>,
    pub quota_gemini: Option<bool>,
    pub quota_deepseek: Option<bool>,
    pub avoid_distance: Option<u32>,
    pub avoid_shrink_ms: Option<u32>,
    pub avoid_delay_ms: Option<u32>,
    pub avoid_restore_ms: Option<u32>,
    pub click_through: Option<bool>,
    pub show_stopwatch: Option<bool>,
    pub show_countdown: Option<bool>,
    pub countdown_seconds: Option<u64>,
    pub show_clock: Option<bool>,
    pub show_seconds: Option<bool>,
    pub clock_24_hour: Option<bool>,
    pub icon_text: Option<String>,
    pub right_text: Option<String>,
    pub custom_text: Option<String>,
    pub peek_text: Option<String>,
    pub expanded_text: Option<String>,
    pub placeholder_fallback: Option<String>,
    pub surface_style: Option<SurfaceStyle>,
    pub background_opacity: Option<f64>,
    pub background_color: Option<RgbColor>,
    pub frost_blur: Option<u32>,
    #[serde(alias = "codexEnabled")]
    pub show_codex_data: Option<bool>,
    // API 1 compatibility: accept retired presets but never restore them.
    #[serde(rename = "codexDataPosition")]
    pub _legacy_codex_data_position: Option<String>,
    pub codex_idle_shutdown_seconds: Option<u64>,
}

/// The settings a slider may preview while it is being dragged. Only
/// geometry and tint: anything else must go through a saved `setSettings`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisualPatch {
    pub marquee: Option<Marquee>,
    pub scale: Option<f64>,
    pub compact_width: Option<u32>,
    pub offset_x: Option<i32>,
    pub offset_y: Option<i32>,
    pub background_opacity: Option<f64>,
    pub background_color: Option<RgbColor>,
    pub frost_blur: Option<u32>,
}

impl From<VisualPatch> for SettingsPatch {
    fn from(patch: VisualPatch) -> Self {
        Self {
            scale: patch.scale,
            marquee: patch.marquee,
            compact_width: patch.compact_width,
            offset_x: patch.offset_x,
            offset_y: patch.offset_y,
            background_opacity: patch.background_opacity,
            background_color: patch.background_color,
            frost_blur: patch.frost_blur,
            ..Self::default()
        }
    }
}

impl Settings {
    pub fn apply(&mut self, patch: SettingsPatch) {
        if let Some(value) = patch.enabled {
            self.enabled = value;
        }
        if let Some(value) = patch.anchor {
            self.anchor = value;
        }
        if let Some(value) = patch.monitor_strategy {
            self.monitor_strategy = value;
        }
        if let Some(value) = patch.fullscreen_policy {
            self.fullscreen_policy = value;
        }
        if let Some(value) = patch.scale {
            self.scale = value;
        }
        if let Some(value) = patch.compact_width {
            self.compact_width = value;
        }
        if let Some(value) = patch.offset_x {
            self.offset_x = value;
        }
        if let Some(value) = patch.offset_y {
            self.offset_y = value;
        }
        if let Some(value) = patch.codex_satellite { self.codex_satellite = value; }
        if let Some(value) = patch.flow_border { self.flow_border = value; }
        if let Some(value) = patch.rgb_border { self.rgb_border = value; }
        if let Some(value) = patch.marquee { self.marquee = value; }
        if let Some(value) = patch.peek_on_hover {
            self.peek_on_hover = value;
        }
        if let Some(value) = patch.smart_avoid { self.smart_avoid = value; }
        if let Some(v) = patch.ctrl_to_avoid { self.ctrl_to_avoid = v; }
        if let Some(v) = patch.avoid_keys { self.avoid_keys = v; }
        if let Some(v) = patch.hide_while_held { self.hide_while_held = v; }
        if let Some(v) = patch.auto_scenes { self.auto_scenes = v; }
        if let Some(v) = patch.music_scene { self.music_scene = v; }
        if let Some(v) = patch.video_scene { self.video_scene = v; }
        if let Some(v) = patch.system_scene { self.system_scene = v; }
        if let Some(v) = patch.scene_devices { self.scene_devices = v; }
        if let Some(v) = patch.quota_codex { self.quota_codex = v; }
        if let Some(v) = patch.quota_claude { self.quota_claude = v; }
        if let Some(v) = patch.quota_gemini { self.quota_gemini = v; }
        if let Some(v) = patch.quota_deepseek { self.quota_deepseek = v; }
        if let Some(value) = patch.avoid_distance { self.avoid_distance = value; }
        if let Some(value) = patch.avoid_shrink_ms { self.avoid_shrink_ms = value; }
        if let Some(value) = patch.avoid_delay_ms { self.avoid_delay_ms = value; }
        if let Some(value) = patch.avoid_restore_ms { self.avoid_restore_ms = value; }
        if let Some(value) = patch.click_through {
            self.click_through = value;
        }
        if let Some(value) = patch.show_stopwatch {
            self.show_stopwatch = value;
        }
        if let Some(value) = patch.show_countdown {
            self.show_countdown = value;
        }
        if let Some(value) = patch.countdown_seconds {
            self.countdown_seconds = value;
        }
        if let Some(value) = patch.show_clock {
            self.show_clock = value;
        }
        if let Some(value) = patch.show_seconds {
            self.show_seconds = value;
        }
        if let Some(value) = patch.clock_24_hour {
            self.clock_24_hour = value;
        }
        if let Some(value) = patch.icon_text {
            self.icon_text = value;
        }
        if let Some(value) = patch.right_text {
            self.right_text = value;
        }
        if let Some(value) = patch.custom_text {
            self.custom_text = value;
        }
        if let Some(value) = patch.peek_text {
            self.peek_text = value;
        }
        if let Some(value) = patch.expanded_text {
            self.expanded_text = value;
        }
        if let Some(value) = patch.placeholder_fallback {
            self.placeholder_fallback = value;
        }
        if let Some(value) = patch.surface_style {
            self.surface_style = value;
        }
        if let Some(value) = patch.background_opacity {
            self.background_opacity = value;
        }
        if let Some(value) = patch.background_color {
            self.background_color = value;
        }
        if let Some(value) = patch.frost_blur {
            self.frost_blur = value;
        }
        if let Some(value) = patch.show_codex_data {
            self.show_codex_data = value;
        }
        if let Some(value) = patch.codex_idle_shutdown_seconds {
            self.codex_idle_shutdown_seconds = value;
        }
        self.normalize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn state_text_is_additive_independent_bounded_and_persisted() {
        let mut settings: Settings =
            serde_json::from_value(serde_json::json!({"customText":"旧内容"})).unwrap();
        settings.normalize();
        assert_eq!(settings.peek_text, "旧内容");
        assert_eq!(settings.expanded_text, "{date}\n{time}\n旧内容");
        let defaults = Settings::default();
        assert!(
            defaults.icon_text.is_empty()
                && defaults.right_text.is_empty()
                && defaults.custom_text.is_empty()
        );
        assert!(defaults.peek_text.is_empty() && defaults.expanded_text.is_empty());
        settings.apply(
            serde_json::from_value(serde_json::json!({
                "peekText":"  悬停\r\n{time}\u{0000}  ",
                "expandedText":"  {date}\r\n剩余 {codex.remaining}\n  "
            }))
            .unwrap(),
        );
        assert_eq!(settings.custom_text, "{icon.clock} 旧内容{space}{time}");
        assert_eq!(settings.peek_text, "悬停 {time}");
        assert_eq!(settings.expanded_text, "{date}\n剩余 {codex.remaining}");
        let path = temp_path("state-text");
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
        let _ = std::fs::remove_file(path);
        settings.apply(
            serde_json::from_value(
                serde_json::json!({"peekText":" ", "expandedText":"🌟".repeat(1200)}),
            )
            .unwrap(),
        );
        assert!(settings.peek_text.is_empty());
        assert_eq!(
            settings.expanded_text.chars().count(),
            MAX_CUSTOM_TEXT_CHARS
        );
        assert_eq!(settings.custom_text, "{icon.clock} 旧内容{space}{time}");
    }

    #[test]
    fn old_implicit_text_becomes_editable_once_and_clearing_survives_reload() {
        for version in 1..4 {
            for show_clock in [true, false] {
                for custom_text in ["", "专注 {time}"] {
                    let mut settings: Settings = serde_json::from_value(serde_json::json!({
                        "version":version,
                        "showClock":show_clock,
                        "customText":custom_text,
                        "peekText":"",
                        "expandedText":""
                    }))
                    .unwrap();
                    settings.normalize();
                    let peek = if !custom_text.is_empty() {
                        custom_text
                    } else if show_clock {
                        DEFAULT_PEEK_TEXT
                    } else {
                        ""
                    };
                    let expanded = if show_clock {
                        format!(
                            "{DEFAULT_EXPANDED_TEXT}{}{}",
                            if custom_text.is_empty() { "" } else { "\n" },
                            custom_text
                        )
                    } else {
                        custom_text.to_owned()
                    };
                    assert_eq!(settings.peek_text, peek);
                    assert_eq!(settings.expanded_text, expanded);
                    assert_eq!(settings.version, SETTINGS_VERSION);
                    settings.apply(
                        serde_json::from_value(
                            serde_json::json!({"peekText":"", "expandedText":""}),
                        )
                        .unwrap(),
                    );
                    assert!(settings.peek_text.is_empty() && settings.expanded_text.is_empty());
                    let path = temp_path("cleared-state-text");
                    settings.save(&path).unwrap();
                    let mut restored = Settings::load(&path);
                    assert_eq!(restored, settings);
                    restored.apply(
                        serde_json::from_value(serde_json::json!({"showSeconds":true})).unwrap(),
                    );
                    assert!(restored.peek_text.is_empty() && restored.expanded_text.is_empty());
                    let _ = std::fs::remove_file(path);
                }
            }
        }
        let mut settings: Settings = serde_json::from_value(
            serde_json::json!({"version":3, "peekText":"自己的悬停", "expandedText":"自己的展开"}),
        )
        .unwrap();
        settings.normalize();
        assert_eq!(settings.peek_text, "自己的悬停");
        assert_eq!(settings.expanded_text, "自己的展开");
    }

    #[test]
    fn additive_clock_and_style_settings_migrate_old_profiles() {
        let settings: Settings =
            serde_json::from_value(serde_json::json!({"enabled":true,"anchor":"bottomCenter"}))
                .unwrap();
        assert!(settings.show_clock && settings.clock_24_hour);
        assert!(!settings.show_seconds);
        assert_eq!(settings.surface_style, SurfaceStyle::Translucent);
        assert_eq!(settings.anchor, Anchor::BottomCenter);
        assert_eq!(settings.background_color, RgbColor::default());
        assert_eq!(settings.compact_width, 232);
        assert_eq!((settings.offset_x, settings.offset_y), (0, 0));
    }
    #[test]
    fn v4_clock_and_icon_become_editable_without_restoring_cleared_templates() {
        let mut settings: Settings = serde_json::from_value(serde_json::json!({"version":4,"showClock":true,"customText":"","peekText":"","expandedText":""})).unwrap();
        settings.normalize();
        assert_eq!(
            settings.custom_text,
            "{icon.clock} {date} · 周{weekday}{space}{time}"
        );
        assert!(settings.right_text.is_empty() && settings.icon_text.is_empty());
        assert!(settings.peek_text.is_empty() && settings.expanded_text.is_empty());
        settings.apply(
            serde_json::from_value(
                serde_json::json!({"customText":"","rightText":"","iconText":""}),
            )
            .unwrap(),
        );
        let path = temp_path("cleared-all");
        settings.save(&path).unwrap();
        let mut restored = Settings::load(&path);
        restored.apply(SettingsPatch {
            show_seconds: Some(true),
            ..Default::default()
        });
        assert!(
            restored.custom_text.is_empty()
                && restored.icon_text.is_empty()
                && restored.right_text.is_empty()
        );
        assert!(crate::ambient::content_at(&restored, None).is_none());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn v5_slots_merge_once_and_old_literal_markup_stays_literal() {
        let mut settings: Settings = serde_json::from_value(serde_json::json!({
            "version":5, "iconText":"{icon.clock}", "customText":"**原样** {space}",
            "rightText":"{time}", "peekText":"*原样*", "expandedText":"{icon.status}\n~~原样~~"
        }))
        .unwrap();
        settings.normalize();
        assert!(settings.icon_text.is_empty() && settings.right_text.is_empty());
        assert_eq!(
            settings.custom_text,
            "{icon.clock} \\*\\*原样\\*\\* \\{space}{space}{time}"
        );
        let before = settings.clone();
        settings.normalize();
        assert_eq!(before, settings, "migration must be idempotent");
        let mut values = crate::text_template::Values::new();
        values.insert("time".into(), Some("12:34".into()));
        let compact = crate::rich_text::render(&settings.custom_text, &values, "");
        assert_eq!(compact.plain(), " **原样** {space} 12:34");
        assert_eq!(compact.lines[0].right.len(), 1);
        let expanded = crate::rich_text::render(&settings.expanded_text, &values, "");
        assert_eq!(expanded.plain(), "{icon.status}\n~~原样~~");
        settings.apply(SettingsPatch {
            custom_text: Some("**新内容** {icon.status}{space}{time}".into()),
            ..Default::default()
        });
        assert_eq!(
            settings.custom_text,
            "**新内容** {icon.status}{space}{time}"
        );
    }

    #[test]
    fn placement_and_width_patch_are_bounded_and_persisted() {
        let path = temp_path("placement");
        let mut settings = Settings::default();
        settings.apply(
            serde_json::from_value(serde_json::json!({
                "anchor":"bottomRight", "compactWidth":9999, "offsetX":9999, "offsetY":-9999
            }))
            .unwrap(),
        );
        assert_eq!(settings.anchor, Anchor::BottomRight);
        assert_eq!(settings.compact_width, 480);
        assert_eq!((settings.offset_x, settings.offset_y), (4096, -4096));
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn rgb_patch_is_bounded_persistent_and_independent_of_material() {
        let path = temp_path("rgb");
        let mut settings = Settings::default();
        settings.apply(
            serde_json::from_value(serde_json::json!({
                "backgroundColor": {"r":-3,"g":400,"b":128}
            }))
            .unwrap(),
        );
        assert_eq!(
            settings.background_color,
            RgbColor {
                r: 0,
                g: 255,
                b: 128
            }
        );
        settings.apply(SettingsPatch {
            surface_style: Some(SurfaceStyle::Solid),
            ..Default::default()
        });
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
        let _ = std::fs::remove_file(path);
        assert!(RgbColor {
            r: 255,
            g: 255,
            b: 255
        }
        .is_light());
        assert!(!RgbColor::default().is_light());
    }

    #[test]
    fn custom_text_and_opacity_are_bounded_and_unicode_safe() {
        let mut settings = Settings {
            custom_text: format!("\0\t{}", "🌟中".repeat(100)),
            background_opacity: f64::NAN,
            ..Settings::default()
        };
        settings.normalize();
        assert!(settings.custom_text.chars().count() <= MAX_CUSTOM_TEXT_CHARS);
        assert!(!settings.custom_text.contains('\0'));
        assert_eq!(settings.background_opacity, 0.72);
        settings.apply(
            serde_json::from_value(
                serde_json::json!({"customText":"   ","backgroundOpacity":0.01,"showClock":false}),
            )
            .unwrap(),
        );
        assert!(settings.custom_text.is_empty());
        assert_eq!(settings.background_opacity, 0.35);
        assert!(!settings.show_clock);
    }

    fn temp_path(name: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "qing-liveactivity-settings-{}-{nonce}-{name}.json",
            std::process::id()
        ))
    }

    #[test]
    fn defaults_are_quiet_and_do_not_start_children() {
        let settings = Settings::default();
        assert!(!settings.enabled, "the island must not paint until asked");
        assert!(settings.show_codex_data);
        assert_eq!(settings.scale, 1.0);
        assert_eq!(settings.anchor, Anchor::TopCenter);
        assert_eq!(settings.fullscreen_policy, FullscreenPolicy::Hide);
    }

    #[test]
    fn v1_connection_choice_migrates_to_visibility_without_losing_style() {
        let mut settings: Settings = serde_json::from_value(serde_json::json!({"version":1,"codexEnabled":false,"surfaceStyle":"frosted","customText":"剩余 {codex.remaining|未知}"})).unwrap();
        settings.normalize();
        assert_eq!(settings.version, SETTINGS_VERSION);
        assert!(!settings.show_codex_data);
        assert_eq!(settings.surface_style, SurfaceStyle::Frosted);
        assert!(serde_json::to_value(&settings)
            .unwrap()
            .get("codexDataPosition")
            .is_none());
        assert_eq!(settings.placeholder_fallback, "暂无数据");
        assert!(serde_json::to_value(&settings)
            .unwrap()
            .get("codexEnabled")
            .is_none());
        settings.apply(
            serde_json::from_value(
                serde_json::json!({"showCodexData":true,"placeholderFallback":"\u{0}\t未知"}),
            )
            .unwrap(),
        );
        assert!(settings.show_codex_data);
        assert_eq!(settings.placeholder_fallback, "未知");
    }

    #[test]
    fn retired_quota_presets_are_discarded_without_touching_user_templates() {
        for old_position in ["header", "expanded", "customText"] {
            let mut settings: Settings = serde_json::from_value(serde_json::json!({
                "codexDataPosition":old_position,
                "customText":"常驻 {codex.remaining|未知}",
                "peekText":"悬停 {codex.reset}",
                "expandedText":"展开\n{codex.updated}",
                "placeholderFallback":"暂无",
                "backgroundColor":{"r":32,"g":45,"b":61}
            }))
            .unwrap();
            settings.normalize();
            let before = settings.clone();
            settings.apply(
                serde_json::from_value(serde_json::json!({"codexDataPosition":old_position}))
                    .unwrap(),
            );
            assert_eq!(settings, before);
            assert_eq!(
                settings.custom_text,
                "{icon.clock} 常驻 {codex.remaining|未知}{space}{time}"
            );
            assert_eq!(settings.expanded_text, "展开\n{codex.updated}");
            assert!(serde_json::to_value(&settings)
                .unwrap()
                .get("codexDataPosition")
                .is_none());
            let path = temp_path("retired-preset");
            settings.save(&path).unwrap();
            assert_eq!(Settings::load(&path), settings);
            let saved: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert!(saved.get("codexDataPosition").is_none());
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn round_trips_through_disk() {
        let path = temp_path("round-trip");
        let settings = Settings {
            enabled: true,
            anchor: Anchor::BottomCenter,
            scale: 1.25,
            codex_idle_shutdown_seconds: 120,
            ..Settings::default()
        };
        settings.save(&path).expect("save");

        let loaded = Settings::load(&path);
        assert_eq!(loaded, settings);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_missing_file_is_first_run_not_an_error() {
        let path = temp_path("absent");
        let _ = std::fs::remove_file(&path);
        let loaded = Settings::load(&path);
        assert_eq!(loaded, Settings::default());
    }

    #[test]
    fn corrupt_json_falls_back_to_defaults_instead_of_failing_to_start() {
        let path = temp_path("corrupt");
        std::fs::write(&path, b"{ this is not json").expect("write");
        let loaded = Settings::load(&path);
        assert_eq!(loaded, Settings::default());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn hand_edited_out_of_range_values_are_clamped() {
        let mut settings = Settings {
            scale: 9000.0,
            codex_idle_shutdown_seconds: 999_999,
            ..Settings::default()
        };
        settings.normalize();
        assert_eq!(settings.scale, 1.5);
        assert_eq!(settings.codex_idle_shutdown_seconds, 3600);

        let mut settings = Settings {
            scale: -3.0,
            ..Settings::default()
        };
        settings.normalize();
        assert_eq!(settings.scale, 0.75);

        let mut settings = Settings {
            scale: f64::NAN,
            ..Settings::default()
        };
        settings.normalize();
        assert_eq!(
            settings.scale, 1.0,
            "NaN must not survive into window geometry"
        );
    }

    #[test]
    fn a_newer_schema_version_keeps_known_fields() {
        let path = temp_path("future");
        std::fs::write(
            &path,
            br#"{"version":99,"enabled":true,"anchor":"bottomCenter","monitorStrategy":"active",
                 "fullscreenPolicy":"important","scale":1.1,"peekOnHover":false,
                 "codexEnabled":true,"codexIdleShutdownSeconds":60}"#,
        )
        .expect("write");
        let loaded = Settings::load(&path);
        assert_eq!(loaded.version, SETTINGS_VERSION);
        assert!(
            loaded.enabled,
            "a forward-versioned file must not lose the user's choices"
        );
        assert_eq!(loaded.anchor, Anchor::BottomCenter);
        assert_eq!(loaded.monitor_strategy, MonitorStrategy::Active);
        assert_eq!(loaded.fullscreen_policy, FullscreenPolicy::Important);
        assert!(loaded.show_codex_data);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn patch_leaves_unmentioned_fields_alone() {
        let mut settings = Settings {
            anchor: Anchor::BottomCenter,
            show_codex_data: true,
            ..Settings::default()
        };

        settings.apply(SettingsPatch {
            scale: Some(1.2),
            ..SettingsPatch::default()
        });
        assert_eq!(settings.scale, 1.2);
        assert_eq!(
            settings.anchor,
            Anchor::BottomCenter,
            "an unrelated field must survive"
        );
        assert!(settings.show_codex_data);
    }

    #[test]
    fn patch_defaults_every_optional_field() {
        let patch = SettingsPatch::default();
        assert!(patch.enabled.is_none());
        assert!(patch.scale.is_none());

        let mut settings = Settings::default();
        let before = settings.clone();
        settings.apply(SettingsPatch::default());
        assert_eq!(settings, before, "an empty patch must be a no-op");
    }

    #[test]
    fn patch_of_a_corrupt_full_document_reports_which_field_broke() {
        // deny_unknown_fields plus typed fields means a bad enum value is a hard
        // error the operation can report, instead of a silent fallback.
        let error = serde_json::from_str::<SettingsPatch>(r#"{"anchor":"leftEdge"}"#);
        assert!(error.is_err());
        let error = serde_json::from_str::<SettingsPatch>(r#"{"unknownField":1}"#);
        assert!(
            error.is_err(),
            "an unknown field must not be silently ignored"
        );
    }

    #[test]
    fn anchor_direction_drives_the_stack() {
        assert!(Anchor::TopCenter.grows_downward());
        assert!(!Anchor::BottomCenter.grows_downward());
    }

    #[test]
    fn save_is_atomic_and_leaves_no_temporary_behind() {
        let path = temp_path("atomic");
        Settings::default().save(&path).expect("save");
        assert!(path.is_file());
        let leftovers = std::fs::read_dir(path.parent().expect("parent"))
            .expect("read dir")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains("atomic"))
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(leftovers, 0);
        let _ = std::fs::remove_file(&path);
    }
}
