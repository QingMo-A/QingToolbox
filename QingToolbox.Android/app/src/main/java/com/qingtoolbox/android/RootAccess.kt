package com.qingtoolbox.android

import androidx.annotation.StringRes
import java.io.IOException
import java.util.concurrent.TimeUnit

/**
 * Which feature set the shell offers on this device.
 *
 * The edition is derived, never picked: it follows from whether this app currently holds a
 * root shell. An ordinary phone gets the Standard edition and loses nothing the shell does;
 * Enhanced only adds what needs root on top of it, so it is a superset rather than a fork.
 */
enum class ToolboxEdition(
    /** Short form, for badges. */
    @StringRes val labelRes: Int,
) {
    STANDARD(R.string.edition_standard),
    ENHANCED(R.string.edition_enhanced),
    ;

    /** Whether something that needs [required] may run in this edition. */
    fun allows(required: ToolboxEdition): Boolean = ordinal >= required.ordinal
}

/**
 * What the shell knows about superuser access.
 *
 * Only [GRANTED] means the shell holds root. The shell asks on every launch and again when it
 * returns to the foreground, so a device that has root reaches the Enhanced edition on its
 * own, and one that loses root falls back to Standard the next time the shell looks.
 */
enum class RootAccessState {
    /** A probe is running — possibly waiting on the root manager's prompt. */
    CHECKING,

    /**
     * `su` could not be started at all. KernelSU and APatch hide `su` from apps they have not
     * granted, so this says "this app cannot execute `su`", which on an unrooted phone is the
     * whole story and on a rooted one means the manager has not allowed the app yet.
     */
    NOT_DETECTED,

    /** The shell asked and got no root shell: refused, timed out, or never answered. */
    DENIED,

    /** `su` handed back a shell running as uid 0. */
    GRANTED,
    ;

    val edition: ToolboxEdition
        get() = if (this == GRANTED) ToolboxEdition.ENHANCED else ToolboxEdition.STANDARD
}

/**
 * Asks for superuser access.
 *
 * There is no passive "is there a `su` file" step: a root manager may hide the binary from an
 * app it has not granted, so looking would report "no root" on exactly the devices that have
 * it. Running `su` is the only question that gets a reliable answer — and on a device without
 * root the process cannot start at all, so asking costs no prompt.
 */
object RootProbe {
    /** Long enough for a person to read the root manager's prompt and answer it. */
    const val REQUEST_TIMEOUT_MS = 30_000L

    private val UID_ZERO = Regex("""\buid=0\b""")

    /**
     * Runs `su -c id` and reports what came back.
     *
     * Blocks for up to [timeoutMs] while the root manager waits on the user, so it must never
     * run on the main thread.
     */
    fun requestRootShell(timeoutMs: Long = REQUEST_TIMEOUT_MS): RootAccessState {
        val process = try {
            ProcessBuilder("su", "-c", "id").redirectErrorStream(true).start()
        } catch (_: IOException) {
            // Nothing named `su` can be executed by this app, so nothing can grant it root.
            return RootAccessState.NOT_DETECTED
        } catch (_: SecurityException) {
            return RootAccessState.NOT_DETECTED
        }
        return try {
            process.outputStream.close()
            if (!process.waitFor(timeoutMs, TimeUnit.MILLISECONDS)) {
                RootAccessState.DENIED
            } else {
                val output = process.inputStream.bufferedReader().use { it.readText() }
                if (isRootShell(process.exitValue(), output)) RootAccessState.GRANTED else RootAccessState.DENIED
            }
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
            RootAccessState.DENIED
        } catch (_: IOException) {
            RootAccessState.DENIED
        } finally {
            process.destroy()
        }
    }

    /**
     * A root shell is one that exited cleanly *and* reported uid 0. Some `su` stubs exit 0
     * after refusing, so the exit code alone is not evidence of anything.
     */
    internal fun isRootShell(exitCode: Int, output: String): Boolean =
        exitCode == 0 && UID_ZERO.containsMatchIn(output)
}
