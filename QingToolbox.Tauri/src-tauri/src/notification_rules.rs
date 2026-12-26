//! Only authenticated forwarded notifications have a source_device. No notification
//! titles, message bodies or raw pairing IDs are written to the filter file.
use crate::device_pairing::ForwardedNotification;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

pub fn device(id: &str) -> String {
    format!("{:x}", Sha256::digest(id.as_bytes()))
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn content(item: &ForwardedNotification) -> String {
    let mut h = Sha256::new();
    h.update((item.title.len() as u64).to_le_bytes());
    h.update(&item.title);
    h.update(&item.body);
    format!("{:x}", h.finalize())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Rule {
    source: String,
    app: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    until: Option<u64>,
}
impl Rule {
    fn active(&self) -> bool {
        self.until.map_or(true, |t| t > now())
    }
    fn matches(&self, item: &ForwardedNotification) -> bool {
        item.source_device.as_ref() == Some(&self.source)
            && item.app_name == self.app
            && self.active()
            && self
                .fingerprint
                .as_ref()
                .map_or(true, |hash| *hash == content(item))
    }
}
#[derive(Default)]
pub(crate) struct Filters {
    path: Option<PathBuf>,
    rules: Vec<Rule>,
}
impl Filters {
    pub fn load() -> Self {
        let Some(root) = crate::paths::user_data_root() else {
            return Self::default();
        };
        Self::read(root.join("Devices/notification-filters.json"))
    }
    fn read(path: PathBuf) -> Self {
        let rules = match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(v) => v,
                Err(_) => return Self::default(),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(_) => return Self::default(),
        };
        Self {
            path: Some(path),
            rules,
        }
    }
    pub fn blocks(&self, item: &ForwardedNotification) -> bool {
        item.source_device.is_some() && self.rules.iter().any(|r| r.matches(item))
    }
    fn save(&mut self, mut rules: Vec<Rule>) -> Result<(), &'static str> {
        let path = self.path.as_ref().ok_or("storage")?;
        rules.retain(Rule::active);
        let bytes = serde_json::to_vec_pretty(&rules).map_err(|_| "storage")?;
        fs::create_dir_all(path.parent().ok_or("storage")?).map_err(|_| "storage")?;
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&tmp, bytes)
            .and_then(|_| fs::rename(&tmp, path))
            .map_err(|_| {
                let _ = fs::remove_file(&tmp);
                "storage"
            })?;
        self.rules = rules;
        Ok(())
    }
    pub fn add(&mut self, item: &ForwardedNotification, mode: &str) -> Result<(), &'static str> {
        let source = item.source_device.clone().ok_or("source")?;
        if item.app_name.trim().is_empty() {
            return Err("source");
        }
        let mut next = self.rules.clone();
        let mut rule = Rule {
            source,
            app: item.app_name.clone(),
            fingerprint: None,
            until: None,
        };
        match mode {
            "app" => {}
            "hour" => rule.until = Some(now() + 3600),
            "content" => rule.fingerprint = Some(content(item)),
            _ => return Err("mode"),
        }
        next.retain(|r| {
            r.source != rule.source || r.app != rule.app || r.fingerprint != rule.fingerprint
        });
        next.push(rule);
        self.save(next)
    }
    pub fn manage(&mut self, peer: &str, remove: Option<Rule>) -> Result<Vec<Rule>, &'static str> {
        if self.path.is_none() {
            return Err("storage");
        }
        let source = device(peer);
        if let Some(rule) = remove {
            if rule.source != source {
                return Err("source");
            }
            self.save(self.rules.iter().filter(|r| **r != rule).cloned().collect())?;
        }
        Ok(self
            .rules
            .iter()
            .filter(|r| r.source == source && r.active())
            .cloned()
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn message() -> ForwardedNotification {
        ForwardedNotification {
            id: "item".into(),
            source_device: Some(device("main")),
            device_name: "Phone".into(),
            app_name: "浏览器".into(),
            title: "微信".into(),
            body: "message".into(),
        }
    }
    #[test]
    fn persisted_rules_match_only_sender_and_device() {
        let path =
            std::env::temp_dir().join(format!("qing-popup-rules-{}.json", std::process::id()));
        let mut filters = Filters {
            path: Some(path.clone()),
            rules: vec![],
        };
        let mut n = message();
        filters.add(&n, "content").unwrap();
        assert!(filters.blocks(&n));
        let raw = fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("微信") && !raw.contains("message"));
        n.body.push('!');
        assert!(!filters.blocks(&n));
        filters.add(&n, "app").unwrap();
        let mut loaded = Filters::read(path.clone());
        n.title.clear();
        n.body.clear();
        assert!(loaded.blocks(&n));
        n.source_device = Some(device("other"));
        assert!(!loaded.blocks(&n));
        n.source_device = None;
        assert!(!loaded.blocks(&n));
        assert!(loaded.add(&n, "app").is_err());
        n.source_device = Some(device("main"));
        n.app_name = "微信".into();
        assert!(!loaded.blocks(&n));
        let rule = loaded.manage("main", None).unwrap().pop().unwrap();
        assert!(loaded.manage("other", Some(rule.clone())).is_err());
        loaded.manage("main", Some(rule)).unwrap();
        n.app_name = "浏览器".into();
        assert!(!loaded.blocks(&n));
        loaded.add(&n, "hour").unwrap();
        assert!(loaded.blocks(&n));
        loaded.rules.last_mut().unwrap().until = Some(now());
        assert!(!loaded.blocks(&n));
        fs::remove_file(&path).unwrap();
    }
}
