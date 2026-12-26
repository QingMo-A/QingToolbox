package com.qingtoolbox.android

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.AutoAwesome
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.DeleteOutline
import androidx.compose.material.icons.outlined.DevicesOther
import androidx.compose.material.icons.outlined.Extension
import androidx.compose.material.icons.outlined.Palette
import androidx.compose.material.icons.outlined.Tune
import androidx.compose.material.icons.outlined.Home
import androidx.compose.material.icons.outlined.Language
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.Notifications
import androidx.compose.material.icons.automirrored.outlined.ReceiptLong
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.NavHostController
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController

/** Narrowest a home tile may get before the grid drops a column. */
private const val MODULE_TILE_MIN_WIDTH_DP = 170

/**
 * Taps on the app icon in About that unlock the debug section.
 *
 * Hidden rather than listed so ordinary use never runs into it, and counted here rather than
 * in the view model because a missed tap is a gesture problem, not shell state.
 */
private const val DEBUG_MODE_TAP_COUNT = 5

/**
 * Tiles per row on the home grid: two on a phone held upright, more once the window is wide
 * enough (landscape, foldables, tablets) that two tiles would each stretch across half of it.
 */
internal fun moduleGridColumns(screenWidthDp: Int): Int =
    (screenWidthDp / MODULE_TILE_MIN_WIDTH_DP).coerceIn(2, 4)

/** Route pattern of a module's page. The pattern is what the navigation graph reports. */
private const val MODULE_DETAIL_ROUTE = "shell/module/{moduleId}"

private const val MODULE_ID_ARGUMENT = "moduleId"

private fun moduleDetailRoute(id: String): String = "shell/module/$id"

/**
 * Destinations owned by the shell itself.
 *
 * These are the frame — the shell never adds an entry here to ship a feature. Features
 * arrive as imported modules and are rendered by the navigation graph below, so the shell
 * stays a shell.
 */
private sealed class ShellDestination(
    val route: String,
    @StringRes val labelRes: Int,
    val icon: ImageVector,
) {
    data object Home : ShellDestination("shell/home", R.string.nav_home, Icons.Outlined.Home)
    data object Modules : ShellDestination("shell/modules", R.string.nav_modules, Icons.Outlined.Extension)
    data object Devices : ShellDestination("shell/devices", R.string.nav_devices, Icons.Outlined.DevicesOther)
    data object Settings : ShellDestination("shell/settings", R.string.nav_settings, Icons.Outlined.Settings)
}

private val shellDestinations = listOf(
    ShellDestination.Home,
    ShellDestination.Modules,
    ShellDestination.Devices,
    ShellDestination.Settings,
)

/** Where the shell is published. Shown, and opened, from the About card. */
private const val QINGTOOLBOX_REPOSITORY_URL = "https://github.com/QingMo-A/QingToolbox"

@Composable
fun QingToolboxApp(viewModel: QingToolboxViewModel, offerTap: Int = 0) {
    val uiState by viewModel.uiState.collectAsStateWithLifecycle()

    QingToolboxTheme(appearance = uiState.appearance) {
        var desktopPeer by remember { mutableStateOf<PairedDevice?>(null) }
        androidx.compose.foundation.layout.Box(Modifier.fillMaxSize()) {
            QingToolboxShell(viewModel, uiState, offerTap) { desktopPeer = it }
            desktopPeer?.let { peer ->
                val context = LocalContext.current
                val session = remember(context) { DeviceDiscoverySessionStore.get(context) }
                DesktopPanel(peer, session) { desktopPeer = null }
            }
        }
    }
}

@Composable
private fun QingToolboxShell(
    viewModel: QingToolboxViewModel,
    uiState: QingToolboxUiState,
    offerTap: Int,
    openDesktop: (PairedDevice) -> Unit,
) {
    val navController = rememberNavController()
    val context = LocalContext.current
    val transferSession = remember(context) { QingTransferProcessSessionStore.get(context) }
    val incomingTransfer by transferSession.connection.incomingOffer.collectAsStateWithLifecycle()
    val appOpenRequest by DeviceCommands.openRequests.collectAsStateWithLifecycle()
    val apkPrompt by DeviceApkInstall.prompts.collectAsStateWithLifecycle()
    val fileProgress by transferSession.connection.progress.collectAsStateWithLifecycle()
    val backStackEntry by navController.currentBackStackEntryAsState()
    val currentRoute = backStackEntry?.destination?.route
    val openModuleId = backStackEntry?.arguments?.getString(MODULE_ID_ARGUMENT)
    val openModule = viewModel.moduleFor(openModuleId)
    val currentShell = shellDestinations.firstOrNull { it.route == currentRoute }
        ?: ShellDestination.Home
    // A module is a payload of the shell, so opening one keeps the Modules entry selected.
    val selectedShell = if (openModuleId != null) ShellDestination.Modules else currentShell
    val languageTag = currentLanguageTag()
    val snackbarHostState = remember { SnackbarHostState() }
    val importLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) viewModel.importModule(uri)
    }

    LaunchedEffect(incomingTransfer,offerTap) {
        if (incomingTransfer != null && currentRoute != ShellDestination.Devices.route) {
            navigateTo(navController, ShellDestination.Devices.route)
        }
    }

    val moduleThemeCss = rememberMobileModuleThemeCss()
    LaunchedEffect(moduleThemeCss) { viewModel.runtime.updateTheme(moduleThemeCss) }


    uiState.message?.let { message ->
        LaunchedEffect(message.token) {
            snackbarHostState.showSnackbar(message.text)
            viewModel.consumeMessage(message.token)
        }
    }

    when (val prompt = apkPrompt) {
        is DeviceApkInstall.Prompt.Receive -> {
            val apk = prompt.request.apk
            val size = android.text.format.Formatter.formatFileSize(context, apk.size.toLong())
            var needsPermission by remember(prompt) { mutableStateOf(!context.packageManager.canRequestPackageInstalls()) }
            LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
                needsPermission = !context.packageManager.canRequestPackageInstalls()
            }
            AlertDialog(
                onDismissRequest = { DeviceApkInstall.decideReceipt(context, prompt, false) },
                title = { Text(stringResource(R.string.device_command_apk_title)) },
                text = {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(stringResource(R.string.device_command_apk_body, prompt.request.peer, apk.name, size))
                        if (needsPermission) Text(stringResource(R.string.device_command_apk_permission_help))
                    }
                },
                confirmButton = {
                    TextButton(onClick = {
                        if (context.packageManager.canRequestPackageInstalls()) {
                            DeviceApkInstall.decideReceipt(context, prompt, true)
                        } else {
                            runCatching {
                                context.startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                                    Uri.parse("package:${context.packageName}")))
                            }.onFailure { DeviceApkInstall.decideReceipt(context, prompt, true) }
                        }
                    }) {
                        Text(stringResource(if (needsPermission) R.string.device_command_apk_permission
                            else R.string.device_command_apk_receive))
                    }
                },
                dismissButton = {
                    TextButton(onClick = { DeviceApkInstall.decideReceipt(context, prompt, false) }) {
                        Text(stringResource(R.string.qing_transfer_reject))
                    }
                },
            )
        }
        is DeviceApkInstall.Prompt.Confirm -> if (prompt.request.automatic) {
            // Never start an activity from a background receiver. A notification tap resumes this UI.
            LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
                DeviceApkInstall.confirm(context, prompt, true)
            }
        } else AlertDialog(
            onDismissRequest = { DeviceApkInstall.confirm(context, prompt, false) },
            title = { Text(stringResource(R.string.device_command_apk_ready_title)) },
            text = { Text(stringResource(R.string.device_command_apk_ready_body, prompt.request.apk.name)) },
            confirmButton = {
                TextButton(onClick = { DeviceApkInstall.confirm(context, prompt, true) }) {
                    Text(stringResource(R.string.device_command_apk_system_confirm))
                }
            },
            dismissButton = {
                TextButton(onClick = { DeviceApkInstall.confirm(context, prompt, false) }) {
                    Text(stringResource(R.string.qing_transfer_reject))
                }
            },
        )
        null -> Unit
    }
    val remoteSession by RemoteControl.session.collectAsStateWithLifecycle()
    val remoteActive = remoteSession?.approved?.collectAsStateWithLifecycle()?.value == true
    val controlling = remoteSession?.controlling?.collectAsStateWithLifecycle()?.value == true
    var showRemote by remember(remoteSession) { mutableStateOf(false) }
    val manualReason = remoteSession?.manual?.collectAsStateWithLifecycle()?.value
    remoteSession?.takeIf { (!remoteActive && manualReason != null) || showRemote }?.let { request ->
        val canEnable = uiState.rootAccess == RootAccessState.GRANTED && request.mayRequestWifi && RemoteControl.wifiOff(context)
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { if (remoteActive) showRemote = false },
            title = { Text(if (remoteActive) "远程控制 · ${request.name}" else "允许远程控制？") },
            text = { Text(if (remoteActive) (if (controlling) "对方可查看并操作屏幕。本次连接不设时限，关闭此面板不会断开。" else "已授权，正在等待无线调试连接。")
                else (when (manualReason) {
                    RemoteGate.LOCKED -> "收到请求时手机已锁屏，本次需确认。\n"
                    RemoteGate.WIFI -> "未检测到无线调试开启，本次需确认。\n"
                    RemoteGate.NOTIFICATIONS -> "无法显示远控状态通知，本次需确认。\n"
                    else -> ""
                }) + "${request.name} 请求查看屏幕并操作手机。仅允许可信电脑。30 秒内未确认将拒绝。" +
                    if (canEnable) "同意将使用 Root 临时开启系统无线调试，其他已获 ADB 授权的电脑也可能连接。会话结束时尝试关闭。" else "如未连接，请在无线调试设置中配对。") },
            confirmButton = {
                androidx.compose.material3.TextButton(onClick = {
                    if (remoteActive) request.stop() else {
                        request.temporaryWifi = canEnable
                        request.decision.complete(true)
                    }
                }) {
                    Text(if (remoteActive) "结束控制" else if (canEnable) "临时开启并允许本次" else "仅允许本次")
                }
            },
            dismissButton = {
                if (!remoteActive) androidx.compose.material3.TextButton(onClick = { request.stop() }) { Text("拒绝") }
                else androidx.compose.material3.TextButton(onClick = {
                    runCatching { context.startActivity(android.content.Intent(android.provider.Settings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS)) }
                }) { Text("无线调试设置") }
            },
        )
    }
    appOpenRequest?.takeIf { apkPrompt == null && (remoteSession == null || remoteActive && !showRemote) }?.let { request ->
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { DeviceCommands.decideOpen(context, request, false) },
            title = { Text(stringResource(R.string.device_command_open_title)) },
            text = { Text(stringResource(R.string.device_command_open_body, request.peerName, request.packageName)) },
            confirmButton = {
                androidx.compose.material3.TextButton(onClick = { DeviceCommands.decideOpen(context, request, true) }) {
                    Text(stringResource(R.string.device_command_open_confirm))
                }
            },
            dismissButton = {
                androidx.compose.material3.TextButton(onClick = { DeviceCommands.decideOpen(context, request, false) }) {
                    Text(stringResource(R.string.qing_transfer_reject))
                }
            },
        )
    }
    // Receive progress is process-wide and remains visible on any foreground page.
    fileProgress?.takeIf { it.receiving }?.let {
        QingTransferProgressDialog(it, transferSession.connection::cancelTransfer)
    }
    Scaffold(
        topBar = {
            QingTopAppBar(
                navigationIcon = if (openModuleId != null) {
                    {
                        IconButton(onClick = { navController.popBackStack() }) {
                            Icon(
                                imageVector = Icons.AutoMirrored.Outlined.ArrowBack,
                                contentDescription = stringResource(R.string.back),
                            )
                        }
                    }
                } else {
                    null
                },
                title = {
                    val moduleTitle = openModule?.displayName(languageTag) ?: openModuleId
                    if (moduleTitle != null) {
                        Text(
                            text = moduleTitle,
                            style = MaterialTheme.typography.titleLarge,
                            fontWeight = FontWeight.SemiBold,
                        )
                    } else {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Text(
                                text = stringResource(currentShell.labelRes),
                                style = MaterialTheme.typography.titleLarge,
                                fontWeight = FontWeight.SemiBold,
                            )
                            // Settings names the edition beside the version in its own hero, so
                            // the title row leaves it out there rather than showing one pill twice.
                            if (currentShell != ShellDestination.Settings) {
                                QingEditionBadge(edition = uiState.edition, compact = true)
                            }
                        }
                    }
                },
                actions = {
                    if (remoteActive) {
                        androidx.compose.material3.FilledTonalButton(
                            onClick = { showRemote = true },
                            modifier = Modifier.padding(end = 6.dp),
                            contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 10.dp),
                            colors = androidx.compose.material3.ButtonDefaults.filledTonalButtonColors(
                                containerColor = MaterialTheme.colorScheme.errorContainer,
                                contentColor = MaterialTheme.colorScheme.onErrorContainer),
                        ) {
                            val name = remoteSession?.name.orEmpty()
                            Text((if (controlling) "● 受控于 " else "连接中 · ") + name.take(10) + if (name.length > 10) "…" else "",
                                style = MaterialTheme.typography.labelMedium, maxLines = 1)
                        }
                    }
                    if (currentShell == ShellDestination.Modules && openModuleId == null) {
                            if (uiState.busy) {
                                CircularProgressIndicator(
                                    modifier = Modifier
                                        .padding(horizontal = 14.dp)
                                        .size(20.dp),
                                    strokeWidth = 2.dp,
                                )
                            } else {
                                IconButton(onClick = { importLauncher.launch(arrayOf("*/*")) }) {
                                    Icon(
                                        imageVector = Icons.Outlined.Add,
                                        contentDescription = stringResource(R.string.modules_import_action),
                                    )
                                }
                            }
                    }
                },
            )
        },
        bottomBar = {
            QingNavigationBar {
                shellDestinations.forEach { destination ->
                    QingNavigationBarItem(
                        selected = selectedShell.route == destination.route,
                        onClick = { navigateTo(navController, destination.route) },
                        icon = { Icon(destination.icon, contentDescription = null) },
                        label = { Text(stringResource(destination.labelRes)) },
                    )
                }
            }
        },
        snackbarHost = { SnackbarHost(snackbarHostState) },
        containerColor = MaterialTheme.colorScheme.background,
    ) { innerPadding ->
        NavHost(
            navController = navController,
            startDestination = ShellDestination.Home.route,
            // No transition between shell destinations. A cross-fade keeps the outgoing
            // screen composed for its whole duration, so a tab tap leaves the previous
            // page visible underneath the new one instead of replacing it.
            //
            // The start destination must stay a `String` here. NavHost has overloads taking
            // `String` and `Any`; the `Any` one wants a KClass-registered graph and throws
            // "Cannot find startDestination kotlin.String from NavGraph" when handed a
            // route-based one. Wrapping this argument in anything that erases its static
            // type silently selects the wrong overload.
            enterTransition = { ShellEnterTransition },
            exitTransition = { ShellExitTransition },
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding),
        ) {
            composable(ShellDestination.Home.route) {
                val state by viewModel.uiState.collectAsStateWithLifecycle()
                HomeScreen(
                    modules = state.modules,
                    loadedIds = state.loadedIds,
                    rootAccess = state.rootAccess,
                    onModuleClick = { module -> navigateTo(navController, moduleDetailRoute(module.id)) },
                    onManageModules = { navigateTo(navController, ShellDestination.Modules.route) },
                )
            }
            composable(ShellDestination.Modules.route) {
                val state by viewModel.uiState.collectAsStateWithLifecycle()
                ModulesScreen(
                    enhanced = state.edition == ToolboxEdition.ENHANCED,
                    modules = state.modules,
                    loadedIds = state.loadedIds,
                    query = state.query,
                    filter = state.filter,
                    onQueryChange = viewModel::setQuery,
                    onFilterChange = viewModel::setFilter,
                    onModuleClick = { module -> navigateTo(navController, moduleDetailRoute(module.id)) },
                    onImportClick = { importLauncher.launch(arrayOf("*/*")) },
                )
            }
            // The module page reads the module from its own route argument and the state
            // from the shell, so the navigation graph never captures a changing value.
            composable(MODULE_DETAIL_ROUTE) { entry ->
                val state by viewModel.uiState.collectAsStateWithLifecycle()
                val module = state.modules.firstOrNull { it.id == entry.arguments?.getString(MODULE_ID_ARGUMENT) }
                if (module != null) {
                    val loaded = module.id in state.loadedIds
                    ModuleDetailScreen(
                        module = module,
                        loaded = loaded,
                        edition = state.edition,
                        session = if (loaded) viewModel.runtime.sessionFor(module.id) else null,
                        onLoad = { viewModel.loadModule(module.id) },
                        onUnload = { viewModel.unloadModule(module.id) },
                        onDelete = { viewModel.deleteModule(module.id) },
                        onOpenSettings = { navigateTo(navController, ShellDestination.Settings.route) },
                    )
                }
            }
            // Device connectivity stays on the shell: it is core plumbing shared with the
            // desktop host rather than an installable module.
            composable(ShellDestination.Devices.route) {
                DeviceHubScreen(openDesktop)
            }
            composable(ShellDestination.Settings.route) {
                val state by viewModel.uiState.collectAsStateWithLifecycle()
                SettingsScreen(
                    currentAppearance = state.appearance,
                    rootAccess = state.rootAccess,
                    debugMode = state.debugMode,
                    onAppearanceSelected = viewModel::selectAppearance,
                    onToggleDebugMode = viewModel::toggleDebugMode,
                    onSendDebugNotification = viewModel::sendDebugNotification,
                )
            }
        }
    }
}

private fun navigateTo(navController: NavHostController, route: String) {
    navController.navigate(route) {
        popUpTo(navController.graph.startDestinationId) {
            saveState = true
        }
        launchSingleTop = true
        restoreState = true
    }
}

@Composable
private fun currentLanguageTag(): String {
    val locale = LocalConfiguration.current.locales[0]
    return locale.toLanguageTag()
}

@Composable
private fun HomeScreen(
    modules: List<InstalledMobileModule>,
    loadedIds: Set<String>,
    rootAccess: RootAccessState,
    onModuleClick: (InstalledMobileModule) -> Unit,
    onManageModules: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val languageTag = currentLanguageTag()
    val heroContentColor = LocalQingAppearance.current.contentColorOnAccent()
    val edition = rootAccess.edition
    val columns = moduleGridColumns(LocalConfiguration.current.screenWidthDp)
    val moduleRows = remember(modules, columns) { modules.chunked(columns) }
    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = QingScreenPadding,
        verticalArrangement = Arrangement.spacedBy(QingSectionGap),
    ) {
        item {
            QingHeroCard(modifier = Modifier.fillMaxWidth()) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    QingIconSurface(
                        modifier = Modifier.size(56.dp),
                        usePrimaryBrush = true,
                        containerColor = MaterialTheme.colorScheme.primary,
                    ) {
                        Icon(
                            imageVector = Icons.Outlined.AutoAwesome,
                            contentDescription = null,
                            // Sits on the gradient like the headline beside it, so it takes
                            // the same ink rather than `onPrimary`.
                            tint = heroContentColor,
                        )
                    }
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = "QingToolbox",
                            style = MaterialTheme.typography.headlineSmall,
                            fontWeight = FontWeight.SemiBold,
                            color = heroContentColor,
                        )
                        Spacer(Modifier.height(4.dp))
                        Text(
                            text = stringResource(
                                R.string.home_summary,
                                BuildConfig.VERSION_NAME,
                                modules.size,
                                modules.count { it.id in loadedIds },
                            ),
                            style = MaterialTheme.typography.labelMedium,
                            color = heroContentColor,
                        )
                    }
                }
            }
        }
        item {
            QingSectionHeader(
                title = stringResource(R.string.nav_modules),
                trailing = if (modules.isNotEmpty()) {
                    { TextButton(onClick = onManageModules) { Text(stringResource(R.string.home_modules_manage)) } }
                } else {
                    null
                },
            )
        }
        items(moduleRows) { row ->
            // Intrinsic height lets every tile in a row stretch to the tallest one, so a tile
            // carrying an edition badge does not leave its neighbour short.
            Row(
                modifier = Modifier.height(IntrinsicSize.Min),
                horizontalArrangement = Arrangement.spacedBy(QingSectionGap),
            ) {
                row.forEach { module ->
                    ModuleTile(
                        module = module,
                        loaded = module.id in loadedIds,
                        locked = !edition.allows(module.requiredEdition),
                        languageTag = languageTag,
                        onClick = { onModuleClick(module) },
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight(),
                    )
                }
                // Keeps a short last row aligned with the grid columns above it.
                repeat(columns - row.size) {
                    Spacer(Modifier.weight(1f))
                }
            }
        }
        if (modules.isEmpty()) {
            item {
                // Home states the fact only, directly under the heading it belongs to. The
                // import hint and its button live on the Modules page, where the + that does
                // the importing actually is.
                ModuleEmptyCard(title = stringResource(R.string.modules_empty_title))
            }
        }
    }
}

/** The module list, with the one search box and the loading-state filter above it. */
@Composable
private fun ModulesScreen(
    enhanced: Boolean,
    modules: List<InstalledMobileModule>,
    loadedIds: Set<String>,
    query: String,
    filter: MobileModuleFilter,
    onQueryChange: (String) -> Unit,
    onFilterChange: (MobileModuleFilter) -> Unit,
    onModuleClick: (InstalledMobileModule) -> Unit,
    onImportClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val languageTag = currentLanguageTag()
    val visible = remember(modules, query, filter, loadedIds, languageTag) {
        MobileModuleQuery.apply(modules, query, filter, loadedIds, languageTag)
    }
    val counts = remember(modules, loadedIds) {
        mapOf(
            MobileModuleFilter.ALL to modules.size,
            MobileModuleFilter.LOADED to modules.count { it.id in loadedIds },
            MobileModuleFilter.NOT_LOADED to modules.count { it.id !in loadedIds },
        )
    }

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = QingScreenPadding,
        verticalArrangement = Arrangement.spacedBy(QingSectionGap),
    ) {
        item { ModuleSearchField(value = query, onValueChange = onQueryChange) }
        if (filter == MobileModuleFilter.ALL && "小黑盒每日签到H币".contains(query.trim(), ignoreCase = true)) {
            item(key = "builtin:heybox") { HeyboxCard(enhanced) }
        }
        item {
            ModuleFilterRow(
                selected = filter,
                counts = counts,
                onSelect = onFilterChange,
            )
        }
        if (visible.isEmpty()) {
            item {
                if (modules.isEmpty()) {
                    ModuleEmptyCard(
                        title = stringResource(R.string.modules_empty_title),
                        body = stringResource(R.string.modules_empty_body),
                        actionLabel = stringResource(R.string.modules_import_action),
                        onAction = onImportClick,
                    )
                } else {
                    ModuleEmptyCard(
                        title = stringResource(R.string.modules_no_match_title),
                        body = stringResource(R.string.modules_no_match_body),
                    )
                }
            }
        } else {
            items(visible, key = { it.id }) { module ->
                ModuleListRow(
                    module = module,
                    loaded = module.id in loadedIds,
                    languageTag = languageTag,
                    onClick = { onModuleClick(module) },
                )
            }
        }
    }
}

/**
 * One module's page.
 *
 * An unloaded module shows what it declares — version, id, size, the capabilities it will
 * ask for — and offers to load or delete it. A loaded module replaces that explanation with
 * the module itself, and keeps a compact action bar so it can still be unloaded or removed.
 */
@Composable
private fun ModuleDetailScreen(
    module: InstalledMobileModule,
    loaded: Boolean,
    edition: ToolboxEdition,
    session: MobileModuleSession?,
    onLoad: () -> Unit,
    onUnload: () -> Unit,
    onDelete: () -> Unit,
    onOpenSettings: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val languageTag = currentLanguageTag()
    val needsEnhanced = module.requiredEdition == ToolboxEdition.ENHANCED
    val locked = !edition.allows(module.requiredEdition)
    var confirmDelete by remember(module.id) { mutableStateOf(false) }

    if (loaded && session != null) {
        Column(modifier = modifier.fillMaxSize()) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 10.dp),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                ModuleGlyph(module = module, size = 34.dp)
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = module.displayName(languageTag),
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                    )
                    Text(
                        text = stringResource(R.string.modules_version_line, module.version),
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                TextButton(onClick = onUnload) {
                    Text(stringResource(R.string.modules_unload))
                }
                IconButton(onClick = { confirmDelete = true }) {
                    Icon(
                        imageVector = Icons.Outlined.DeleteOutline,
                        contentDescription = stringResource(R.string.modules_delete),
                        tint = MaterialTheme.colorScheme.error,
                    )
                }
            }
            ModuleHairline()
            MobileModuleWebView(
                session = session,
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f),
            )
        }
    } else {
        LazyColumn(
            modifier = modifier.fillMaxSize(),
            contentPadding = QingScreenPadding,
            verticalArrangement = Arrangement.spacedBy(QingSectionGap),
        ) {
            item {
                QingCard(modifier = Modifier.fillMaxWidth()) {
                    Column(modifier = Modifier.padding(18.dp)) {
                        Row(
                            horizontalArrangement = Arrangement.spacedBy(14.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            ModuleGlyph(module = module, size = 52.dp)
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    text = module.displayName(languageTag),
                                    style = MaterialTheme.typography.titleLarge,
                                    fontWeight = FontWeight.SemiBold,
                                )
                                Spacer(Modifier.height(4.dp))
                                Row(
                                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    ModuleLoadChip(loaded = false)
                                    if (needsEnhanced) {
                                        QingEditionBadge(edition = ToolboxEdition.ENHANCED, compact = true)
                                    }
                                }
                            }
                        }
                        val description = module.description(languageTag)
                        if (description.isNotBlank()) {
                            Spacer(Modifier.height(12.dp))
                            Text(
                                text = description,
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                }
            }
            if (locked) {
                item {
                    QingNoticeCard(
                        icon = Icons.Outlined.Lock,
                        title = stringResource(R.string.modules_enhanced_required_title),
                        body = stringResource(R.string.modules_enhanced_required_body),
                        tone = QingNoticeTone.ROOT,
                        actionLabel = stringResource(R.string.modules_open_settings),
                        onAction = onOpenSettings,
                    )
                }
            }
            item {
                QingCard(modifier = Modifier.fillMaxWidth()) {
                    Column(modifier = Modifier.padding(horizontal = 18.dp, vertical = 10.dp)) {
                        ModuleDetailRow(
                            label = stringResource(R.string.modules_detail_id),
                            value = module.id,
                        )
                        ModuleHairline()
                        ModuleDetailRow(
                            label = stringResource(R.string.modules_detail_version),
                            value = module.version,
                        )
                        ModuleHairline()
                        ModuleDetailRow(
                            label = stringResource(R.string.modules_detail_size),
                            value = formatModuleSize(module.sizeBytes),
                        )
                        ModuleHairline()
                        ModuleDetailRow(
                            label = stringResource(R.string.modules_detail_runtime),
                            value = stringResource(R.string.modules_runtime_web),
                        )
                    }
                }
            }
            item { QingSectionHeader(title = stringResource(R.string.modules_detail_capabilities)) }
            item {
                QingCard(modifier = Modifier.fillMaxWidth()) {
                    Column(modifier = Modifier.padding(18.dp)) {
                        ModuleCapabilityRow(capabilities = module.manifest.capabilities)
                    }
                }
            }
            item {
                QingPrimaryButton(
                    onClick = onLoad,
                    modifier = Modifier.fillMaxWidth(),
                    enabled = !locked,
                ) {
                    Text(stringResource(R.string.modules_load))
                }
            }
            item {
                QingSecondaryButton(
                    onClick = { confirmDelete = true },
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Icon(
                        imageVector = Icons.Outlined.DeleteOutline,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.error,
                        modifier = Modifier.size(18.dp),
                    )
                    Spacer(Modifier.size(8.dp))
                    Text(
                        text = stringResource(R.string.modules_delete),
                        color = MaterialTheme.colorScheme.error,
                    )
                }
            }
        }
    }

    if (confirmDelete) {
        AlertDialog(
            onDismissRequest = { confirmDelete = false },
            title = { Text(stringResource(R.string.modules_delete_title)) },
            text = {
                Text(
                    stringResource(
                        R.string.modules_delete_body,
                        module.displayName(languageTag),
                    ),
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        confirmDelete = false
                        onDelete()
                    },
                ) {
                    Text(
                        text = stringResource(R.string.modules_delete),
                        color = MaterialTheme.colorScheme.error,
                    )
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmDelete = false }) {
                    Text(stringResource(R.string.cancel))
                }
            },
        )
    }
}

/** Sizes are shown in the unit the user reads in a file manager. */
private fun formatModuleSize(bytes: Long): String = when {
    bytes < 1024 -> "$bytes B"
    bytes < 1024 * 1024 -> "%.1f KB".format(bytes / 1024.0)
    else -> "%.2f MB".format(bytes / (1024.0 * 1024.0))
}

@Composable
private fun SettingsScreen(
    currentAppearance: AppearanceTheme,
    rootAccess: RootAccessState,
    debugMode: Boolean,
    onAppearanceSelected: (AppearanceTheme) -> Unit,
    onToggleDebugMode: () -> Unit,
    onSendDebugNotification: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var showThemeDialog by remember { mutableStateOf(false) }
    var showLanguageDialog by remember { mutableStateOf(false) }
    var showDeviceLogs by remember { mutableStateOf(false) }
    val currentLanguage = AppLanguageManager.current()
    val context = LocalContext.current
    // Read once so the section tiles, the version chip and the cards they sit inside all
    // resolve to the same radius for the active theme.
    val cardCornerRadius = LocalQingAppearance.current.cardCornerRadius
    val heroContentColor = LocalQingAppearance.current.contentColorOnAccent()
    val uriHandler = LocalUriHandler.current
    // Android 13 and up gate every notification behind a runtime grant, and the debug section
    // is the one place the shell posts one on its own behalf. Asking next to the action keeps
    // the prompt out of the launch path, where an unrooted phone would never need it.
    val notificationPermission = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) {
        // The post reports its own outcome, so a refusal needs no second branch here: nothing
        // was shown, and the debug row says so.
        onSendDebugNotification()
    }
    val sendDebugNotification = {
        val ungranted = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        if (ungranted) {
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        } else {
            onSendDebugNotification()
        }
    }
    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = QingScreenPadding,
        verticalArrangement = Arrangement.spacedBy(QingSectionGap),
    ) {
        // The page opens with what the app is and what is configured, rather than
        // dropping straight into a list of controls.
        item {
            QingHeroCard(modifier = Modifier.fillMaxWidth()) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    QingIconSurface(
                        modifier = Modifier.size(56.dp),
                        usePrimaryBrush = true,
                        containerColor = MaterialTheme.colorScheme.primary,
                    ) {
                        Icon(
                            imageVector = Icons.Outlined.Tune,
                            contentDescription = null,
                            // Sits on the gradient like the headline beside it, so it takes
                            // the same ink rather than `onPrimary`.
                            tint = heroContentColor,
                        )
                    }
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            // The bare app name; the platform suffix lives in the About
                            // row below, so this headline stays on one line.
                            text = stringResource(R.string.app_name),
                            style = MaterialTheme.typography.headlineSmall,
                            fontWeight = FontWeight.SemiBold,
                            color = heroContentColor,
                        )
                        Spacer(Modifier.height(6.dp))
                        // The version and the edition together say exactly which build is
                        // running here and what it may do; this is the one place both appear.
                        Row(
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            QingEditionBadge(edition = rootAccess.edition)
                            Text(
                                text = BuildConfig.VERSION_NAME,
                                style = MaterialTheme.typography.labelMedium,
                                fontFamily = FontFamily.Monospace,
                                color = heroContentColor,
                            )
                        }
                    }
                }
            }
        }
        item {
            SettingsSectionCard(title = stringResource(R.string.settings_appearance)) {
                SettingsActionRow(
                    onClick = { showThemeDialog = true },
                    leading = {
                        QingIconSurface(
                            modifier = Modifier.size(44.dp),
                            // The theme's own control radius can exceed the radius of the
                            // row this tile sits in (Aurora Flow uses 16dp), which reads as
                            // a different shape family. Clamp it so a tile inside a card
                            // never looks rounder than the card that contains it.
                            cornerRadius = cardCornerRadius,
                            containerColor = currentAppearance.swatchColor,
                        ) {
                            Icon(
                                imageVector = Icons.Outlined.Palette,
                                contentDescription = null,
                                // The swatch is an arbitrary accent, not the scheme's
                                // `primary`, so no fixed role colour is guaranteed to sit on
                                // it. Pick black or white from the swatch's own luminance.
                                tint = inkOn(currentAppearance.swatchColor),
                            )
                        }
                    },
                    headline = stringResource(R.string.settings_theme),
                    supporting = stringResource(
                        R.string.settings_theme_current,
                        stringResource(currentAppearance.labelRes),
                    ),
                )
            }
        }
        item {
            SettingsSectionCard(title = stringResource(R.string.settings_language)) {
                SettingsActionRow(
                    onClick = { showLanguageDialog = true },
                    leading = {
                        QingIconSurface(
                            modifier = Modifier.size(44.dp),
                            containerColor = MaterialTheme.colorScheme.secondaryContainer,
                        ) {
                            Icon(
                                imageVector = Icons.Outlined.Language,
                                contentDescription = null,
                                tint = MaterialTheme.colorScheme.onSecondaryContainer,
                            )
                        }
                    },
                    headline = stringResource(R.string.settings_language),
                    supporting = stringResource(
                        R.string.settings_language_current,
                        stringResource(currentLanguage.labelRes),
                    ),
                )
            }
        }
        item {
            SettingsSectionCard(title = stringResource(R.string.settings_about)) {
                // The version is not repeated here: the hero at the top of this page already
                // shows it next to the edition, and two copies of one string read as noise.
                Row(
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 14.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    // Five taps on the mark unlock the Debug section at the bottom of this
                    // page. A raw tap detector rather than `clickable` keeps the reveal
                    // unadvertised: no ripple, no touch role, nothing that reads as "this
                    // icon is a control".
                    val debugTaps = remember { mutableIntStateOf(0) }
                    QingIconSurface(
                        modifier = Modifier
                            .size(44.dp)
                            .pointerInput(onToggleDebugMode) {
                                detectTapGestures {
                                    debugTaps.intValue += 1
                                    if (debugTaps.intValue >= DEBUG_MODE_TAP_COUNT) {
                                        debugTaps.intValue = 0
                                        onToggleDebugMode()
                                    }
                                }
                            },
                        cornerRadius = cardCornerRadius,
                        // Draw the mark the launcher shows, so the About card identifies the app
                        // by the same icon the user pressed to get here. The foreground vector
                        // is the launcher icon's inner art, which is why it sits on its own
                        // background colour rather than on a theme surface.
                        containerColor = colorResource(R.color.qing_icon_background),
                    ) {
                        Icon(
                            painter = painterResource(R.drawable.ic_launcher_foreground),
                            contentDescription = null,
                            // The mark is drawn in two colours; any Material tint would flatten
                            // it into one.
                            tint = Color.Unspecified,
                            modifier = Modifier.fillMaxSize(),
                        )
                    }
                    Column(modifier = Modifier.weight(1f)) {
                        // The card opens on the product name, not a tagline: the icon beside
                        // it and the author and repository below already say what this is and
                        // who to ask about it.
                        Text(
                            text = stringResource(R.string.settings_about_product),
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.SemiBold,
                        )
                        Text(
                            text = stringResource(R.string.settings_about_author),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Text(
                            text = stringResource(
                                R.string.settings_about_repository,
                                QINGTOOLBOX_REPOSITORY_URL,
                            ),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.primary,
                            modifier = Modifier.clickable {
                                // A device with no browser has nothing to hand the URL to, and
                                // an unopenable link must not take the settings page down.
                                runCatching { uriHandler.openUri(QINGTOOLBOX_REPOSITORY_URL) }
                            },
                        )
                    }
                }
            }
        }
        item {
            SettingsSectionCard(title = stringResource(R.string.device_logs_title)) {
                SettingsActionRow(onClick = { showDeviceLogs = true }, leading = {
                    Icon(Icons.AutoMirrored.Outlined.ReceiptLong, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                }, headline = stringResource(R.string.device_logs_open), supporting = stringResource(R.string.device_logs_summary))
            }
        }
        // Unlocked by five taps on the icon above, and placed last so a shell that has never
        // been unlocked reads exactly as it did before this section existed.
        if (debugMode) {
            item {
                SettingsSectionCard(title = stringResource(R.string.settings_debug)) {
                    SettingsActionRow(
                        onClick = sendDebugNotification,
                        leading = {
                            QingIconSurface(
                                modifier = Modifier.size(44.dp),
                                cornerRadius = cardCornerRadius,
                                // `primaryContainer` is the one container role every appearance
                                // overrides, so this tile stays in the theme instead of
                                // falling back to Material's default terracotta.
                                containerColor = MaterialTheme.colorScheme.primaryContainer,
                            ) {
                                Icon(
                                    imageVector = Icons.Outlined.Notifications,
                                    contentDescription = null,
                                    tint = MaterialTheme.colorScheme.onPrimaryContainer,
                                )
                            }
                        },
                        headline = stringResource(R.string.settings_debug_send_notification),
                        supporting = stringResource(R.string.settings_debug_send_notification_body),
                    )
                }
            }
        }
    }
    if (showDeviceLogs) DeviceDiagnosticsDialog(onDismiss = { showDeviceLogs = false })
    if (showThemeDialog) {
        ThemeChooserDialog(
            current = currentAppearance,
            onSelect = { theme -> onAppearanceSelected(theme) },
            onDismiss = { showThemeDialog = false },
        )
    }
    if (showLanguageDialog) {
        LanguageChooserDialog(
            current = currentLanguage,
            onSelect = { language ->
                showLanguageDialog = false
                AppLanguageManager.apply(language)
            },
            onDismiss = { showLanguageDialog = false },
        )
    }
}

/** A titled settings group. */
@Composable
private fun SettingsSectionCard(
    title: String,
    content: @Composable ColumnScope.() -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        QingSectionHeader(title = title)
        QingCard(modifier = Modifier.fillMaxWidth()) {
            Column(content = content)
        }
    }
}

/** One tappable row inside a [SettingsSectionCard], with a leading surface and a chevron. */
@Composable
private fun SettingsActionRow(
    onClick: () -> Unit,
    leading: @Composable () -> Unit,
    headline: String,
    supporting: String,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 14.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        leading()
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = headline,
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
            )
            Text(
                text = supporting,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        DisclosureIndicator()
    }
}

/**
 * One shared shape for both appearance pickers.
 *
 * Both settings collapse into a single row that opens this list, so the settings page
 * keeps one line per choice instead of spending a screen on every option.
 */
@Composable
private fun ChooserDialog(
    title: String,
    confirmLabel: String,
    onDismiss: () -> Unit,
    content: @Composable ColumnScope.() -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column(
                modifier = Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp),
                content = content,
            )
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text(confirmLabel) }
        },
    )
}

@Composable
private fun ThemeChooserDialog(
    current: AppearanceTheme,
    onSelect: (AppearanceTheme) -> Unit,
    onDismiss: () -> Unit,
) {
    ChooserDialog(
        title = stringResource(R.string.settings_theme_choose_title),
        confirmLabel = stringResource(R.string.done),
        onDismiss = onDismiss,
    ) {
        // Applying a theme is immediate and the dialog stays open, so this preview is a
        // live sample of the theme currently applied.
        QingThemePreview(theme = current, modifier = Modifier.fillMaxWidth())
        Text(
            text = stringResource(R.string.settings_theme_preview),
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        AppearanceTheme.entries.forEach { theme ->
            ThemeOptionRow(
                theme = theme,
                selected = theme == current,
                onClick = { onSelect(theme) },
            )
        }
    }
}

@Composable
private fun LanguageChooserDialog(
    current: AppLanguage,
    onSelect: (AppLanguage) -> Unit,
    onDismiss: () -> Unit,
) {
    ChooserDialog(
        title = stringResource(R.string.language_choose_title),
        confirmLabel = stringResource(R.string.cancel),
        onDismiss = onDismiss,
    ) {
        AppLanguage.entries.forEach { language ->
            QingClickableCard(
                onClick = { onSelect(language) },
                modifier = Modifier.fillMaxWidth(),
                selected = language == current,
            ) {
                Row(
                    modifier = Modifier.padding(horizontal = 14.dp, vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = stringResource(language.labelRes),
                        modifier = Modifier.weight(1f),
                    )
                    if (language == current) {
                        Icon(
                            imageVector = Icons.Outlined.Check,
                            contentDescription = stringResource(R.string.selected),
                            tint = MaterialTheme.colorScheme.primary,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun ThemeOptionRow(
    theme: AppearanceTheme,
    selected: Boolean,
    onClick: () -> Unit,
) {
    QingClickableCard(
        onClick = onClick,
        modifier = Modifier.fillMaxWidth(),
        selected = selected,
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 14.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            ThemeSwatch(theme = theme, selected = selected)
            // The row stays a single line: the picker is a list of choices, and the
            // swatch plus the live preview above already show what a theme looks like.
            Text(
                text = stringResource(theme.labelRes),
                style = MaterialTheme.typography.titleMedium,
                fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                modifier = Modifier.weight(1f),
            )
            if (selected) {
                Icon(
                    imageVector = Icons.Outlined.Check,
                    contentDescription = stringResource(R.string.selected),
                    tint = MaterialTheme.colorScheme.primary,
                )
            }
        }
    }
}

@Composable
private fun ThemeSwatch(theme: AppearanceTheme, selected: Boolean) {
    QingIconSurface(
        modifier = Modifier.size(if (selected) 44.dp else 40.dp),
        containerColor = theme.swatchColor,
    ) {}
}

@Composable
private fun DisclosureIndicator() {
    Icon(
        imageVector = Icons.Outlined.ChevronRight,
        contentDescription = null,
        tint = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}
