# Changelog

## Unreleased

### Device connection recovery

- Merge all discovery aliases for a paired device and share authenticated address/port preferences between heartbeats, battery and notification delivery. Prioritize targeted address refresh after transport failures without restarting the process-owned discovery session.
- Keep opted-in intimate-device notifications in a bounded, memory-only 60-second queue during brief loss of authenticated presence; resume only after identity verification, and discard on expiry or consent revocation.
- Add privacy-preserving authenticated-endpoint, refresh and waiting diagnostics, with typed connection timeout/refusal/unreachable/reset reasons and regression coverage for port changes and temporary offline recovery.

### Editions

- Added the **Standard** and **Enhanced** editions. The edition is derived from root access rather than chosen: the app is Enhanced only while it holds a root shell, and Standard otherwise. Enhanced is a superset — nothing in Standard needs root.
- Made the edition rise and fall on its own. The shell asks for root at launch and again whenever it returns to the foreground: a grant moves it to Enhanced, and a probe that comes back without uid 0 moves it back to Standard. No manual switch exists in either direction, and detection runs `su` directly instead of looking for the file, because KernelSU and APatch hide `su` from apps they have not granted.
- A root shell counts only when `su -c id` exits cleanly *and* reports uid 0; an exit code alone is not taken as a grant.
- Reserved the `root.*` capability namespace. A module declaring any `root.*` capability needs the Enhanced edition: it is marked as such, cannot be loaded on Standard (checked in the view model as well as on the page), and is unloaded when root goes away. No `root.*` bridge method exists yet.

### Shell layout

- Showed the edition beside the page title on every destination except Settings, where the hero already carries it.
- Dropped the Edition section from Settings: with root handled automatically there is nothing left to press, and the badge already says which edition is running.
- Opened the About card on the product name instead of a tagline, and dropped the "the shell is only a frame" line, leaving the app icon with the author and a tappable repository link.
- Removed the list of every theme name under the appearance row; the row already names the current theme.
- Dropped the one-line explanation under each Settings heading. The label and the rows beneath it already say what the group changes, and the sentence only said it a second time.
- Cut the Home empty state down to the fact itself: the *tap + in the top bar* line and its import button are gone, staying on the Modules page, where the + they describe actually is.
- Centred the empty module state properly. Its content block sat against the card's left edge all along — a `Column` measures to its widest child, so the alignment only ever applied inside a box as narrow as the text. A long body line used to hide it, and trimming that line is what brought it out.
- Made home tiles equal height per row and let the grid widen to three or four columns on landscape, foldable and tablet widths.
- Gave every page one section-heading style and one outer padding, so the content edge no longer shifts when switching tabs.
- Reworked the Devices page: one empty state instead of a "None yet" line under each relationship, the search indicator in the Nearby heading, errors and hints as notice cards, and per-device actions as a labelled **Send file** button with the relationship and removal actions in an overflow menu.
- Removed the duplicate version chip from the About section; the settings hero shows the version beside the edition.
- Made the filled button space an icon from its label the same way in every appearance.

### Debug

- Added a hidden **Debug** section to Settings, unlocked by tapping the app icon in About five times and locked the same way. A hidden gesture toggles rather than only opening, and it announces itself, because an invisible switch that changes nothing visible is indistinguishable from taps that did not land.
- Its state is kept across restarts on purpose: a debug switch that has to be re-earned on every launch is not a switch.
- Gave it one entry, **Send a test notification**, which posts a notification from the shell itself. It is the only way to exercise the shell's own notification path with no second device in the room. The notification uses the monochrome mark, because a small icon is read as an alpha mask and tinted by the status bar — the full-colour adaptive icon arrives as a solid block.
- Declared `POST_NOTIFICATIONS` and ask for it when the row is tapped rather than at launch, so a phone that never opens the Debug section is never asked for it.

## 0.1.1-alpha - 2026-09-29

The Android shell moves from `0.1.0-alpha` to `0.1.1-alpha` (versionCode 2), and this is the first Android build published as a Release. The APK is debug-signed and sideloaded; it is not code-signed and is not submitted to any app store.

### Devices

- Added local-network device discovery. Peers are found over mDNS, and an endpoint resolved from an advertisement must still answer a nonce-bound, non-silent TCP probe before it is listed, so a stale or forged advertisement never reaches the devices page.
- Added pairing. Both sides must show the same eight-digit code and complete a Noise handshake before a relationship exists, and the relationship decides later authorisation rather than acting as a label.
- Added notification forwarding from this device to a paired **Intimate** Windows peer. Notification access is granted by Android's settings and is deliberately **not** implied by pairing; the devices page says so instead of failing silently.
- Wrapped trust records with the Android Keystore before writing them; they are never stored in clear text.
- Made discovery, pairing and forwarding share one process-wide session kept alive by owner reference counting, so the foreground service stays online while the devices page and the transfer page come and go.

### Shell and appearance

- Added the Brushed Metal and Aurora appearances, for seven presets in total.
- Gave the settings page a section structure instead of three bare rows.
- Moved the transfer actions into the top bar and squared off the bars.
- Fixed a light inner rectangle appearing inside gradient buttons: replacing a control's fill with a gradient must also replace the ink, because Material's `onPrimary` only names the ink for a `primary` fill.
- Fixed the crash on launch and the delay when switching destinations.

### Modules

- Added the Android module runtime: `.qmod` packages are imported through the system file picker, verified, and stored in app-private storage. Importing copies a module; it never runs it. Loading, unloading and deleting are separate actions on the module page.
- Added a capability bridge as the only path from a module to Android. A module declares what it needs in its manifest; undeclared calls are refused, and every request to a host other than the module's own package is refused so a module is offline by construction.
- Added the first-party Android module packages — Text Codec, Device Info, QR Code and File Hash — under `android_modules`, with a deterministic packer that signs each archive with a payload digest the shell verifies on import.
- Added search and a loading-state filter (all / loaded / not loaded) to the modules page, and moved importing to a `+` action in the title bar.
- Removed the four built-in module screens and their catalog strings: the shell now ships no tool of its own, matching the desktop host.
- Removed the descriptive filler from the home page, the modules page and the title bar.
- Guarded the module contract with unit tests that read the repository's real `.qmod` packages, so the packer and the importer cannot drift apart.

## 0.2.5-alpha - 2026-08-11

- Added five composable appearance presets with distinct shared-control states across light and dark modes.
- Added searchable system-font selection, managed font-file imports, a cached installed-font catalog, and an explicit refresh action.
- Synchronized font and appearance changes with the native title bar and retained a reliable Restore default action.
- Projected validated module SVG icons into the Vue workspace with safe fallbacks.
- Refined sidebar icon alignment, caption-button interactions, window corners, and floating-badge placement restoration.
- Added a double-confirmed GitHub Actions release hand-off and hardened it for prerelease discovery, clean worktrees, native stderr, and `v`-prefixed tags.
- Updated the installer upgrade gate and obsolete-host cleanup baseline for `v0.2.4-alpha` to `0.2.5-alpha`.

## 0.2.4-alpha - 2026-08-01

- Allowed Windows Restart Manager maintenance shutdowns to bypass the normal close-to-tray preference and run the existing orderly exit pipeline.
- Added a controlled installer force-close fallback for older QingToolbox versions that cannot yet recognize maintenance shutdown messages.
- Expanded installer in-use detection to the Shell, ModuleHost, and StartupMaintenance host executables.

## 0.2.3-alpha - 2026-08-01

- Synchronized the native WPF title bar with the Vue workspace light, dark, and system appearance modes.
- Kept theme notifications constrained to the verified local WebView session without changing Bridge protocol v4.
- Added focused Web and host smoke coverage for title-bar theme notification validation.
- Updated installer cleanup for the published 0.2.2-alpha payload during in-place upgrades.

## 0.2.2-alpha - 2026-07-31

- Enabled the verified Vue workspace for Production while retaining the native WPF workspace as the safe initialization and process-failure fallback.
- Kept Development Diagnostics and verified module-update installation out of the Production Web workspace.
- Preserved the host-owned self-update flow through a Production Vue banner and Settings panel without duplicating installer verification in the Web layer.

## 0.2.1-alpha - 2026-07-31

- Prepared the unpublished 0.2.1-alpha installer-only release candidate and synchronized host version metadata.
- Documented the candidate's safe host update flow, genuine recent-module shortcuts, and starter module set.
- Restored the published `v0.1.0-alpha` installer as the real upgrade baseline; `0.2.0-alpha` remains an unpublished internal Preview 2 target.
- Clarified that TextTools, PowerGuard, and WindowTopmost are separately prepared `.qmod` candidates and are not bundled with the host installer or host Release.

- Updated the native home to show up to five genuinely recent modules with quick Open and Details actions.
- Recent modules on the native home can now load, activate, and open in one explicit launch action.
- Added Production-native discovery of higher official QingToolbox GitHub Releases with SemVer channel selection, installer-only asset validation, conditional caching, and a non-blocking update banner.
- Added explicit Production installer download and SHA256 verification with bounded streaming, cancellation, cache revalidation, and a native ready state.
- Added installed-deployment verification, final installer revalidation, user confirmation, and safe `/SILENT /NORESTART` handoff to the existing Inno Setup in-place upgrade path.
- Retired portable ZIP distribution; future Windows releases publish only the installer and its same-name SHA256 sidecar while retaining audited installer payload generation.
- Fixed host self-update identity checks to fail closed on malformed installation records and replaced installer or checksum assets.

- Localized the Development Web Home, Session Logs, and Diagnostics workspaces in English and Simplified Chinese.
- Localized the Development Web Modules and Running workspaces in English and Simplified Chinese.
- Added reactive English and Simplified Chinese localization to the Development Web shell, navigation, and Quick Open.
- Completed English and Simplified Chinese localization for the Development Web workspace and synchronized localized module metadata after language changes.
- Exposed all host-confirmed lifecycle actions directly on Development Web module cards.
- Added host-confirmed language selection to the Development Web Settings workspace.

- Fixed Development Web module summaries and filters to classify unloaded, deactivated, failed, invalid, and issue-bearing modules consistently.

- Fixed the Development Web module workspaces to preserve last confirmed snapshots and show safe errors during host communication failures.

- Added a Ctrl+K Quick Open palette for navigating the Development Web workspace and opening module details.

- Added a host-confirmed repair action for unhealthy Windows startup registrations in Development Web Settings.
- Added a host-confirmed Launch at login control to the Development Web Settings workspace.
- Improved the Development Web diagnostics workspace with clearer host state, safe checks, and stale-snapshot handling.
- Improved the Development Web session logs workspace with severity summaries, local filtering, and stale-snapshot handling.
- Reorganized the Development Web settings workspace into focused General, Window, Startup, and About sections while preserving existing host-backed settings.
- Added an actionable Development Web home dashboard with module health, running-module previews, and workspace navigation.
- Added fingerprint-bound module startup authorization to the Development Web module details workspace.
- Added a host-confirmed Open action that opens or focuses native module windows from the Development Web workspace.
- Added host-confirmed Deactivate and Unload actions to the Development Web module center and running-module view.
- Added host-confirmed Load and Activate controls to the Development Web module center.
- Enabled the Development Settings workspace to persist the startup presentation preference through the host.
- Enabled the Development Settings workspace to persist the main window close behavior through the host.
- Enabled the Development Settings workspace to persist the Logs navigation preference through the host.
- Added a read-only Settings workspace that projects the current host configuration and mirrors the native Logs navigation preference.
- Added an activated-session, read-only Session Logs workspace backed only by the current in-memory log entries.
- Added a read-only Running workspace that mirrors the native Shell layout and links active modules to their details.
- Added a modern Development Web Shell workspace with Home, collapsible navigation, retained
  diagnostics, local system/light/dark preview, and a focused token-based Qing component foundation.
- Added an activated-session-only `modules.getSnapshot` projection and read-only module list,
  search, state filters, safe details drawer, refresh feedback, loading, empty, and error states.
- Kept the module projection free of paths and lifecycle commands and added focused frontend and C#
  coverage for validation, filtering, repeated refresh, accessible drawer behavior, and bridge gates.

- Upgrade the Development Web Shell to protocol v4 with one-use activation nonces and
  generation-scoped session tokens shared by the Host and Mock state machines.
- Serialize WebView recovery and serve verified Web assets exclusively from a bounded immutable
  memory snapshot with explicit reparse-point rejection.
- Extend repeated-ping, stale-handler, asset TOCTOU, resource-limit, and PowerShell generator tests.

- Require a protocol-v3, generation-scoped activation challenge and nonce-bound ping before the
  Development Web Shell can replace the native recovery workspace.
- Compile the verified Web asset manifest identity into the Shell and reject runtime manifest,
  file-set, file-hash, extra-file, or self-consistent replacement tampering before WebView creation.
- Bind process-failure recovery to Core/Generation/Session and coalesce duplicate stale failures.

- Gate the Development Web Shell on protocol-v2 ready identity, current WebView generation,
  authoritative snapshot, and ping instead of source assignment or raw JSON text matching.
- Add explicit transport disposal, opt-in browser Mock, strict CSP/network denial, deterministic Web
  asset manifests, and package-time integrity checks.
- Add a bounded real Development WebView2 canary and verify non-Mock navigation, trusted ready,
  authoritative snapshot, and ping/pong locally.

- Added a Development-only WebView2 + Vue 3 workspace while preserving native WPF for Production,
  ModuleTest, and initialization/process failure recovery.
- Established Qing Bridge protocol v1 with three read-only commands, C# authoritative snapshots,
  strict local navigation/capability denial, isolated profiles, and explicit mock mode.
- Added deterministic Web/native tests and build, portable, installer, and CI integration without
  committing generated assets or weakening frozen B1/B2.1 gates.

- Closed the ModuleHost publication race with publish-then-observe registration, immediate process
  verification, a state round-trip, single-fire exit cleanup, and deterministic early-exit canaries.
- Made multi-worker suspend/restore exhaustive and unified notification-area and floating-badge
  compensation so the main Shell remains a recovery surface after partial failure.
- Reordered module removal to delete program files before startup authorization and added typed
  complete, program-failure, and authorization-cleanup partial-success outcomes.

- Hardened post-freeze out-of-process host integration with complete response identity checks,
  generation-safe crash cleanup, safe running-module removal, and non-recreating window suspend/restore.
- Rejected partial or unsupported manifest runtime capability declarations during discovery while
  retaining legacy manifest compatibility.
- Extended the real TextTools canary to cover worker-window suspend/restore and unexpected-exit restart.

- Added a manifest-declared hybrid module runtime: collectible in-process services and dedicated
  trusted ModuleHost processes for real WPF views.
- Bound ModuleHost IPC to protocol, nonce, process handle, module/API/tree identity, command
  allowlisting, bounded messages, graceful exit, and process-tree kill fallback.
- Extended the real TextTools canary across distinct v1/v2 processes, real WPF windows, success,
  rollback, RecoveryRequired, trusted tree leases, and Development/ModuleTest profiles.
- Serialized discovery, update, and shutdown maintenance while preserving unrelated module
  execution and rejecting in-process WPF live updates before disk mutation.

- Started B2.1 with a real Shell module-update runtime adapter, per-module recovery gate, deferred cold-start runtime intent, and version-aware ALC diagnostics.
- Added real pinned TextTools Development/ModuleTest commit, rollback, and RecoveryRequired canaries without enabling Production installation.
- Added module-attributed recovery issues so known failures block only their module while unattributed journals fail closed globally.

- Bound every transaction destination to a leased parent handle plus validated relative leaf, including same-handle Journal temp replacement, with no path-move fallback.
- Added bounded secure tree leases, same-read manifest capture, post-snapshot mutation rejection, and immediate exact post-rename verification around the Windows descendant-handle rename constraint.
- Upgraded transaction journals to schema 4 with a strict legacy schema 3 migration path and fail-closed handling for ambiguous shapes and sites.
- Preserved process-local promoted-runtime side-effect knowledge across progress persistence faults and quiesced partial/successful v2 restores from actual runtime state before disk rollback.
- Extended required Windows smoke coverage for destination ancestors, Journal temp replacement, installed/candidate/backup lease races, runtime fault windows, legacy migration, and genuine mid-copy FailFast recovery.
- Marked the Development/ModuleTest-only B1 transaction core Engineering Complete — Frozen; Production lifecycle integration and the TextTools canary remain B2 work.
- Replaced all security-critical transaction directory moves with identity-attested, handle-bound Win32 renames and stable destination-parent leases.
- Split promoted-runtime and previous-runtime recovery progress so pre-commit rollback quiesces v2 before restoring v1 on disk and in memory.
- Added double-pass exact tree snapshots, live lock/journal parent replacement tests, deterministic rename races, post-restore cancellation, and a candidate-copy crash window.
- Bound Development/ModuleTest update transactions to the host-configured Verified Staging attestor, added directory identities to the then-current schema 3 journals, and rejected rogue staging roots.
- Added Windows volume/File-ID ownership across candidate promotion and backup recovery, stable-handle journal I/O, physical LocksRoot binding, and shared no-follow tree traversal.
- Added rogue-root, directory replacement, journal/lock junction, pre-lifecycle reparse, and corrupt-promoted-candidate crash recovery coverage.

## Unreleased

- Preserved installed ownership markers and backups until the committed journal is durable, and made every post-commit cleanup failure non-rollbackable and recoverable.
- Unified staging and transaction locks on crash-recoverable exclusive Windows handles, added stable-handle staging-to-candidate copying, strict tree verification, reserved module identities, and physically isolated roots.
- Isolated strict journals per physical root/environment/module, replaced fixed temp files and recursive deletion, and covered five real copy/promotion/commit crash windows plus hostile ownership and journal cases.
- Added the Development/ModuleTest-only recoverable module update transaction core with strict durable journals, physical-root locks, same-volume candidates, atomic directory promotion, rollback, and crash recovery.
- Added immutable Verified Staging attestations bound to the physical Verified root and official release identity, with exact re-attestation before transaction mutation.
- Added deterministic lifecycle/filesystem failure coverage and a real child-process crash recovery smoke test required by Windows CI.
- Added strict offline `.qmod` validation and environment-isolated atomic Verified Staging without installing, replacing, loading, or activating modules.
- Bound staging work to complete package identity, serialized publication per module/version across service instances, and added strict metadata/tree tamper detection without automatic deletion or overwrite.
- Replaced named staging semaphores with crash-recoverable exclusive file handles, added real child-process contention/crash tests, stable-handle path attestation, Release identity binding, and disposal/capacity scheduling contracts.
- Made the atomic Verified directory move the sole publication commit point: Incoming candidates now pass full stable-handle attestation before the move, while post-commit cancellation and diagnostic lock-marker cleanup cannot rewrite success.
- Linearized caller cancellation with the synchronous Verified move, bound publication locks to the attested physical Staging root, and added distinct unsafe user-module-root configuration failures.
- Added hostile archive, ZIP bomb, manifest identity, concurrency, cancellation, and no-DLL-execution staging smoke coverage.
- Added a lightweight per-session log viewer with persistent, privacy-conscious log files and environment-aware sidebar visibility.

- Prepared the unified 0.2.0-alpha Preview 2 product and installer metadata.
- Added deterministic host payload ownership manifests and exact obsolete-file cleanup inputs.
- Added in-place Preview upgrade, same-version repair, and SemVer downgrade-guard infrastructure.
- Reused validated custom installation directories without `/DIR`, closed the matching old Shell through Restart Manager, and restored it after successful upgrades.
- Honored legal explicit `/DIR` selections over conflicting discovered records while rejecting empty, relative, remote, and protected-root destinations without fallback.
- Revalidated the directory selected by the installer wizard immediately before installation and restored only a Shell running from that final target.
- Prevented missing Task Scheduler entries and failed registration refreshes from escaping the startup-settings command and terminating the Shell.
- Restricted production-AppId installer roundtrip tests to disposable GitHub Actions Windows profiles so local tests cannot overwrite a real uninstall registration.
- Preserved settings, user modules, module data, caches, startup authorizations, and unknown install files across upgrades.

- Serialized startup registration mutations and made rollback cancellation-safe.
- Preserved exact owned Task Scheduler definitions during failed transactions.
- Distinguished startup-test failures from timeouts and cleaned partial test tasks.
- Reported module discovery degradation truthfully and moved authorization hashing off the UI thread.

- Moved activation IPC ahead of settings and service initialization.
- Prevented duplicate preferred and fallback login tasks.
- Added correlated on-demand startup tests based on visible readiness.
- Isolated module discovery from the WPF dispatcher and auxiliary startup failures.

- Fixed root-folder Task Scheduler fallback discovery and execution.
- Made startup registration changes transactional across Task Scheduler, Registry Run and settings.
- Added truthful phase outcomes and durable startup journal flushing.
- Removed owned startup tasks during uninstall and repaired safe path drift after upgrades.

- Added resilient per-user Task Scheduler login startup with registry fallback.
- Moved visible startup presentation ahead of module discovery and restoration.
- Added startup health journaling, repair and test diagnostics.
- Preserved external user disable decisions and least-privilege execution.

- Corrected shared-download cancellation semantics and complete package identity binding.
- Preserved committed verified packages across auxiliary record failures.
- Added transfer inactivity timeout and prevented stale results from attaching after refresh.

- Added verified manual module package downloads with fresh metadata confirmation.
- Added streaming size and SHA256 validation with environment-isolated verified package storage.
- Kept downloaded packages staged only: no extraction, import, installation, or replacement occurs in this phase.

- Selected the highest compatible module release before reporting compatibility blockers.
- Propagated stale index provenance into module results.
- Decoupled cache persistence failures from valid metadata responses.
- Counted only version-matched update results in the UI.

- Serialized automatic and manual update checks and bound results to the checked local module version.
- Replaced split cache files with transactional cache envelopes and refreshed freshness timestamps after HTTP 304 responses.
- Added an explicit maximum-host incompatibility status and rejected encoded metadata path bypasses.

- Added read-only official module update detection with isolated ETag and Last-Modified caches.
- Added module compatibility and availability states without downloading or installing packages.
- Disabled real update checks and cache creation in ModuleTest environments.

- Bound Development and ModuleTest sandboxes to an explicitly validated QingToolbox repository root.

- Hardened local environment parsing, enforced repository-local sandbox layouts, rejected reparse-point escapes, and preserved `WhatIf` during forced Profile resets.

- Added project-local Development and ModuleTest profiles under `.qingtoolbox`.
- Isolated development instances, settings, modules, module data, and activation scopes from Production.
- Prevented sandbox environments from reading or modifying Production login-startup registration and user data.

- Hardened explicit background shutdown so module-window, module-runtime, activation-pipe, badge, and notification-area cleanup failures cannot block final application shutdown.
- Made notification-area initialization transactional and retryable, and observed dispatcher failures without permanently disabling tray actions.
- Preserved suspended module windows when switching directly from the notification area to the floating badge.

- Added a localized Windows notification-area icon with Open, Settings, Floating Badge and Exit actions.
- Added a persisted main-window close preference with an explicit first-close choice and an Ask-again option.
- Unified native close routes, secondary-instance activation, floating-badge exit and tray exit around recoverable window and clean shutdown coordination.
- Kept a visible recovery surface while running and removed the notification icon during clean exit.
- Contained startup cancellation during shutdown and stopped activation pipes before service disposal.
- Acknowledged accepted single-instance messages before UI activation and isolated handler/client failures.
- Enforced strictly bounded pipe reads and kept the server available after malformed or disconnected clients.
- Reduced startup restoration to one final full-payload validation immediately before each module load.
- Localized startup-authorization write failures and preserved authorization counts when cleanup fails.
- Started current-user activation pipes before dependency injection and added bounded retry plus OK/ERROR acknowledgments.
- Made manual activation override pending minimized or floating-badge startup presentation.
- Split discovery, recoverable window presentation and cancellable startup-module restoration.
- Bound startup authorization to a deterministic SHA256 inventory of every module payload file.
- Legacy entry-only authorizations and changed dependencies/resources now require renewed confirmation.
- Startup presentation changes are durably saved or rolled back, and missing authorizations can be cleared.
- Added per-user single-instance activation with a restricted named-pipe protocol.
- Added opt-in HKCU Windows login startup with main-window, minimized and floating-badge presentation modes.
- Added explicit per-module startup authorization bound to manifest and entry-assembly SHA256 fingerprints.
- Startup initialization now loads and activates only matching authorizations without opening module views.
- Changed module files require renewed startup confirmation; Refresh and Import remain discovery-only.
- Uninstall removes QingToolbox's obsolete Run value while preserving settings and module data.
- Added an opt-in 68 DIP desktop floating badge from the MainWindow title bar.
- Preserved the existing Shell, module windows and module runtime state while switching modes.
- Added constrained, persisted badge placement plus localized Open and Exit controls.
- Serialized user settings updates and atomically persisted the complete settings document.
- Prevented language and floating badge position updates from overwriting one another.
- Preserved the selected monitor and monitor-local relative badge position across work-area changes.
- Serialized window-mode transitions and made Enter/Restore races with Exit safe.
- Removed the hidden MainWindow flash during Exit and prevented restoration during session shutdown.
- Changed the floating badge title-bar action to icon-only in compact windows.
- Hardened native maximize-button cancellation for capture loss, deactivation and non-client leave.
- PowerGuard remains a separately distributed `.qmod` on the modules branch and is not bundled with the host release.
- Centralized title-bar metrics and cached DPI-aware maximize-button hit targets.
- Added native icon single/right/double-click arbitration and capability-aware caption buttons.
- Added minimal non-client maximize click handling so `HTMAXBUTTON` executes maximize or restore exactly once.
- Open module windows now refresh localized titles without recreating views or loading assemblies.
- Empty title-bar action slots collapse, and the Shell provides a verified 500 DIP compact layout foundation.
- Replaced native title-bar visuals in the Shell and module host with one reusable, extensible WindowChrome title bar.
- Preserved standard window commands, resize, drag and system-menu behavior.
- Added DPI-aware `HTMAXBUTTON` handling for Windows 11 Snap Layout and an empty future action slot.

## 0.1.0-alpha

### Added

- Modular Shell with discovery-only Refresh/Import, manual lifecycle controls, and explicit fingerprint-bound startup authorization.
- In-process module loader with collectible `AssemblyLoadContext`.
- Module manifest discovery without loading DLLs.
- Module windows.
- Shell localization and module localization.
- Module templates with en-US and zh-CN resources.
- `.qmod` package import preview.
- Separately distributed TextTools, ScreenPin and WindowTopmost preview modules; none are bundled with the host release.
- Per-user Inno Setup installer and uninstaller.
- Start Menu shortcuts and an optional desktop shortcut.
- Uninstall behavior that preserves user modules, module data and settings.
- Localized installer tasks, shortcuts and post-install actions.
- Improved installer product and version metadata.
- Hardened self-contained installer payload validation.
- Windows CI validation for Preview release assets.
- Silent installer roundtrip coverage for uninstall data retention.
- SHA256 verification before uploading short-lived CI artifacts.
- Pinned SHA256 verification for the official Simplified Chinese Inno messages.
- Isolated no-shortcut installer roundtrip logs and failure diagnostics.
- Reusable Preview asset verification and optional CI preflight deduplication.
- Centralized Preview version, runtime, filenames, and artifact metadata.
- Immutable upstream pins for official Actions and Inno localization.
- Machine-readable release manifest with source commit, sizes, and SHA256 hashes.
- Clean-source and origin-synchronization gates for final Preview candidates.
- Schema-v2 release provenance with repository and clean-worktree assertions.
- One-command Preview candidate orchestration and manual release handoff guide.
- First-run empty toolbox onboarding across Home, Modules, and Running pages.
- Direct trusted `.qmod` import guidance and a user module folder shortcut.
- Clear in-product explanation that discovery and refresh do not load module DLLs.
- Successful imports now hand off to the selected module on the Modules page without loading DLLs.
- Empty dashboards no longer show meaningless zero statistics.
- First-run steps now use a constrained equal-width responsive layout.
- Refresh failures preserve the last consistent discovered-module state.
- Official geometric QingToolbox brand mark and nine-frame Windows icon.
- Unified Shell, taskbar, shortcut, settings, and installer branding.
- Standardized the user-visible product name as QingToolbox.

### Known Issues

- This is a Preview release, not a stable release.
- `.qmod` packages are not signed; only import modules from trusted sources.
- ScreenPin geometry, DPI and resize behavior still need refinement.
- Windows SmartScreen may warn because the binaries are unsigned.
