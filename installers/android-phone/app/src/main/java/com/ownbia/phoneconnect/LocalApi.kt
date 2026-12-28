package com.ownbia.phoneconnect

import android.content.Context
import android.net.Uri
import org.json.JSONObject
import java.io.BufferedInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.security.SecureRandom
import kotlin.concurrent.thread

/**
 * The phone for bia: a small HTTP API on 127.0.0.1 the link passes bia's requests to (the same
 * API the app of a bia that runs on its own phone has). The port and the password are new in
 * every process and known only to the link in it. There is no /power: bia never restarts or
 * switches off a connected phone.
 *
 *   GET  /status                      battery, SIM, carrier, signal, Wi-Fi
 *   GET  /events?after=N&wait=25      {events, last, log}: what happened after N (long poll)
 *   POST /sms     {to, text, id}      one id is sent once; sms_status events follow
 *   GET  /mms/<file>                  a file of an "mms" event
 *   POST /ussd    {code}              → a ussd event; with ?wait=1 the network's answer itself
 *   GET  /wifi[?scan=1]               {enabled, current, ip, networks, saved, change}
 *   POST /wifi/switch {ssid, password, hidden}   in the background, see [Wifi.switch]
 *   POST /wifi/forget {ssid}
 *   POST /call    {to}                dial; "call" events follow, see [Calls]
 *   POST /answer                      take the ringing call
 *   POST /hangup                      end the call, or reject it
 *   POST /call/audio                  the call's sound, both ways, until one side closes
 */
class LocalApi(private val ctx: Context) {
    private val socket = ServerSocket(0, 16, InetAddress.getByName("127.0.0.1"))
    val port get() = socket.localPort
    val token = ByteArray(24).also { SecureRandom().nextBytes(it) }.joinToString("") { "%02x".format(it) }

    fun start() = thread(name = "phone-api", isDaemon = true) {
        while (true) {
            val c = try { socket.accept() } catch (e: Exception) { return@thread }
            thread(name = "phone-req", isDaemon = true) {
                try { c.use { handle(it) } } catch (e: Exception) { android.util.Log.w(TAG, "request: $e") }
            }
        }
    }

    private fun handle(c: Socket) {
        c.soTimeout = 60_000
        // bytes, not characters: Content-Length counts bytes
        val inp = BufferedInputStream(c.getInputStream())
        fun line(): String? {
            val b = ByteArrayOutputStream()
            while (true) {
                val x = inp.read()
                if (x < 0) return if (b.size() == 0) null else b.toString("UTF-8")
                if (x == '\n'.code) return b.toString("UTF-8").trimEnd('\r')
                b.write(x)
                if (b.size() > 16_384) return null
            }
        }
        val first = (line() ?: return).split(" ")
        var len = 0
        var auth = ""
        while (true) {
            val h = line() ?: break
            if (h.isEmpty()) break
            when (h.substringBefore(':').trim().lowercase()) {
                "content-length" -> len = h.substringAfter(':').trim().toIntOrNull() ?: 0
                "authorization" -> auth = h.substringAfter(':').trim()
            }
        }
        val buf = ByteArray(len.coerceIn(0, 1 shl 20))
        var got = 0
        while (got < buf.size) { val n = inp.read(buf, got, buf.size - got); if (n < 0) break; got += n }
        val target = first.getOrElse(1) { "/" }
        if (auth == "Bearer $token" && first[0] == "GET" && target.startsWith("/mms/")) {
            // a plain file name only, never a way out of the folder
            val f = File(MmsWatcher.dir(ctx), Uri.decode(target.removePrefix("/mms/")))
            if (f.parentFile == MmsWatcher.dir(ctx) && f.isFile) {
                c.getOutputStream().apply {
                    write("HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: ${f.length()}\r\nConnection: close\r\n\r\n".toByteArray())
                    f.inputStream().use { it.copyTo(this) }
                    flush()
                }
                return
            }
        }
        if (auth == "Bearer $token" && first[0] == "POST" && target == "/call/audio") {
            Calls.audio(ctx, c, inp)
            return
        }
        val body = runCatching { JSONObject(String(buf, 0, got, Charsets.UTF_8)) }.getOrDefault(JSONObject())
        val (code, out) = if (auth != "Bearer $token") 401 to JSONObject().put("error", "bad token")
        else runCatching { route(first[0], target, body) }
            .getOrElse { 500 to JSONObject().put("error", it.toString()) }
        val b = out.toString().toByteArray()
        c.getOutputStream().apply {
            write("HTTP/1.1 $code ${if (code == 200) "OK" else "Error"}\r\nContent-Type: application/json\r\nContent-Length: ${b.size}\r\nConnection: close\r\n\r\n".toByteArray())
            write(b); flush()
        }
    }

    private fun answer(r: JSONObject) = (if (r.has("error")) 409 else 200) to r
    private fun ok(error: String?) = answer(if (error == null) JSONObject().put("ok", true) else JSONObject().put("error", error))

    private fun route(method: String, target: String, b: JSONObject): Pair<Int, JSONObject> {
        val path = target.substringBefore('?')
        val q = target.substringAfter('?', "").split('&').mapNotNull { p -> p.split('=', limit = 2).takeIf { it.size == 2 }?.let { it[0] to Uri.decode(it[1]) } }.toMap()
        val wifi = ctx.app.wifi
        return when ("$method $path") {
        "GET /status" -> 200 to Status.flat(ctx)
        "GET /events" -> {
            val wait = (q["wait"]?.toLongOrNull() ?: 0).coerceIn(0, 50) * 1000
            val ev = Events.after(ctx, q["after"]?.toLongOrNull() ?: 0, wait)
            200 to JSONObject().put("events", ev).put("last", Events.last(ctx)).put("log", Events.log(ctx))
        }
        "POST /sms" -> answer(Sms.send(ctx, b.optString("to"), b.optString("text"), b.optString("id")))
        "POST /ussd" -> answer(Status.ussd(ctx, b.getString("code"), q["wait"] == "1"))
        "POST /call" -> answer(Calls.dial(ctx, b.optString("to")))
        "POST /answer" -> answer(Calls.answer(ctx))
        "POST /hangup" -> answer(Calls.hangup(ctx))
        "GET /wifi" -> {
            if (q["scan"] == "1") { wifi.scan(); Thread.sleep(4000) }
            200 to JSONObject().put("enabled", wifi.enabled).put("current", wifi.current()).put("ip", wifi.ip()).put("rssi", wifi.rssi())
                .put("networks", wifi.list()).put("saved", org.json.JSONArray(wifi.saved().sorted()))
                .put("change", wifi.change ?: JSONObject.NULL)
        }
        "POST /wifi/switch" -> answer(wifi.switch(b.optString("ssid"), b.optString("password"), b.optBoolean("hidden")))
        "POST /wifi/forget" -> ok(wifi.forget(b.optString("ssid")))
        else -> 404 to JSONObject().put("error", "this version of bia phone connect has no $method $path")
        }
    }
}

const val TAG = "bia-phone"
