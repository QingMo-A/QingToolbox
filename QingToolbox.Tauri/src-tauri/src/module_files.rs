//! Interactive host services for any validated module, never a module-ID allowlist.
use crate::{
    module_api::HostCapability,
    module_services::{authorize, error},
    CommandError, HostState,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    path::Path,
    sync::{Arc, Mutex},
};
use tauri::{Manager, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, FilePath};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
enum Kind {
    OpenFiles,
    OpenDirectory,
    SaveFile,
}
impl Kind {
    fn capability(self) -> HostCapability {
        match self {
            Self::OpenFiles => HostCapability::OpenFiles,
            Self::OpenDirectory => HostCapability::OpenDirectory,
            Self::SaveFile => HostCapability::SaveFile,
        }
    }
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Filter {
    name: String,
    extensions: Vec<String>,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    kind: Kind,
    title: Option<String>,
    default_path: Option<String>,
    #[serde(default)]
    filters: Vec<Filter>,
    multiple: Option<bool>,
}
impl Request {
    fn validate(&self) -> Result<(), CommandError> {
        let text = |value: &str, limit: usize| {
            !value.trim().is_empty()
                && value.chars().count() <= limit
                && !value.chars().any(char::is_control)
        };
        if self.title.as_ref().is_some_and(|v| !text(v, 160)) || self.filters.len() > 16 {
            return Err(error(
                "fileDialogInvalid",
                "文件选择器的标题或筛选条件无效。",
            ));
        }
        if self.kind != Kind::OpenFiles && self.multiple.is_some()
            || self.kind == Kind::OpenDirectory && !self.filters.is_empty()
        {
            return Err(error(
                "fileDialogInvalid",
                "目录或保存位置选择不支持此参数。",
            ));
        }
        for filter in &self.filters {
            if !text(&filter.name, 80)
                || filter.extensions.is_empty()
                || filter.extensions.len() > 16
                || filter.extensions.iter().any(|v| {
                    v != "*"
                        && (v.is_empty()
                            || v.len() > 16
                            || !v.bytes().all(|c| c.is_ascii_alphanumeric()))
                })
            {
                return Err(error("fileDialogInvalid", "文件扩展名筛选条件无效。"));
            }
        }
        if let Some(path) = &self.default_path {
            let native = Path::new(path);
            let simple_name = self.kind == Kind::SaveFile
                && !path.contains(['/', '\\', ':'])
                && path != "."
                && path != "..";
            if !text(path, 32000) || (!native.is_absolute() && !simple_name) || path.contains("://")
            {
                return Err(error(
                    "fileDialogInvalid",
                    "请选择绝对起始目录，或提供简单的保存文件名。",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct Selection {
    paths: Vec<String>,
}

#[derive(Default)]
pub(crate) struct DialogGate(Arc<Mutex<BTreeSet<String>>>);
struct DialogLease {
    gate: Arc<Mutex<BTreeSet<String>>>,
    owner: String,
}
impl DialogGate {
    fn acquire(&self, owner: &str) -> Result<DialogLease, CommandError> {
        let mut pending = self
            .0
            .lock()
            .map_err(|_| error("stateUnavailable", "文件选择器状态不可用。"))?;
        if pending.contains(owner) || pending.len() >= 4 {
            return Err(error(
                "fileDialogBusy",
                "已有文件选择器正在打开，请先完成或取消选择。",
            ));
        }
        pending.insert(owner.into());
        Ok(DialogLease {
            gate: self.0.clone(),
            owner: owner.into(),
        })
    }
}
impl Drop for DialogLease {
    fn drop(&mut self) {
        if let Ok(mut pending) = self.gate.lock() {
            pending.remove(&self.owner);
        }
    }
}

/// Return only paths confirmed in the native dialog. No file is read or written.
pub(crate) async fn select(
    window: &WebviewWindow,
    value: Value,
) -> Result<Option<Selection>, CommandError> {
    if crate::module_id_from_window_label(window.label()).is_none() {
        return Err(error(
            "moduleWindowUnauthorized",
            "只有模块窗口可以使用模块文件选择接口。",
        ));
    }
    if serde_json::to_vec(&value).map_or(true, |v| v.len() > 65536) {
        return Err(error("fileDialogInvalid", "文件选择参数超过大小限制。"));
    }
    let request: Request = serde_json::from_value(value)
        .map_err(|_| error("fileDialogInvalid", "文件选择参数无效或包含未知字段。"))?;
    // Missing capabilities fail before presenting any native dialog.
    let ticket = authorize(window, request.kind.capability(), true)?;
    request.validate()?;
    let app = window.app_handle();
    let state = app.state::<HostState>();
    let _lease = state.module_file_dialogs.acquire(&ticket.module_id)?;
    let mut builder = app.dialog().file();
    #[cfg(desktop)]
    {
        builder = builder.set_parent(window);
    }
    builder = builder.set_title(request.title.unwrap_or_else(|| {
        match request.kind {
            Kind::OpenFiles => "选择文件",
            Kind::OpenDirectory => "选择目录",
            Kind::SaveFile => "选择保存位置",
        }
        .into()
    }));
    for filter in request.filters {
        builder = builder.add_filter(
            filter.name,
            &filter
                .extensions
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        );
    }
    if let Some(path) = request.default_path {
        if request.kind == Kind::SaveFile {
            let path = Path::new(&path);
            if let Some(name) = path.file_name().and_then(|v| v.to_str()) {
                builder = builder.set_file_name(name);
            }
            if let Some(parent) = path.parent().filter(|v| v.is_absolute()) {
                builder = builder.set_directory(parent);
            }
        } else {
            builder = builder.set_directory(path);
        }
    }
    let (sender, mut receiver) = tauri::async_runtime::channel::<Option<Vec<FilePath>>>(1);
    match request.kind {
        Kind::OpenFiles if request.multiple == Some(true) => builder.pick_files(move |v| {
            let _ = sender.try_send(v);
        }),
        Kind::OpenFiles => builder.pick_file(move |v| {
            let _ = sender.try_send(v.map(|path| vec![path]));
        }),
        #[cfg(desktop)]
        Kind::OpenDirectory => builder.pick_folder(move |v| {
            let _ = sender.try_send(v.map(|path| vec![path]));
        }),
        #[cfg(not(desktop))]
        Kind::OpenDirectory => {
            return Err(error(
                "hostCapabilityUnavailable",
                "此环境暂不支持目录选择。",
            ))
        }
        Kind::SaveFile => builder.save_file(move |v| {
            let _ = sender.try_send(v.map(|path| vec![path]));
        }),
    }
    let result = receiver
        .recv()
        .await
        .ok_or_else(|| error("fileDialogUnavailable", "文件选择器未能返回结果。"))?;
    let current = authorize(window, request.kind.capability(), true)?;
    if !ticket.same_session(&current) {
        return Err(error(
            "fileDialogSessionChanged",
            "模块已卸载、重新加载或被更新，请重新选择文件。",
        ));
    }
    let Some(paths) = result.filter(|paths| !paths.is_empty()) else {
        return Ok(None);
    };
    if paths.len() > 256 {
        return Err(error("fileDialogTooManyFiles", "一次最多选择 256 个文件。"));
    }
    let paths = paths
        .into_iter()
        .map(|value| {
            let path = value.into_path().map_err(|_| {
                error(
                    "fileDialogPathInvalid",
                    "文件选择器未返回本地文件系统路径。",
                )
            })?;
            let text = path
                .to_str()
                .filter(|v| !v.is_empty() && v.len() <= 128000 && !v.contains('\0'))
                .ok_or_else(|| error("fileDialogPathInvalid", "选择的路径无法表示或过长。"))?;
            if !path.is_absolute() {
                return Err(error("fileDialogPathInvalid", "选择的路径必须是绝对路径。"));
            }
            Ok(text.into())
        })
        .collect::<Result<Vec<_>, CommandError>>()?;
    Ok(Some(Selection { paths }))
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn accepts_three_bounded_pickers_and_rejects_ambiguous_options() {
        for value in [
            json!({"kind":"openFiles","multiple":true,"filters":[{"name":"PDF","extensions":["pdf"]}]}),
            json!({"kind":"openDirectory"}),
            json!({"kind":"saveFile","defaultPath":"结果.pdf"}),
        ] {
            serde_json::from_value::<Request>(value)
                .unwrap()
                .validate()
                .unwrap();
        }
        for value in [
            json!({"kind":"openFiles","moduleId":"other.module"}),
            json!({"kind":"openFiles","filters":[{"name":"PDF","extensions":["../pdf"]}]}),
            json!({"kind":"saveFile","multiple":false}),
            json!({"kind":"openDirectory","defaultPath":"../outside"}),
            json!({"kind":"saveFile","title":"bad\u{0}title"}),
            json!({"kind":"openFiles","filters":[{"name":"PDF","extensions":[]}]}),
            json!({"kind":"openFiles","title":"a".repeat(161)}),
        ] {
            assert!(
                serde_json::from_value::<Request>(value).map_or(true, |v| v.validate().is_err())
            );
        }
    }
    #[test]
    fn dialog_leases_are_isolated_and_released_on_error() {
        let gate = DialogGate::default();
        let first = gate.acquire("a").unwrap();
        assert_eq!(gate.acquire("a").err().unwrap().code, "fileDialogBusy");
        let other = gate.acquire("b").unwrap();
        drop(first);
        assert!(gate.acquire("a").is_ok());
        drop(other);
        assert!(gate.acquire("b").is_ok());
    }
}
