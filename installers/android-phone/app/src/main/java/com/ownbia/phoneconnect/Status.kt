package com.ownbia.phoneconnect

import android.Manifest
import android.annotation.SuppressLint
import android.app.KeyguardManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.net.wifi.WifiManager
import android.os.BatteryManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.telephony.PhoneStateListener
import android.telephony.ServiceState
import android.telephony.SignalStrength
import android.telephony.TelephonyManager
import org.json.JSONObject

/** The phone's state as bia and its web app show it. */
@SuppressLint("MissingPermission", "HardwareIds")
@Suppress("DEPRECATION")
object Status {
    @Volatile private var level: Int? = null
    @Volatile private var dbm: Int? = null
    @Volatile private var service = "unknown"
    // Android keeps only a weak reference to the listener: without this one it stops silently
    private var listener: PhoneStateListener? = null

    fun listen(ctx: Context) = Handler(Looper.getMainLooper()).post {
        if (listener != null) return@post
        val l = object : PhoneStateListener() {
            override fun onSignalStrengthsChanged(s: SignalStrength) {
                level = s.level
                // getDbm() is hidden below API 29
                dbm = runCatching { s.javaClass.getMethod("getDbm").invoke(s) as Int }.getOrNull()
            }

            override fun onServiceStateChanged(st: ServiceState) {
                service = when (st.state) {
                    ServiceState.STATE_IN_SERVICE -> "in service"
                    ServiceState.STATE_OUT_OF_SERVICE -> "no service"
                    ServiceState.STATE_EMERGENCY_ONLY -> "emergency calls only"
                    ServiceState.STATE_POWER_OFF -> "radio off"
                    else -> "unknown"
                }
            }

            override fun onCallStateChanged(state: Int, number: String?) {
                Calls.changed(ctx, state, number)
            }
        }
        listener = l
        runCatching { ctx.getSystemService(TelephonyManager::class.java).listen(l, PhoneStateListener.LISTEN_SIGNAL_STRENGTHS or
            PhoneStateListener.LISTEN_SERVICE_STATE or PhoneStateListener.LISTEN_CALL_STATE) }
    }

    fun has(ctx: Context, p: String) = ctx.checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED

    /** A PIN, pattern or password: after a restart Android starts no app until it is entered. */
    fun locked(ctx: Context) = ctx.getSystemService(KeyguardManager::class.java).isDeviceSecure

    /** The joined network's name, "" when none. */
    fun wifiName(ctx: Context): String {
        val ci = ctx.applicationContext.getSystemService(WifiManager::class.java).connectionInfo ?: return ""
        if (ci.networkId == -1 && ci.ipAddress == 0) return ""
        return ci.ssid?.trim('"')?.takeIf { it != "<unknown ssid>" } ?: if (ci.ipAddress != 0) "Wi-Fi" else ""
    }

    fun name(): String {
        val m = Build.MODEL ?: "Android phone"
        val b = Build.MANUFACTURER.orEmpty().replaceFirstChar { it.uppercase() }
        return if (b.isEmpty() || m.startsWith(b, true)) m else "$b $m"
    }

    fun read(ctx: Context): JSONObject {
        val bat = ctx.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        val scale = bat?.getIntExtra(BatteryManager.EXTRA_SCALE, 100)?.coerceAtLeast(1) ?: 100
        val out = JSONObject()
            .put("model", name())
            .put("android", Build.VERSION.RELEASE)
            .put("app", BuildConfig.VERSION_NAME)
            .put("root", Root.granted ?: JSONObject.NULL)
            .put("lock", locked(ctx))
            // the app serves bia's phone line: SMS, and calls when it knows the sound card
            .put("line", serves(ctx))
            .put("calls", Calls.possible)
            .put("battery", bat?.let { it.getIntExtra(BatteryManager.EXTRA_LEVEL, 0) * 100 / scale } ?: JSONObject.NULL)
            .put("charging", (bat?.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) ?: 0) != 0)
        val ci = ctx.applicationContext.getSystemService(WifiManager::class.java).connectionInfo
        val ssid = wifiName(ctx)
        val ip = ci?.ipAddress ?: 0
        out.put("wifi", JSONObject().put("ssid", ssid)
            .put("level", if (ssid.isEmpty()) 0 else WifiManager.calculateSignalLevel(ci!!.rssi, 5))
            .put("ip", if (ip == 0) "" else "%d.%d.%d.%d".format(ip and 255, ip shr 8 and 255, ip shr 16 and 255, ip shr 24 and 255)))
        val tm = ctx.getSystemService(TelephonyManager::class.java)
        if (tm != null && tm.phoneType != TelephonyManager.PHONE_TYPE_NONE) {
            out.put("mobile", JSONObject()
                .put("sim", when (tm.simState) {
                    TelephonyManager.SIM_STATE_READY -> "ready"
                    TelephonyManager.SIM_STATE_ABSENT -> "absent"
                    TelephonyManager.SIM_STATE_PIN_REQUIRED -> "PIN required"
                    TelephonyManager.SIM_STATE_PUK_REQUIRED -> "PUK required"
                    TelephonyManager.SIM_STATE_NETWORK_LOCKED -> "network locked"
                    else -> "unknown"
                })
                .put("sim_operator", tm.simOperatorName).put("sim_country", tm.simCountryIso)
                .put("network", tm.networkOperatorName).put("roaming", tm.isNetworkRoaming)
                .put("number", runCatching { tm.line1Number }.getOrNull().orEmpty())
                .put("level", level ?: JSONObject.NULL)
                .put("data", runCatching { tm.isDataEnabled }.getOrDefault(false)))
        }
        return out
    }

    /** The same for bia's phone MCP, which knows the flat form of the app on bia's own phone. */
    fun flat(ctx: Context): JSONObject {
        val out = read(ctx)
        val tm = ctx.getSystemService(TelephonyManager::class.java)
        out.optJSONObject("mobile")?.let { m -> m.keys().forEach { out.put(it, m.get(it)) } }
        out.put("network_country", tm.networkCountryIso).put("network_type", netType(tm.networkType)).put("service", service)
            .put("signal_level", level ?: JSONObject.NULL).put("signal_dbm", dbm ?: JSONObject.NULL)
            .put("data_enabled", runCatching { tm.isDataEnabled }.getOrDefault(false)).put("call", Calls.state).put("call_number", Calls.number)
        if (!out.has("sim")) out.put("sim", "absent")
        return out
    }

    private fun netType(t: Int) = when (t) {
        TelephonyManager.NETWORK_TYPE_LTE -> "LTE"; 20 -> "5G"
        TelephonyManager.NETWORK_TYPE_HSPAP, TelephonyManager.NETWORK_TYPE_HSPA, TelephonyManager.NETWORK_TYPE_HSDPA,
        TelephonyManager.NETWORK_TYPE_HSUPA, TelephonyManager.NETWORK_TYPE_UMTS -> "3G"
        TelephonyManager.NETWORK_TYPE_EDGE, TelephonyManager.NETWORK_TYPE_GPRS -> "2G"
        0 -> "none"; else -> "type $t"
    }

    /** A carrier code (balance, bundles). The answer goes to bia as an event, or back to who waits. */
    fun ussd(ctx: Context, code: String, wait: Boolean): JSONObject {
        val got = java.util.concurrent.ArrayBlockingQueue<JSONObject>(1)
        val answer = { r: JSONObject -> if (wait) got.offer(r) else { Events.add(ctx, "ussd", r); true } }
        ctx.getSystemService(TelephonyManager::class.java).sendUssdRequest(code, object : TelephonyManager.UssdResponseCallback() {
            override fun onReceiveUssdResponse(t: TelephonyManager, req: String, resp: CharSequence) {
                answer(JSONObject().put("code", req).put("text", resp.toString()))
            }
            override fun onReceiveUssdResponseFailed(t: TelephonyManager, req: String, failure: Int) {
                answer(JSONObject().put("code", req).put("error", "the network did not answer it ($failure)"))
            }
        }, Handler(Looper.getMainLooper()))
        if (!wait) return JSONObject().put("ok", true)
        return got.poll(45, java.util.concurrent.TimeUnit.SECONDS) ?: JSONObject().put("error", "the network did not answer in time")
    }

    private val line = arrayOf(Manifest.permission.SEND_SMS, Manifest.permission.RECEIVE_SMS, Manifest.permission.READ_SMS)
    fun serves(ctx: Context) = line.all { has(ctx, it) }

    val wanted = line + arrayOf(Manifest.permission.CALL_PHONE, Manifest.permission.ANSWER_PHONE_CALLS, Manifest.permission.READ_CALL_LOG, Manifest.permission.READ_PHONE_STATE, Manifest.permission.READ_PHONE_NUMBERS,
        Manifest.permission.ACCESS_COARSE_LOCATION, Manifest.permission.ACCESS_FINE_LOCATION)
}
