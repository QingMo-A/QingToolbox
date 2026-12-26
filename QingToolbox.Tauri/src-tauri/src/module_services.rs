//! Identity and lifetime checks shared by all manifest-gated host services.
use crate::{
    module_api::HostCapability, modules::ModuleRecord, runtime::ModuleRuntimeState, CommandError,
    HostState,
};
use std::collections::BTreeSet;
use tauri::{Manager, Url, WebviewWindow};

pub(crate) fn error(code: &'static str, message: &str) -> CommandError {
    CommandError {
        code,
        message: message.into(),
    }
}

#[derive(Clone)]
pub(crate) struct Ticket {
    pub module_id: String,
    pub record: ModuleRecord,
    pub generation: u64,
}
impl Ticket {
    pub fn same_session(&self, after: &Self) -> bool {
        self.module_id == after.module_id
            && self.generation == after.generation
            && self.record.directory == after.record.directory
            && self.record.entry == after.record.entry
            && self.record.web_entry == after.record.web_entry
            && self.record.version == after.record.version
            && self.record.host_capabilities == after.record.host_capabilities
    }
}

fn owns_page(url: &Url, module_id: &str, entry: &str) -> bool {
    let local = match url.scheme() {
        "qmod" => url.host_str() == Some("localhost"),
        "http" | "https" => url.host_str() == Some("qmod.localhost"),
        _ => false,
    };
    if !local || url.port().is_some() || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let Some((id, route)) = crate::web::parse_route(url.path()) else {
        return false;
    };
    id == module_id && crate::web::route_is_allowed(route, entry)
}
fn resident(state: ModuleRuntimeState) -> bool {
    matches!(
        state,
        ModuleRuntimeState::Loaded | ModuleRuntimeState::Running | ModuleRuntimeState::Deactivated
    )
}
fn check_capability(
    capabilities: &BTreeSet<HostCapability>,
    capability: HostCapability,
    loaded: bool,
) -> Result<(), CommandError> {
    if !capabilities.contains(&capability) {
        return Err(error(
            "hostCapabilityNotDeclared",
            "该模块未在身份文件中声明此宿主能力。",
        ));
    }
    if !loaded {
        return Err(error("moduleNotLoaded", "请先加载模块，再调用宿主服务。"));
    }
    Ok(())
}

pub(crate) fn authorize(
    window: &WebviewWindow,
    capability: HostCapability,
    require_visible: bool,
) -> Result<Ticket, CommandError> {
    let module_id = crate::module_id_from_window_label(window.label()).ok_or_else(|| {
        error(
            "moduleWindowUnauthorized",
            "只有模块窗口可以调用模块宿主服务。",
        )
    })?;
    let state = window.app_handle().state::<HostState>();
    let record = state
        .module_index
        .lock()
        .map_err(|_| error("stateUnavailable", "模块索引状态不可用。"))?
        .get(&module_id)
        .cloned()
        .ok_or_else(|| error("moduleNotFound", "模块尚未发现或身份文件无效。"))?;
    let entry = record
        .web_entry
        .as_deref()
        .ok_or_else(|| error("moduleWindowUnauthorized", "该模块未声明 Web 界面。"))?;
    let url = window
        .url()
        .map_err(|_| error("moduleWindowUnauthorized", "模块窗口不可用。"))?;
    if !owns_page(&url, &module_id, entry)
        || (require_visible && !window.is_visible().unwrap_or(false))
    {
        return Err(error(
            "moduleWindowUnauthorized",
            "请求不来自此模块的有效本地界面。",
        ));
    }
    let snapshot = state
        .runtime
        .lock()
        .map_err(|_| error("stateUnavailable", "模块运行状态不可用。"))?
        .snapshot(&module_id);
    check_capability(
        &record.host_capabilities,
        capability,
        resident(snapshot.state),
    )?;
    Ok(Ticket {
        module_id,
        record,
        generation: snapshot.generation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_own_local_documents_may_call_services() {
        for url in [
            "qmod://localhost/demo.module/ui/index.html",
            "http://qmod.localhost/demo.module/ui/index.html",
        ] {
            assert!(owns_page(
                &Url::parse(url).unwrap(),
                "demo.module",
                "ui/index.html"
            ));
        }
        for url in [
            "https://example.com/demo.module/ui/index.html",
            "http://qmod.localhost/other.module/ui/index.html",
            "http://qmod.localhost/demo.module/engine/script.js",
            "http://qmod.localhost:1420/demo.module/ui/index.html",
            "qmod://localhost/demo.module/ui/%2e%2e/index.html",
        ] {
            assert!(!owns_page(
                &Url::parse(url).unwrap(),
                "demo.module",
                "ui/index.html"
            ));
        }
    }
    #[test]
    fn explicit_capabilities_and_residency_are_required() {
        assert_eq!(
            check_capability(&BTreeSet::new(), HostCapability::OpenFiles, true)
                .unwrap_err()
                .code,
            "hostCapabilityNotDeclared"
        );
        let capabilities = BTreeSet::from([HostCapability::OpenFiles]);
        assert!(check_capability(&capabilities, HostCapability::OpenFiles, true).is_ok());
        assert_eq!(
            check_capability(&capabilities, HostCapability::SaveFile, true)
                .unwrap_err()
                .code,
            "hostCapabilityNotDeclared"
        );
        assert_eq!(
            check_capability(&capabilities, HostCapability::OpenFiles, false)
                .unwrap_err()
                .code,
            "moduleNotLoaded"
        );
        assert!(resident(ModuleRuntimeState::Deactivated));
        assert!(!resident(ModuleRuntimeState::Starting));
    }
}
