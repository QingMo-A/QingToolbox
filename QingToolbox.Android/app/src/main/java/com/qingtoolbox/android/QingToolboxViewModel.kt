package com.qingtoolbox.android

import android.app.Application
import android.content.Context
import android.content.SharedPreferences
import android.net.Uri
import androidx.annotation.StringRes
import androidx.lifecycle.AndroidViewModel
import java.util.Locale
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * One selectable appearance.
 *
 * A theme carries only its persisted [id] and its [labelRes]. What a theme looks like is
 * expressed by the theme itself — the applied colour scheme plus the swatch in the
 * picker — rather than by a written description, so the picker stays a list of choices.
 */
enum class AppearanceTheme(
    val id: String,
    @StringRes val labelRes: Int,
) {
    QING_DEFAULT("qing-default", R.string.theme_qing_default),
    NEON_CIRCUIT("neon-circuit", R.string.theme_neon_circuit),
    GREENLINE("greenline", R.string.theme_greenline),
    AURORA_FLOW("aurora-flow", R.string.theme_aurora_flow),
    QING_NOVA("qing-nova", R.string.theme_qing_nova),
    // The two below are appended, never inserted: the stored preference is the `id` string,
    // and reordering the enum would not corrupt anything, but keeping additions at the end
    // makes the persisted history readable in the file.
    BRUSHED_METAL("brushed-metal", R.string.theme_brushed_metal),
    AURORA("aurora", R.string.theme_aurora),
    ;

    companion object {
        fun fromId(id: String?): AppearanceTheme =
            entries.firstOrNull { it.id == id } ?: QING_DEFAULT
    }
}

/** A short-lived notice for the shell, already resolved to text. */
data class ShellMessage(val text: String, val token: Long)

data class QingToolboxUiState(
    val appearance: AppearanceTheme = AppearanceTheme.QING_DEFAULT,
    val modules: List<InstalledMobileModule> = emptyList(),
    val loadedIds: Set<String> = emptySet(),
    val query: String = "",
    val filter: MobileModuleFilter = MobileModuleFilter.ALL,
    val busy: Boolean = false,
    val rootAccess: RootAccessState = RootAccessState.CHECKING,
    /** Unlocked by tapping the app icon in About; reveals the Debug section. */
    val debugMode: Boolean = false,
    val message: ShellMessage? = null,
) {
    val edition: ToolboxEdition get() = rootAccess.edition
}

private class ShellPreferenceStore(context: Context) {
    private val preferences: SharedPreferences = context.getSharedPreferences(
        "qingtoolbox.mobile.settings",
        Context.MODE_PRIVATE,
    )

    fun readAppearance(): AppearanceTheme = try {
        AppearanceTheme.fromId(preferences.getString(APPEARANCE_KEY, null))
    } catch (_: RuntimeException) {
        AppearanceTheme.QING_DEFAULT
    }

    fun writeAppearance(theme: AppearanceTheme) {
        runCatching {
            preferences.edit().putString(APPEARANCE_KEY, theme.id).apply()
        }
    }

    /**
     * Whether the Debug section is unlocked.
     *
     * It survives a restart on purpose: the point of a debug switch is to stay on while the
     * shell is being worked on, not to be re-earned with five taps every launch.
     */
    fun readDebugMode(): Boolean = try {
        preferences.getBoolean(DEBUG_MODE_KEY, false)
    } catch (_: RuntimeException) {
        false
    }

    fun writeDebugMode(enabled: Boolean) {
        runCatching {
            preferences.edit().putBoolean(DEBUG_MODE_KEY, enabled).apply()
        }
    }

    private companion object {
        const val APPEARANCE_KEY = "appearance"
        const val DEBUG_MODE_KEY = "debug-mode"
    }
}

/**
 * The shell's state.
 *
 * Installed modules come from disk and loaded modules come from the runtime, and the two are
 * never conflated: importing a package leaves it unloaded, which is exactly what the modules
 * page reports until the user loads it.
 */
class QingToolboxViewModel(application: Application) : AndroidViewModel(application) {
    private val preferences = ShellPreferenceStore(application.applicationContext)
    private val store = MobileModuleStore(application)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val _uiState = MutableStateFlow(
        QingToolboxUiState(
            appearance = preferences.readAppearance(),
            modules = store.listInstalled(),
            debugMode = preferences.readDebugMode(),
        ),
    )

    val uiState: StateFlow<QingToolboxUiState> = _uiState.asStateFlow()

    /** Runtime instances of every loaded module, owned for the lifetime of the shell. */
    val runtime = MobileModuleRuntime(application)

    private var messageToken = 0L

    private var rootProbe: Job? = null

    init {
        DeviceDiagnostics.initialize(application)
        // The edition is not a setting: the shell either holds root or it does not, and the
        // only way to find out is to ask. A phone without `su` cannot start the process, so
        // this costs an unrooted device nothing beyond a failed spawn.
        probeRootAccess(showChecking = true)
    }

    fun selectAppearance(theme: AppearanceTheme) {
        if (_uiState.value.appearance == theme) return
        _uiState.update { it.copy(appearance = theme) }
        preferences.writeAppearance(theme)
    }

    /**
     * Looks for root again after the shell has been away.
     *
     * Root can be revoked while the app sits in the background, and the edition has to follow
     * the device down as well as up. The state is left alone until the answer arrives, so a
     * re-check never flashes the badge back to Standard on the way to the same result.
     */
    fun refreshRootAccess() {
        probeRootAccess(showChecking = false)
    }

    /**
     * Unlocks or locks the Debug section.
     *
     * Called after five taps on the app icon in About. It announces itself because a hidden
     * gesture that changes nothing visible is indistinguishable from taps that did not land,
     * and it toggles rather than only opening so the section can be put away again.
     */
    fun toggleDebugMode() {
        val enabled = !_uiState.value.debugMode
        preferences.writeDebugMode(enabled)
        val text = string(if (enabled) R.string.debug_mode_enabled else R.string.debug_mode_disabled)
        _uiState.update { it.copy(debugMode = enabled, message = nextMessage(text)) }
    }

    /** Posts a notification from the shell itself, so the debug section can prove the path. */
    fun sendDebugNotification() {
        val application = getApplication<Application>()
        val posted = DebugNotifications.post(
            application,
            string(R.string.debug_notification_title),
            string(R.string.debug_notification_body),
        )
        val text = string(
            if (posted) R.string.debug_notification_sent else R.string.debug_notification_blocked,
        )
        _uiState.update { it.copy(message = nextMessage(text)) }
    }

    fun setQuery(query: String) {
        _uiState.update { it.copy(query = query) }
    }

    fun setFilter(filter: MobileModuleFilter) {
        _uiState.update { it.copy(filter = filter) }
    }

    fun moduleFor(id: String?): InstalledMobileModule? =
        id?.let { wanted -> _uiState.value.modules.firstOrNull { it.id == wanted } }

    fun consumeMessage(token: Long) {
        _uiState.update { state ->
            if (state.message?.token == token) state.copy(message = null) else state
        }
    }

    /**
     * Reads a picked `.qmod` and installs it.
     *
     * The module is installed unloaded on purpose: importing a package must never start
     * executing it. A package that replaces an installed module first unloads the old
     * runtime, so nothing keeps running over a directory that just changed underneath it.
     */
    fun importModule(uri: Uri) {
        if (_uiState.value.busy) return
        _uiState.update { it.copy(busy = true) }
        scope.launch {
            val result = runCatching {
                val bytes = withContext(Dispatchers.IO) { store.readPackagedBytes(uri) }
                runCatching { MobileModuleArchive.read(bytes).manifest.id }
                    .getOrNull()
                    ?.let { id -> if (runtime.isLoaded(id)) runtime.unload(id) }
                withContext(Dispatchers.IO) { store.install(bytes) }
            }
            val message = result.fold(
                onSuccess = { install ->
                    refresh()
                    val name = install.module.displayName(currentLanguageTag())
                    string(
                        if (install.replaced) R.string.modules_import_replaced else R.string.modules_import_added,
                        name,
                    )
                },
                onFailure = ::describe,
            )
            _uiState.update { it.copy(busy = false, message = nextMessage(message)) }
        }
    }

    fun deleteModule(id: String) {
        val module = moduleFor(id) ?: return
        scope.launch {
            val result = runCatching {
                runtime.unload(id)
                withContext(Dispatchers.IO) { store.delete(module) }
            }
            val message = result.fold(
                onSuccess = {
                    refresh()
                    string(R.string.modules_deleted, module.displayName(currentLanguageTag()))
                },
                onFailure = ::describe,
            )
            _uiState.update { it.copy(message = nextMessage(message)) }
        }
    }

    fun loadModule(id: String) {
        val module = moduleFor(id) ?: return
        // The module page already disables Load here; the check is repeated where a module
        // actually starts, so no other path can run a root module on the Standard edition.
        if (!_uiState.value.edition.allows(module.requiredEdition)) {
            _uiState.update { it.copy(message = nextMessage(string(R.string.modules_enhanced_required_title))) }
            return
        }
        runtime.load(module)
        syncLoadedModules()
    }

    fun unloadModule(id: String) {
        runtime.unload(id)
        syncLoadedModules()
    }

    fun refresh() {
        val modules = store.listInstalled()
        val installedIds = modules.map { it.id }.toSet()
        // A module removed outside the shell must not keep a runtime behind.
        runtime.loadedIds.filterNot { it in installedIds }.forEach { runtime.unload(it) }
        _uiState.update { it.copy(modules = modules, loadedIds = runtime.loadedIds) }
    }

    override fun onCleared() {
        runtime.unloadAll()
        scope.cancel()
        super.onCleared()
    }

    private fun syncLoadedModules() {
        _uiState.update { it.copy(loadedIds = runtime.loadedIds) }
    }

    /**
     * Asks the root manager for a shell, then moves the shell to whatever edition the answer
     * implies. There is no separate path for going back down: a later probe that comes back
     * without uid 0 lands on Standard by the same code that landed on Enhanced.
     */
    private fun probeRootAccess(showChecking: Boolean) {
        if (rootProbe?.isActive == true) return
        if (showChecking) _uiState.update { it.copy(rootAccess = RootAccessState.CHECKING) }
        rootProbe = scope.launch {
            val state = withContext(Dispatchers.IO) { RootProbe.requestRootShell() }
            applyRootAccess(state)
        }
    }

    private fun applyRootAccess(state: RootAccessState) {
        if (!state.edition.allows(ToolboxEdition.ENHANCED)) {
            // Anything that needed root stops now rather than keep running on access that is gone.
            _uiState.value.modules
                .filter { it.requiredEdition == ToolboxEdition.ENHANCED && runtime.isLoaded(it.id) }
                .forEach { runtime.unload(it.id) }
        }
        _uiState.update { it.copy(rootAccess = state, loadedIds = runtime.loadedIds) }
    }

    private fun currentLanguageTag(): String {
        val locales = getApplication<Application>().resources.configuration.locales
        val locale = if (locales.isEmpty) Locale.getDefault() else locales[0]
        return locale.toLanguageTag()
    }

    private fun describe(failure: Throwable): String = when (failure) {
        is MobileModuleFormatException -> string(failure.error.labelRes)
        else -> string(R.string.modules_operation_failed)
    }

    private fun string(@StringRes id: Int, vararg args: Any): String =
        getApplication<Application>().getString(id, *args)

    private fun nextMessage(text: String): ShellMessage {
        messageToken++
        return ShellMessage(text, messageToken)
    }
}
