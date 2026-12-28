package com.ownbia.phoneconnect

import android.content.Context
import android.util.Log
import java.util.concurrent.TimeUnit

/** What only root can do here: the app's permissions, staying awake, starting with the phone. */
object Root {
    /** null until asked; Magisk shows its question on the first call. */
    @Volatile var granted: Boolean? = null
        private set

    /** The root managers whose settings the instructions can open. */
    enum class Manager(val pkg: String) { MAGISK("com.topjohnwu.magisk"), KERNELSU("me.weishu.kernelsu"), APATCH("me.bmax.apatch") }

    /** null: the phone is not rooted, or its manager hides under another name. */
    fun manager(ctx: Context) = Manager.values().firstOrNull { ctx.packageManager.getLaunchIntentForPackage(it.pkg) != null }

    /** There is a `su` to ask at all (KernelSU and APatch show it only to allowed apps). */
    @Volatile var present = true
        private set

    /** What a root command prints, "" when it fails. */
    fun read(script: String): String = try {
        val p = ProcessBuilder("su").start()
        p.outputStream.use { it.write((script + "\n").toByteArray()) }
        p.inputStream.bufferedReader().readText().also { p.waitFor() }
    } catch (e: Exception) { "" }

    /** Throws InterruptedException when its thread is stopped meanwhile: that is no answer. */
    fun su(script: String, secs: Long = 40): Boolean = try {
        val p = try { ProcessBuilder("su").redirectErrorStream(true).start().also { present = true } }
            catch (e: java.io.IOException) { present = false; throw e }
        p.outputStream.use { it.write((script + "\n").toByteArray()) }
        val out = StringBuilder()
        val r = kotlin.concurrent.thread(isDaemon = true) { runCatching { out.append(p.inputStream.bufferedReader().readText()) } }
        val over = try { p.waitFor(secs, TimeUnit.SECONDS) } catch (e: InterruptedException) { p.destroy(); throw e }
        if (!over) { p.destroy(); false } else {
            r.join(1000)
            if (p.exitValue() != 0) Log.w(TAG, "su: exit ${p.exitValue()} $out")
            p.exitValue() == 0
        }
    } catch (e: InterruptedException) {
        throw e
    } catch (e: Exception) {
        Log.w(TAG, "su: $e")
        false
    }

    /** Ask for root (blocks while Magisk's question is open). */
    fun ask(): Boolean = su("[ \"$(id -u)\" = 0 ]").also { granted = it }

    /** The app's permissions and its exemption from battery saving, without a dialog each. */
    fun prepare(ctx: Context): Boolean {
        val pkg = ctx.packageName
        val grants = Status.wanted.filter { !Status.has(ctx, it) }.joinToString("\n") { "pm grant $pkg $it" }
        return su("""
            $grants
            dumpsys deviceidle whitelist +$pkg >/dev/null
            settings put global wifi_sleep_policy 2
            exit 0
        """.trimIndent())
    }

    /**
     * A start script for Magisk (KernelSU and APatch run the same folder): it brings the
     * service up even when Android holds the boot broadcast back, and once a minute after it was
     * killed. It removes itself when the app is gone.
     */
    fun autostart(ctx: Context, on: Boolean): Boolean {
        val pkg = ctx.packageName
        val f = "/data/adb/service.d/bia-phone-connect.sh"
        if (!on) return su("rm -f $f")
        return su("""
            mkdir -p /data/adb/service.d
            cat > $f <<'BIA'
            #!/system/bin/sh
            # bia phone connect: keeps the link to bia up (written by the app)
            until [ "$(getprop sys.boot_completed)" = 1 ]; do sleep 3; done
            sleep 10
            while [ -f $f ]; do
              if ! pm path $pkg >/dev/null 2>&1; then rm -f $f; exit 0; fi
              dumpsys activity services $pkg | grep -q "ServiceRecord.*LinkService" || am start-foreground-service -n $pkg/.LinkService >/dev/null 2>&1
              sleep 60
            done
            BIA
            chmod 755 $f
        """.trimIndent())
    }
}
