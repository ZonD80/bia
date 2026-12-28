package com.ownbia.phoneconnect

import android.annotation.SuppressLint
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.wifi.ScanResult
import android.net.wifi.SupplicantState
import android.net.wifi.WifiConfiguration
import android.net.wifi.WifiManager
import org.json.JSONArray
import org.json.JSONObject

/**
 * The phone's Wi-Fi for bia ([LocalApi] /wifi…). Android lets an app remove or change only the
 * networks it added itself; it may join any saved one.
 */
@SuppressLint("MissingPermission")
@Suppress("DEPRECATION")
class Wifi(ctx: Context) {
    private val app = ctx.applicationContext
    private val wm get() = app.getSystemService(WifiManager::class.java)

    val enabled get() = wm.isWifiEnabled

    /** The joined network's name, or "" when none. */
    fun current(): String {
        val ci = wm.connectionInfo ?: return ""
        if (ci.networkId == -1) return ""
        return ci.ssid?.trim('"')?.takeIf { it != "<unknown ssid>" } ?: ""
    }

    fun ip(): String = wm.connectionInfo?.ipAddress?.takeIf { it != 0 }
        ?.let { "%d.%d.%d.%d".format(it and 255, it shr 8 and 255, it shr 16 and 255, it shr 24 and 255) } ?: ""

    fun rssi(): Int = wm.connectionInfo?.rssi ?: 0

    /** Start a scan (switching Wi-Fi on first); results come from list() a few seconds later. */
    fun scan(): Boolean {
        if (!wm.isWifiEnabled) wm.isWifiEnabled = true
        return wm.startScan()
    }

    /** Networks in range, strongest first, one per name: [{ssid, level 0-4, secure, security, saved, current}]. */
    fun list(): JSONArray {
        val saved = saved()
        val cur = current()
        val best = wm.scanResults.filter { it.SSID.isNotBlank() }.groupBy { it.SSID }.map { (_, l) -> l.maxBy { it.level } }
        val out = JSONArray()
        best.sortedByDescending { it.level }.forEach { r ->
            out.put(JSONObject().put("ssid", r.SSID).put("level", WifiManager.calculateSignalLevel(r.level, 5))
                .put("secure", security(r) != "open").put("security", security(r))
                .put("saved", r.SSID in saved).put("current", r.SSID == cur))
        }
        return out
    }

    fun saved(): Set<String> = wm.configuredNetworks?.map { it.SSID.trim('"') }?.toSet() ?: emptySet()

    /** Hand the network to Android and switch to it at once. Returns the network id, or -1.
     *  An empty password reuses a saved network's own. The screen uses this directly. */
    fun start(ssid: String, password: String, hidden: Boolean = false): Int {
        if (!wm.isWifiEnabled) wm.isWifiEnabled = true
        val sec = wm.scanResults.firstOrNull { it.SSID == ssid }?.let { security(it) } ?: if (password.isEmpty()) "open" else "wpa"
        val cfg = WifiConfiguration().apply {
            SSID = "\"" + ssid + "\""
            hiddenSSID = hidden
            when (sec) {
                "open" -> allowedKeyManagement.set(WifiConfiguration.KeyMgmt.NONE)
                "wep" -> { allowedKeyManagement.set(WifiConfiguration.KeyMgmt.NONE); wepKeys[0] = "\"" + password + "\"" }
                else -> preSharedKey = "\"" + password + "\""
            }
        }
        val existing = wm.configuredNetworks?.firstOrNull { it.SSID == cfg.SSID }
        val id = if (existing != null && password.isEmpty()) existing.networkId else {
            existing?.let { wm.removeNetwork(it.networkId) }
            wm.addNetwork(cfg)
        }
        if (id < 0) return -1
        wm.disconnect()
        return if (wm.enableNetwork(id, true) && wm.reconnect()) id else -1
    }

    /**
     * For bia: join and wait until the phone has an address there (or fails), then report.
     * enableNetwork(…, true) disables every other saved network, so they are switched back on
     * either way; after a failure Android goes back to one of them, and a network saved just
     * now with a wrong password is removed again.
     */
    fun connect(ssid: String, password: String, hidden: Boolean, timeoutMs: Long = 30_000): JSONObject {
        if (ssid.isBlank()) return JSONObject().put("error", "no network name")
        val inRange = wm.scanResults.any { it.SSID == ssid }
        val wasSaved = ssid in saved()
        if (password.isEmpty() && !wasSaved && wm.scanResults.firstOrNull { it.SSID == ssid }?.let { security(it) != "open" } == true)
            return JSONObject().put("error", "$ssid needs a password")
        val before = current()
        var authFailed = false
        val rx = object : BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) {
                if (i.getIntExtra(WifiManager.EXTRA_SUPPLICANT_ERROR, 0) == WifiManager.ERROR_AUTHENTICATING) authFailed = true
            }
        }
        app.registerReceiver(rx, IntentFilter(WifiManager.SUPPLICANT_STATE_CHANGED_ACTION))
        try {
            val id = start(ssid, password, hidden || (!inRange && !wasSaved))
            if (id < 0) { restoreOthers(); return JSONObject().put("error", "Android refused the network settings for $ssid") }
            val end = System.currentTimeMillis() + timeoutMs
            while (System.currentTimeMillis() < end && !authFailed) {
                val ci = wm.connectionInfo
                if (ci != null && ci.networkId == id && ci.supplicantState == SupplicantState.COMPLETED && ci.ipAddress != 0) {
                    restoreOthers()
                    return JSONObject().put("ok", true).put("ssid", ssid).put("ip", ip())
                        .put("level", WifiManager.calculateSignalLevel(ci.rssi, 5))
                }
                Thread.sleep(500)
            }
            val why = when {
                authFailed -> "wrong password"
                !inRange && !wasSaved -> "the network is not in range (or the name is wrong)"
                else -> "no connection within ${timeoutMs / 1000} s"
            }
            if (!wasSaved || authFailed && password.isNotEmpty()) wm.removeNetwork(id)
            restoreOthers()
            wm.reconnect()
            // Android rejoins a saved network by itself (about 10 s): report where the phone is now
            val back = System.currentTimeMillis() + 25_000
            while (before.isNotEmpty() && System.currentTimeMillis() < back && (current().isEmpty() || ip().isEmpty())) Thread.sleep(500)
            return JSONObject().put("error", "could not join $ssid: $why")
                .put("now_on", current().takeIf { it.isNotEmpty() && ip().isNotEmpty() } ?: JSONObject.NULL)
        } finally {
            runCatching { app.unregisterReceiver(rx) }
        }
    }

    /** null when it is forgotten, else why not. */
    fun forget(ssid: String): String? {
        val n = wm.configuredNetworks?.firstOrNull { it.SSID == "\"" + ssid + "\"" } ?: return "$ssid is not a saved network"
        if (current() == ssid) return "the phone is on $ssid now: join another network first"
        val ok = wm.removeNetwork(n.networkId)
        wm.saveConfiguration()
        return if (ok) null else "Android lets the app forget only networks bia added: remove $ssid in the phone's own Wi-Fi settings"
    }

    // ---- switching for a bia that is reached through this very Wi-Fi ----

    /** The last switch: {ssid, state: joining | checking | ok | failed, error?, now_on?, at}. */
    @Volatile var change: JSONObject? = null
        private set
    @Volatile private var busy = false

    /**
     * Join `ssid` in the background: the link bia asked through breaks meanwhile, so it asks
     * for the outcome later ([change]). A network from which bia can not be reached within
     * 60 s is left again for the one before.
     */
    fun switch(ssid: String, password: String, hidden: Boolean): JSONObject {
        if (ssid.isBlank()) return JSONObject().put("error", "no network name")
        synchronized(this) {
            if (busy) return JSONObject().put("error", "the phone is changing its Wi-Fi network already")
            busy = true
        }
        fun say(state: String, error: String = "") {
            change = JSONObject().put("ssid", ssid).put("state", state).put("at", System.currentTimeMillis() / 1000)
                .apply { if (error.isNotEmpty()) put("error", error).put("now_on", current()) }
        }
        say("joining")
        kotlin.concurrent.thread(name = "wifi-switch") {
            try {
                Thread.sleep(700) // the answer to this request goes out over the old network
                val before = current()
                val wasSaved = ssid in saved()
                val r = connect(ssid, password, hidden)
                if (r.has("error")) return@thread say("failed", r.getString("error"))
                say("checking")
                val since = System.currentTimeMillis()
                app.app.link.networkChanged()
                while (System.currentTimeMillis() - since < 60_000) {
                    if (app.app.connectedAt > since && onWifi() && current() == ssid) return@thread say("ok")
                    Thread.sleep(500)
                }
                if (before.isEmpty() || before == ssid) return@thread say("failed", "joined $ssid, but bia can not be reached from it over Wi-Fi")
                wm.configuredNetworks?.firstOrNull { it.SSID == "\"" + ssid + "\"" }?.let {
                    wm.disableNetwork(it.networkId)
                    if (!wasSaved) wm.removeNetwork(it.networkId)
                }
                start(before, "")
                val until = System.currentTimeMillis() + 30_000
                while (System.currentTimeMillis() < until && (current() != before || ip().isEmpty())) Thread.sleep(500)
                restoreOthers()
                app.app.link.networkChanged()
                say("failed", "bia could not be reached from $ssid within 60 s, so the phone went back")
            } catch (e: Exception) {
                say("failed", e.toString())
            } finally {
                busy = false
            }
        }
        return JSONObject().put("ok", true).put("accepted", true)
    }

    /** Android sends the traffic over Wi-Fi (not mobile data because that Wi-Fi has no internet). */
    private fun onWifi(): Boolean {
        val cm = app.getSystemService(android.net.ConnectivityManager::class.java)
        return cm.getNetworkCapabilities(cm.activeNetwork ?: return false)
            ?.hasTransport(android.net.NetworkCapabilities.TRANSPORT_WIFI) == true
    }

    private fun restoreOthers() {
        wm.configuredNetworks?.forEach { wm.enableNetwork(it.networkId, false) }
        wm.saveConfiguration()
    }

    private fun security(r: ScanResult): String {
        val c = r.capabilities
        return when {
            c.contains("WEP") -> "wep"
            c.contains("PSK") || c.contains("SAE") -> "wpa"
            c.contains("EAP") -> "enterprise"
            else -> "open"
        }
    }

}
