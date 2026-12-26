use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

/// Compatibility version of the host capabilities exposed to process modules.
/// This is independent of the JSON wire envelope's `protocolVersion` and the
/// package profile string `moduleApiVersion` in qmod.json.
pub const API_VERSION: u32 = 1;

/// Explicit, enforced host services, not the process's advisory permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum HostCapability {
    #[serde(rename = "fileDialog.openFiles")]
    OpenFiles,
    #[serde(rename = "fileDialog.openDirectory")]
    OpenDirectory,
    #[serde(rename = "fileDialog.saveFile")]
    SaveFile,
    #[serde(rename = "notification.show")]
    ShowNotification,
    #[serde(rename = "dialog.show")]
    ShowDialog,
}

pub const HOST_CAPABILITIES: [HostCapability; 5] = [
    HostCapability::OpenFiles,
    HostCapability::OpenDirectory,
    HostCapability::SaveFile,
    HostCapability::ShowNotification,
    HostCapability::ShowDialog,
];

pub fn requested_capabilities(
    value: Option<&Value>,
) -> Result<BTreeSet<HostCapability>, &'static str> {
    let Some(value) = value else {
        return Ok(BTreeSet::new());
    };
    let values = value.as_array().ok_or("hostCapabilitiesInvalid")?;
    if values.len() > 32 {
        return Err("hostCapabilitiesInvalid");
    }
    let mut capabilities = BTreeSet::new();
    for value in values {
        let name = value.as_str().ok_or("hostCapabilitiesInvalid")?;
        let capability = serde_json::from_value::<HostCapability>(Value::String(name.into()))
            .map_err(|_| "hostCapabilityUnsupported")?;
        if !capabilities.insert(capability) {
            return Err("hostCapabilitiesInvalid");
        }
    }
    Ok(capabilities)
}

/// Process modules shipped before `apiVersion` existed used the v1 contract.
/// Keep them loadable; new packages must declare the version explicitly.
pub fn requested_version(value: Option<&Value>) -> Result<u32, &'static str> {
    let Some(value) = value else {
        return Ok(API_VERSION);
    };
    let Some(version) = value.as_u64().and_then(|number| u32::try_from(number).ok()) else {
        return Err("apiVersionInvalid");
    };
    if version == 0 {
        return Err("apiVersionInvalid");
    }
    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_services_require_explicit_unique_known_capabilities() {
        assert!(requested_capabilities(None).unwrap().is_empty());
        assert!(requested_capabilities(Some(&serde_json::json!([])))
            .unwrap()
            .is_empty());
        assert_eq!(
            requested_capabilities(Some(&serde_json::json!(["fileDialog.openFiles"]))),
            Ok(BTreeSet::from([HostCapability::OpenFiles]))
        );
        for value in [
            serde_json::json!(null),
            serde_json::json!("fileDialog.openFiles"),
            serde_json::json!([1]),
            serde_json::json!(["fileDialog.openFiles", "fileDialog.openFiles"]),
        ] {
            assert_eq!(
                requested_capabilities(Some(&value)),
                Err("hostCapabilitiesInvalid")
            );
        }
        assert_eq!(
            requested_capabilities(Some(&serde_json::json!(["filesystem.readAll"]))),
            Err("hostCapabilityUnsupported")
        );
    }

    #[test]
    fn manifest_schema_and_runtime_expose_the_same_service_registry() {
        let schema: Value = serde_json::from_str(include_str!(
            "../../../protocol/module-manifest.tauri.v1.schema.json"
        ))
        .unwrap();
        assert_eq!(
            schema["properties"]["hostCapabilities"]["items"]["enum"],
            serde_json::to_value(HOST_CAPABILITIES).unwrap()
        );
    }

    #[test]
    fn accepts_legacy_absence_and_positive_integers() {
        assert_eq!(requested_version(None), Ok(API_VERSION));
        assert_eq!(requested_version(Some(&serde_json::json!(1))), Ok(1));
        assert_eq!(
            requested_version(Some(&serde_json::json!(0))),
            Err("apiVersionInvalid")
        );
        assert_eq!(
            requested_version(Some(&serde_json::json!(1.0))),
            Err("apiVersionInvalid")
        );
        assert_eq!(
            requested_version(Some(&serde_json::json!("1"))),
            Err("apiVersionInvalid")
        );
        // Refusing a version the host does not implement belongs to the caller,
        // which reports it with its own code and message per call site.
        assert_eq!(requested_version(Some(&serde_json::json!(2))), Ok(2));
    }
}
