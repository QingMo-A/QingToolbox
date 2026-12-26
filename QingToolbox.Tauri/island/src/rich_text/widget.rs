use super::{Serialize, Values};
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Widget {
    pub mode: String,
    pub name: String,
    pub label: String,
    pub percent: Option<u8>,
    pub amount: Option<String>,
    pub stale: bool,
    pub color: u32,
    pub size: u8,
    pub thickness: u8,
    pub center: String,
}
impl Widget {
    pub fn diameter(&self, expanded: bool) -> f64 {
        let max = if expanded { 80 } else { 22 };
        let default = match self.mode.as_str() {
            "icon" => 16,
            "card" if expanded => 54,
            _ => 22,
        };
        if self.size == 0 {
            default as f64
        } else {
            self.size.min(max) as f64
        }
    }
    pub fn card(&self, expanded: bool) -> bool {
        expanded && self.mode == "card"
    }
    pub fn width(&self, expanded: bool) -> f64 {
        let d = self.diameter(expanded);
        if self.card(expanded) {
            (d + 16.).max(72.)
        } else if self.mode == "icon" {
            d + 2.
        } else {
            d + 10.
        }
    }
    pub fn height(&self, expanded: bool) -> f64 {
        self.diameter(expanded) + if self.card(expanded) { 26. } else { 2. }
    }
}
pub fn parse(body: &str, values: &Values) -> Option<Vec<Widget>> {
    let mut parts = body.split('|');
    let (mode, key) = parts.next()?.split_once('.')?;
    let (name, label, color) = match key {
        "codex" | "codex.remaining" => ("codex", "Codex", 0xb69cff),
        "codex.primary.remaining" => ("codex", "Codex 主", 0xb69cff),
        "codex.secondary.remaining" => ("codex", "Codex 次", 0xb69cff),
        "claude" | "claude.remaining" => ("claude", "Claude", 0xffa47d),
        "gemini" | "gemini.remaining" => ("gemini", "Gemini", 0x69ead2),
        "deepseek" | "deepseek.remaining" => ("deepseek", "DeepSeek", 0x65bdf5),
        "devices.battery" => ("phone", "手机", 0x69ead2),
        _ => return None,
    };
    match mode {
        "icon" if key == name => (),
        "ring" | "card" if key != name => (),
        _ => return None,
    }
    let mut item = Widget {
        mode: mode.into(),
        name: name.into(),
        label: label.into(),
        color,
        percent: None,
        amount: None,
        stale: false,
        size: 0,
        thickness: 0,
        center: "auto".into(),
    };
    let mut hide = false;
    let mut custom = false;
    for opt in parts {
        let (k, v) = opt.split_once('=').unwrap_or((opt, "true"));
        match k {
            "color"
                if v.len() == 7
                    && v.starts_with('#')
                    && v[1..].bytes().all(|b| b.is_ascii_hexdigit()) =>
            {
                item.color = u32::from_str_radix(&v[1..], 16).ok()?
            }
            "size" | "thickness" if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) => {
                let n = v.parse::<u8>().ok()?;
                if k == "size" {
                    item.size = n.clamp(12, 80)
                } else {
                    item.thickness = n.clamp(1, 6)
                }
            }
            "center" if matches!(v, "icon" | "percent" | "auto") => item.center = v.into(),
            "label" => {
                item.label = v.chars().take(16).collect();
                custom = true
            }
            "hideEmpty" if matches!(v, "true" | "false") => hide = v == "true",
            _ => return None,
        }
    }
    if mode == "icon" {
        return Some(vec![item]);
    }
    let get = |k: &str| values.get(k).and_then(Option::as_deref);
    let mut result = vec![];
    for i in 0..16 {
        let mut w = item.clone();
        let raw = if name == "phone" {
            if let Some(title) = get(&format!("devices.phone.{i}.name")) {
                if !custom {
                    w.label = title.chars().take(16).collect()
                }
                get(&format!("devices.phone.{i}.battery"))
            } else if i == 0 {
                get(key)
            } else {
                break;
            }
        } else if i == 0 {
            get(key)
        } else {
            break;
        };
        if let Some((n, suffix)) = raw.and_then(|v| v.split_once('%')) {
            if matches!(suffix, "" | "（缓存）" | " 充电中")
                && n.bytes().all(|b| b.is_ascii_digit())
            {
                w.percent = n.parse::<u8>().ok().filter(|n| *n <= 100);
                w.stale = suffix == "（缓存）" && w.percent.is_some();
            }
        }
        if name=="deepseek" {
            if let Some(amount)=get("deepseek.balance") {
                w.stale=amount.ends_with("（缓存）");
                w.amount=Some(amount.trim_end_matches("（缓存）").to_owned());
            }
        }
        if !hide || w.percent.is_some() || w.amount.is_some() {
            result.push(w)
        }
    }
    Some(result)
}
#[test]
fn widgets() {
    let values = Values::from([("codex.remaining".into(), Some("0%（缓存）".into()))]);
    let w = &parse("card.codex.remaining|hideEmpty|color=#123456", &values).unwrap()[0];
    assert_eq!(w.percent, Some(0));
    assert!(w.stale);
    assert_eq!(w.color, 0x123456);
    assert!(parse("ring.claude.remaining|hideEmpty", &values)
        .unwrap()
        .is_empty());
    assert!(parse("ring.codex.remaining|size=-1", &values).is_none());
    assert!(parse("icon.gemini", &values).is_some());
}
