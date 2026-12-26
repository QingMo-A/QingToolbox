# QingToolbox module API v1

`apiVersion` is the compatibility version of the capabilities the Tauri host
offers to an out-of-process module. The current host supports integer version
**1**. New `module.json` and `qmod.json` files must both declare
`"apiVersion": 1`. The host reports its supported value as `apiVersion` in
`get_host_info` and marks an unsupported module invalid during discovery, before
execution. The two package identities must agree; malformed values are rejected.

For older *process-profile* modules installed before this field existed, an
absent `apiVersion` means v1. JSON `null`, strings, zero, and future versions do
not mean v1. The legacy WPF in-process profile is never made compatible by
omitting this field.

## What v1 includes

- The host owns process launch, per-start nonce authentication, load/unload,
  enable/disable, and shutdown. `module.hello.response` must advertise
  `lifecycleVersion: 1`; disabling stops background work without unloading.
- A module may expose only the operations and host-originated events declared
  in its manifest. The host forwards those through `module.invoke` and
  `module.event`, with matching request IDs and bounded payloads.
- The host resolves executable, Web UI, and icon paths from a validated
  manifest. The frontend cannot supply an arbitrary executable or filesystem
  path for the host to run.
- Interactive file selection is a host service requested through the optional
  manifest `hostCapabilities` array, never a per-module Tauri plugin allowlist.
  See [File-selection services](#file-selection-services).
- Modules may request the host's corner information popup and structured
  interactive dialog through `notification.show` and `dialog.show`; see
  [Popup services](#popup-services). These are host-rendered surfaces, not
  arbitrary module HTML running in the main window.
- Module import and update preview the package API version. If it differs from
  the host, the user may cancel or explicitly store the package. A confirmed
  incompatible module remains visible as invalid, but cannot load, enable, or
  execute until a compatible host is available. Other manifest errors cannot
  be bypassed by this confirmation. Without confirmation, an incompatible
  update leaves the installed module intact.

The detailed message shapes and transport rules are in
[`module-protocol.v1.schema.json`](module-protocol.v1.schema.json) and
[`README.md`](README.md); lifecycle behavior is in
[`../docs/TAURI_MODULE_LIFECYCLE.md`](../docs/TAURI_MODULE_LIFECYCLE.md).

This number is **not** the module's release `version`, wire-envelope
`protocolVersion`, lifecycle handshake `lifecycleVersion`, Vue bridge protocol
version, or the legacy qmod package-profile string
`moduleApiVersion: "tauri-process-v1"`. Those values serve different purposes.
Breaking host API changes require a new versioned API document and explicit host
compatibility handling; they must not silently reinterpret v1 modules. Additive,
optional services stay in v1 and are feature-detected using `hostApiCapabilities`.

## File-selection services

This is an **additive API-v1 service**, available in the host build implementing
`module_file_dialog`. Older hosts need a one-time update; later modules using
these services do not require module-ID-specific host changes.

### Identity-file declarations

```json
{
  "apiVersion": 1,
  "hostCapabilities": [
    "fileDialog.openFiles",
    "fileDialog.openDirectory",
    "fileDialog.saveFile"
  ]
}
```

Request only the services actually used. Omission or `[]` grants none. Explicit
`null`, duplicates, non-strings, and unknown capabilities invalidate the module.
The existing `permissions` field describes process behavior for user awareness;
`FileRead` / `FileWrite` **do not imply** any of these host capabilities.

### Shared frontend SDK

```ts
import { selectFiles, selectDirectory, selectSavePath } from '@qingtoolbox/module-ui'

const inputs = await selectFiles({
  title: '选择 PDF', multiple: true,
  filters: [{ name: 'PDF', extensions: ['pdf'] }],
}) // string[] | null, even for single selection
const directory = await selectDirectory({ title: '选择输出目录' }) // string | null
const output = await selectSavePath({
  title: '保存 PDF', defaultPath: 'result.pdf',
  filters: [{ name: 'PDF', extensions: ['pdf'] }],
}) // string | null; this does NOT write a file
```

The SDK probes `get_module_window_context` for `hostApiCapabilities` (services
implemented by this host) and `hostCapabilities` (this manifest's declarations).
An older host receives a clear update-required error before a nonexistent command
is called. These context values are not credentials: the host independently checks
every request. Native selection remains interactive and attached to the requesting
module window; there is no additional grant to background processes or WebView FS.

### Direct command contract

```ts
invoke('module_file_dialog', {
  request: { kind: 'openFiles', title: '选择文件', multiple: true,
    filters: [{ name: '图片', extensions: ['png', 'jpg'] }] },
})
```

`kind` is `openFiles`, `openDirectory`, or `saveFile`. Optional fields:

| Field | Rules |
| --- | --- |
| `title` | Nonempty, at most 160 characters, no control characters |
| `defaultPath` | Absolute starting directory for open; absolute output path or simple filename for save; at most 32,000 characters |
| `multiple` | Boolean, only for `openFiles`; omitted means single selection |
| `filters` | Files/save only; at most 16 filters; name at most 80 characters; 1–16 alphanumeric extensions, or `*` |

Unknown fields, including `moduleId`, are rejected. The JSON request is capped
at 64 KiB. Success returns `{ "paths": ["absolute filesystem path", ...] }`;
single-file, directory, and save pickers return exactly one path. Cancellation
returns `null`; it does not mean failure. Multi-selection is capped at 256 files.
Paths come from the native dialog, not a caller-supplied host read/write request.
The module remains responsible for file validation and actual I/O.

### Authorization and lifecycle

- The caller identity comes from the real Tauri window label, not JSON. Its
  current page must be its own local `qmod` document, and the window must be visible.
- The validated module must be resident (`Loaded`, `Running`, or `Deactivated`).
  Disabling background work does not prohibit a user-initiated file selection.
- The exact requested capability is checked before opening and after returning.
  No fallback from another capability or advisory permission is allowed.
- Each module may open only one picker at a time, with a host-wide maximum of four.
  No runtime/index lock is held while the user interacts with the native picker.
- Unloading/reloading/updating during selection invalidates its result by runtime
  generation and manifest identity checks. Untrusted/foreign windows cannot borrow
  another module's capability. Diagnostics record error codes, not selected paths.

Errors include `hostCapabilityNotDeclared`, `hostCapabilityUnavailable`,
`moduleWindowUnauthorized`, `moduleNotLoaded`, `fileDialogInvalid`,
`fileDialogBusy`, and `fileDialogSessionChanged`.

These are enforced **host-service permissions**, not an OS process sandbox.
An installed module's native executable still runs as the Windows user.

### Compatibility

New PDF (0.1.2) and Qing Convert UIs use this service instead of
`@tauri-apps/plugin-dialog`. The host retains the old, narrowly scoped PDF dialog
plugin capability only for already-published PDF packages, so upgrading the host
does not break an old installed UI. It is not a template for new modules; general
`module-*` windows continue to receive no raw file-dialog plugin permission.

## Popup services

These optional services are additive in API v1. Declare only the ones used:

```json
{ "apiVersion": 1, "hostCapabilities": ["notification.show", "dialog.show"] }
```

### Shared frontend SDK

```ts
import { showNotification, showDialog } from '@qingtoolbox/module-ui'

await showNotification({ title: '处理完成', message: '已转换 3 个文件。' })

const answer = await showDialog({
  title: '修改名称',
  labels: ['输入新名称'],
  inputs: [{ id: 'name', label: '名称', value: '原名称', maxLength: 80 }],
  buttons: [
    { id: 'cancel', label: '取消' },
    { id: 'save', label: '确定', variant: 'primary' },
  ],
})
if (answer?.buttonId === 'save') saveName(answer.values.name)
```

The SDK probes both supported and declared capabilities. Old hosts produce
`hostCapabilityUnavailable`; the Rust host independently verifies each request.
Direct calls use `module_show_notification` / `module_show_dialog` with one
`request` object, exactly as in the examples; there is **no caller module ID**.
This first implementation exposes the services to a module's authenticated Web
surface. It does not add a native-process stdin/stdout host-service RPC or silently
create a hidden UI for headless modules. Modules needing such a transport must not
treat ordinary `module.event` frames as a grant of these capabilities.

### Information popup

`title` is required and nonempty (160 characters); `message` is required
(4,000 characters, newline/tab allowed). Both are plain text. Unknown fields,
including custom source names, HTML handlers and placement overrides, are rejected.
The host inserts the validated module name and a module/ID source badge.

The information popup uses the existing host window settings: corner,
enter/exit motion, duration and dismissal time. Cards share one host stack: the
newest three show in full, older ones wait behind them and count down only once
in view; hovering the stack holds every timer. The shared QInfoPopup component
renders it. Its close, copy, swipe-away and one-time-code copy actions are
host-side conveniences, not callbacks to the module; use `showDialog` for
buttons whose results matter. `{ id: string }` acknowledges enqueueing, not user
receipt or reading. The existing bounded queue may discard older pending messages.
Each module is limited to five notifications per ten seconds. Notifications
require a resident module and its own local document, but the document may be
hidden (e.g. after closing the module UI without unloading it).

### Interactive dialog

The host creates a separate owned window over the requesting module, without
opening the main toolbox panel. It dims and disables the module's window until the
dialog is answered or closed (clicking the dimmed area does not dismiss it), and
Enter in an input answers with the `primary` button when there is one. Its host-provided QModal/QModalInput/QModalLabel/
QButton components follow theme, skin, font and reduced-motion preference.
Source name/ID are host-controlled. Only this host surface may read the request
and submit a result; neither the main page nor another module can do so.

| Field | Rules |
| --- | --- |
| `title` | Required, nonempty, 160 characters |
| `labels` | Optional, up to eight plain-text paragraphs, each 4,000 characters |
| `inputs` | Optional, up to four inputs |
| Input | Unique `id` (1–64 ASCII alphanumeric/underscore/hyphen), nonempty `label` (80 chars), optional `value`, `placeholder` (160 chars), `type` (`text`/`password`), `maxLength` (1–4,096; default 2,048) |
| `buttons` | Required, one to four; unique `id`, nonempty `label` (80 chars), optional `variant` (`primary`/`secondary`/`danger`/`ghost`; default `secondary`) |

Input/title/control labels cannot contain control characters. The JSON request
is capped at 64 KiB; unknown fields are rejected at every object level. No HTML,
links, arbitrary native controls, executable callbacks or host-privileged actions
are accepted. Inputs are supplied only to the requesting module; **do not log
passwords or other sensitive input in module code**. The host logs errors, not
dialog text, notification content or input values.

A button returns `{ buttonId: string, values: Record<string,string> }`, with
exactly the declared input IDs. Close/Escape/owner close or loss of residency
returns `null`. A five-minute timeout rejects with `moduleDialogExpired`.
User-facing dialogs require the module document to be visible. One request per
module and four host-wide are allowed; further requests fail with
`moduleDialogBusy`, not an unbounded queue. No runtime mutex is held while a
user interacts. The host rejects an answer if the runtime generation, package
identity or capability set has changed. UI creation/failure/lifetime cleanup
cannot leave an unresolved request or hand input to a newly loaded process.

Errors additionally include `hostCapabilityNotDeclared`, `moduleNotLoaded`,
`moduleWindowUnauthorized`, `moduleUiInvalid`, `moduleUiResultInvalid`,
`moduleNotificationRateLimited`, `moduleDialogUnavailable`, and
`moduleUiSessionChanged`. Native executables remain unsandboxed; these controls
govern host services, not every operation the Windows user could perform.
