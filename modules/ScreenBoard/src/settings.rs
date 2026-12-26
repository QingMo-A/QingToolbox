use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const ACTIONS: &[&str] = &[
    "pen", "line", "curve", "rect", "ellipse", "text", "graph", "select", "eraser", "bucket",
    "undo", "redo", "clear", "pass", "hide",
];

fn default_shortcuts() -> BTreeMap<String, String> {
    [
        ("pen", "B"),
        ("line", "L"),
        ("curve", "C"),
        ("rect", "R"),
        ("ellipse", "O"),
        ("text", "T"),
        ("graph", "F"),
        ("select", "V"),
        ("eraser", "E"),
        ("bucket", "G"),
        ("undo", "Ctrl+Z"),
        ("redo", "Ctrl+Y"),
        ("clear", ""),
        ("pass", "F8"),
        ("hide", ""),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v.into()))
    .collect()
}
fn valid_color(color: &str) -> bool {
    color.len() == 7 && color.starts_with('#') && color[1..].bytes().all(|b| b.is_ascii_hexdigit())
}
fn valid_shortcut(value: &str) -> bool {
    if value.is_empty() {
        return true;
    }
    if [
        "Ctrl+Shift+D",
        "Ctrl+Shift+Z",
        "Ctrl+R",
        "Ctrl+Shift+R",
        "Ctrl+W",
        "Ctrl+F4",
    ]
    .contains(&value)
    {
        return false;
    }
    let key = value.strip_prefix("Ctrl+").unwrap_or(value);
    let key = key.strip_prefix("Shift+").unwrap_or(key);
    (key.len() == 1
        && key
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
        || [
            "Space", "Tab", "F1", "F2", "F3", "F4", "F6", "F7", "F8", "F9", "F10", "F11",
        ]
        .contains(&key)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Settings {
    pub color: String,
    pub width: f64,
    pub font_size: f64,
    pub text: String,
    pub expression: String,
    pub x_min: f64,
    pub x_max: f64,
    pub y_min: f64,
    pub y_max: f64,
    pub grid: bool,
    pub tool: String,
    pub theme: String,
    pub appearance_preset: String,
    pub custom_colors: Vec<String>,
    pub shortcuts: BTreeMap<String, String>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            color: "#3478f6".into(),
            width: 4.0,
            font_size: 30.0,
            text: String::new(),
            expression: "sin(x)".into(),
            x_min: -10.0,
            x_max: 10.0,
            y_min: -5.0,
            y_max: 5.0,
            grid: true,
            tool: "pen".into(),
            theme: "system".into(),
            appearance_preset: "qing-default".into(),
            custom_colors: [
                "#7f1d1d", "#fb7185", "#fb923c", "#fef08a", "#bef264", "#15803d", "#14b8a6",
                "#67e8f9", "#1e40af", "#818cf8", "#d8b4fe", "#f0abfc", "#f5d0a9", "#a16207",
                "#94a3b8", "#475569",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            shortcuts: default_shortcuts(),
        }
    }
}
impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        if !valid_color(&self.color) {
            return Err("颜色须为 #RRGGBB。".into());
        }
        if self.custom_colors.len() > 32 || self.custom_colors.iter().any(|c| !valid_color(c)) {
            return Err("自定义颜色最多保存 32 个，格式须为 #RRGGBB。".into());
        }
        let mut colors = BTreeSet::new();
        if self
            .custom_colors
            .iter()
            .any(|c| !colors.insert(c.to_ascii_lowercase()))
        {
            return Err("自定义颜色不能重复。".into());
        }
        let mut assigned = BTreeSet::new();
        for (action, key) in &self.shortcuts {
            if !ACTIONS.contains(&action.as_str()) || !valid_shortcut(key) {
                return Err("快捷键无效，或与系统/画板保留操作冲突。".into());
            }
            if !key.is_empty() && !assigned.insert(key) {
                return Err("两个功能不能使用同一个快捷键。".into());
            }
        }
        if !self.width.is_finite()
            || !(1.0..=40.0).contains(&self.width)
            || !self.font_size.is_finite()
            || !(10.0..=160.0).contains(&self.font_size)
        {
            return Err("线宽或字号超出范围。".into());
        }
        if self.text.chars().count() > 2000 || self.expression.len() > 256 {
            return Err("文字或函数表达式过长。".into());
        }
        for (lo, hi) in [(self.x_min, self.x_max), (self.y_min, self.y_max)] {
            if !lo.is_finite()
                || !hi.is_finite()
                || lo.abs() > 1e6
                || hi.abs() > 1e6
                || !(0.001..=1e6).contains(&(hi - lo))
            {
                return Err("坐标范围必须有限，且最大值大于最小值。".into());
            }
        }
        if ![
            "pen", "line", "curve", "rect", "ellipse", "text", "graph", "select", "eraser",
            "bucket",
        ]
        .contains(&self.tool.as_str())
        {
            return Err("未知画板工具。".into());
        }
        if !["system", "light", "dark"].contains(&self.theme.as_str())
            || ![
                "qing-default",
                "neon-circuit",
                "greenline",
                "aurora-flow",
                "qing-nova",
            ]
            .contains(&self.appearance_preset.as_str())
        {
            return Err("未知主题。".into());
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_valid() {
        assert!(Settings::default().validate().is_ok());
    }
    #[test]
    fn rejects_nonfinite_and_bad_ranges() {
        let mut s = Settings::default();
        s.width = f64::NAN;
        assert!(s.validate().is_err());
        s.width = 4.;
        s.x_min = s.x_max;
        assert!(s.validate().is_err());
    }
    #[test]
    fn rejects_unbounded_text_and_invalid_color() {
        let mut s = Settings::default();
        s.text = "a".repeat(2001);
        assert!(s.validate().is_err());
        s.text.clear();
        s.color = "#🔴".into();
        assert!(s.validate().is_err());
    }
    #[test]
    fn old_settings_receive_new_defaults() {
        let s: Settings = serde_json::from_str(r##"{"color":"#ff0000","tool":"pen"}"##).unwrap();
        assert_eq!(s.shortcuts.get("bucket").map(String::as_str), Some("G"));
        assert_eq!(s.custom_colors.len(), 16);
        assert!(s.validate().is_ok());
    }
    #[test]
    fn rejects_shortcut_conflicts_and_reserved_keys() {
        for key in [
            "Ctrl+Shift+D",
            "Alt+B",
            "Ctrl+R",
            "Escape",
            "F5",
            "Ctrl+Shift+Z",
            "Ctrl+Ctrl+B",
        ] {
            let mut s = Settings::default();
            s.shortcuts.insert("pen".into(), key.into());
            assert!(s.validate().is_err(), "{key}");
        }
        let mut s = Settings::default();
        s.shortcuts.insert("pen".into(), "L".into());
        assert!(s.validate().is_err());
        s.shortcuts.insert("pen".into(), "Ctrl+Shift+B".into());
        assert!(s.validate().is_ok());
    }
    #[test]
    fn rejects_duplicate_and_unbounded_custom_colors() {
        let mut s = Settings::default();
        s.custom_colors = vec!["#aAbBcC".into(), "#AABBCC".into()];
        assert!(s.validate().is_err());
        s.custom_colors = vec!["#123456".into(); 33];
        assert!(s.validate().is_err());
        s.custom_colors.clear();
        assert!(s.validate().is_ok());
    }
}
