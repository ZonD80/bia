package com.ownbia.phoneconnect

import android.annotation.SuppressLint
import android.content.Context
import android.net.Uri
import android.os.Build
import android.telecom.TelecomManager
import android.telephony.TelephonyManager
import android.util.Log
import org.json.JSONObject
import java.io.File
import java.io.InputStream
import java.net.Socket
import kotlin.concurrent.thread

/**
 * Phone calls for bia: she is told of them as "call" events, answers, dials and hangs up, and
 * hears and speaks through one two-way sound stream (POST /call/audio, frames as in
 * native/callaudio.c). The phone hangs up by itself when that stream is gone for [SILENCE_MS]:
 * nobody is left talking to nobody.
 *
 *   ringing  → active → idle      somebody calls
 *   dialing  → active → idle      bia calls; "active" only when they picked up
 */
@SuppressLint("MissingPermission")
object Calls {
    private const val SILENCE_MS = 12_000L

    /** idle, ringing, dialing, active */
    @Volatile var state = "idle"
        private set
    @Volatile var number = ""
        private set
    @Volatile private var lastSound = 0L
    @Volatile private var why = ""
    /** Somebody else who rings during a call. */
    private var second: String? = null
    private var dialed = false

    /** What the sound card must have for bia to hear and speak in calls. */
    private class Card(val card: String, val capture: String, val playback: String, val on: List<String>, val mute: List<String>)

    // Qualcomm (found on a Mi A2, sdm660)
    private val cards = listOf(
        Card("0", "0", "27", listOf("MultiMedia1 Mixer VOC_REC_DL", "Incall_Music Audio Mixer MultiMedia9"),
            (1..5).map { "DEC$it Volume" } + (1..3).map { "RX$it Digital Volume" }))
    @Volatile private var found: Card? = null

    /** bia can take and make calls on this phone. */
    val possible get() = found != null

    private fun exe(ctx: Context) = File(ctx.applicationInfo.nativeLibraryDir, "libbiacall.so").path
    private fun levels(ctx: Context) = File(ctx.filesDir, "call-levels").path
    private fun q(s: String) = "'" + s.replace("'", "'\\''") + "'"

    /** With root: which sound card this is, and levels an interrupted call left behind. */
    fun prepare(ctx: Context) {
        if (state == "idle") Root.su("[ -f ${levels(ctx)} ] && ${exe(ctx)} restore 0 ${levels(ctx)}; exit 0")
        found = cards.firstOrNull { c -> Root.su("${exe(ctx)} probe ${c.card} " + (c.on + c.mute).joinToString(" ") { q(it) }) }
        Log.i(TAG, "calls: " + if (possible) "possible" else "this phone's sound card is not known")
    }

    private fun tell(ctx: Context, prev: String, extra: JSONObject = JSONObject()) {
        if (!ctx.app.link.linked()) return
        if (possible) Events.add(ctx, "call", extra.put("state", state).put("from", number).put("previous", prev))
        else if (prev == "ringing" && state == "idle") Events.add(ctx, "missed", JSONObject().put("from", number))
    }

    @Synchronized
    private fun become(ctx: Context, s: String, extra: JSONObject = JSONObject()) {
        val prev = state
        if (s == prev) return
        state = s
        if (s == "active") {
            lastSound = System.currentTimeMillis()
            if (possible && ctx.app.link.linked()) thread(name = "call-watch", isDaemon = true) { watch(ctx) }
        }
        tell(ctx, prev, extra)
        if (s == "idle") { number = ""; why = ""; dialed = false }
    }

    /** From Android's PhoneStateListener, on the main thread. */
    fun changed(ctx: Context, android: Int, from: String?) {
        val num = if (from.isNullOrBlank()) "" else Sms.e164(ctx, from)
        when (android) {
            TelephonyManager.CALL_STATE_RINGING ->
                // one call at a time: a second one rings on and is told as missed
                if (state == "active" || state == "dialing") second = num
                else { if (num.isNotEmpty()) number = num; become(ctx, "ringing") }
            TelephonyManager.CALL_STATE_OFFHOOK -> {
                if (second != null) missedSecond(ctx)
                else if (state == "ringing") become(ctx, "active")
                else if (state == "idle") {
                    become(ctx, "dialing")
                    thread(name = "call-dialing", isDaemon = true) { untilAnswered(ctx) }
                }
            }
            else -> {
                if (second != null) missedSecond(ctx)
                if (state != "idle") thread(name = "call-over", isDaemon = true) {
                    // how it ended, when they never picked up: BUSY, REJECTED, ERROR…
                    val r = if (state == "dialing") Root.read("dumpsys telecom | grep callTerminationReason | tail -1")
                        .substringAfter("Code: (", "").substringBefore(')').lowercase() else ""
                    become(ctx, "idle", JSONObject().put("reason", why.ifEmpty { r }))
                }
            }
        }
    }

    private fun missedSecond(ctx: Context) {
        val n = second ?: return
        second = null
        if (ctx.app.link.linked()) Events.add(ctx, "missed", JSONObject().put("from", n).put("busy", true))
    }

    /** Android says "off hook" from the first ring on; only its call list knows when they answer. */
    private fun untilAnswered(ctx: Context) {
        val p = try { ProcessBuilder("su").redirectErrorStream(true).start() } catch (e: Exception) { become(ctx, "active"); return }
        try {
            p.outputStream.apply {
                write("while :; do dumpsys telecom | sed -n '/mCalls:/,/mCallAudioManager/p' | grep -oE 'TC@[^,]*, [A-Z_]+' ; echo . || exit; sleep 0.3; done\n".toByteArray())
                flush()
            }
            var seen = ""
            var blind = 0
            for (l in p.inputStream.bufferedReader().lineSequence()) {
                if (state != "dialing") break
                if (l == ".") {
                    if (seen.isEmpty() && ++blind > 10) { Log.w(TAG, "the call list can not be read"); become(ctx, "active"); break }
                    if ("ACTIVE" in seen) { become(ctx, "active"); break }
                    seen = ""
                } else seen += " $l"
            }
        } catch (e: Exception) { Log.w(TAG, "dialing: $e") } finally { runCatching { p.outputStream.close() }; p.destroy() }
    }

    private fun watch(ctx: Context) {
        while (state == "active") {
            Thread.sleep(500)
            if (System.currentTimeMillis() - lastSound > SILENCE_MS) {
                Log.w(TAG, "call: bia's sound is gone, hanging up")
                why = "link"
                hangup(ctx)
                lastSound = System.currentTimeMillis()
            }
        }
    }

    private fun error(s: String) = JSONObject().put("error", s)
    private val ok get() = JSONObject().put("ok", true)
    private fun telecom(ctx: Context) = ctx.getSystemService(TelecomManager::class.java)
    private fun wait(ms: Long, done: () -> Boolean): Boolean {
        val end = System.currentTimeMillis() + ms
        while (!done()) { if (System.currentTimeMillis() > end) return false; Thread.sleep(50) }
        return true
    }

    fun dial(ctx: Context, to: String): JSONObject {
        if (!possible) return error(NO_SOUND)
        if (state != "idle") return error("a call is on already ($state)")
        if (to.isBlank()) return error("no number")
        number = Sms.e164(ctx, to)
        telecom(ctx).placeCall(Uri.fromParts("tel", to, null), null)
        if (!wait(7000) { state != "idle" }) { number = ""; return error("the phone did not start the call (no signal, or not a number it can dial)") }
        return ok
    }

    fun answer(ctx: Context): JSONObject {
        if (!possible) return error(NO_SOUND)
        if (state != "ringing") return error("no call is ringing any more")
        telecom(ctx).acceptRingingCall()
        return if (wait(5000) { state != "ringing" }) ok else error("the phone did not take the call")
    }

    fun hangup(ctx: Context): JSONObject {
        if (state == "idle") return ok
        repeat(3) {
            // endCall() came with Android 9; before, the end-call key does it
            if (Build.VERSION.SDK_INT < 28 || !runCatching { telecom(ctx).endCall() }.getOrDefault(false)) Root.su("input keyevent KEYCODE_ENDCALL")
            if (wait(2500) { state == "idle" }) return ok
        }
        return error("the phone did not hang up")
    }

    /** The sound of the call in progress, until either side closes; `inp` is what follows the request. */
    fun audio(ctx: Context, c: Socket, inp: InputStream) {
        val card = found
        val out = c.getOutputStream()
        fun head(line: String, body: String) = out.write("HTTP/1.1 $line\r\nContent-Type: application/json\r\nContent-Length: ${body.length}\r\nConnection: close\r\n\r\n$body".toByteArray())
        if (card == null || state != "active") { head("409 Conflict", error(if (card == null) NO_SOUND else "no active call").toString()); return }
        lastSound = System.currentTimeMillis()
        val p = ProcessBuilder("su").start()
        try {
            val args = (card.on.map { "$it=1" } + card.mute.map { "$it=0" }).joinToString(" ") { q(it) }
            // a file, not the shell's stdin line: the helper reads its frames right after it
            p.outputStream.apply { write("exec ${exe(ctx)} run ${card.card} ${card.capture} ${card.playback} ${levels(ctx)} $args\n".toByteArray()); flush() }
            thread(name = "call-log", isDaemon = true) { runCatching { p.errorStream.bufferedReader().forEachLine { Log.i(TAG, "call sound: $it") } } }
            // the helper's first bytes: only now is it the helper that reads, not the shell
            val sound = p.inputStream
            val buf = ByteArray(4096)
            val n = sound.read(buf)
            if (n <= 0) { head("500 Error", error("the call's sound did not start").toString()); return }
            c.tcpNoDelay = true
            c.soTimeout = SILENCE_MS.toInt()
            out.write("HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n".toByteArray())
            out.write(buf, 0, n)
            out.flush()
            val down = thread(name = "call-down", isDaemon = true) {
                runCatching {
                    val b = ByteArray(4096)
                    while (state == "active") { val k = sound.read(b); if (k < 0) break; out.write(b, 0, k); out.flush() }
                }
                runCatching { c.close() }
            }
            val up = p.outputStream
            val b = ByteArray(8192)
            while (state == "active") {
                val k = inp.read(b)
                if (k < 0) break
                lastSound = System.currentTimeMillis()
                up.write(b, 0, k)
                up.flush()
            }
            runCatching { c.close() }
            runCatching { up.close() }
            down.join(1000)
        } catch (e: Exception) {
            Log.i(TAG, "call sound ended: $e")
        } finally {
            // its stdin ends: it gives the levels back and goes
            runCatching { p.outputStream.close() }
            if (!p.waitFor(3, java.util.concurrent.TimeUnit.SECONDS)) p.destroy()
        }
    }

    private const val NO_SOUND = "bia can not hear or speak in calls on this phone (its sound card is not known); SMS work"
}
