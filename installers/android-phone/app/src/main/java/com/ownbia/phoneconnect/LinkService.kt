package com.ownbia.phoneconnect

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Network
import android.net.wifi.WifiManager
import android.os.IBinder
import android.os.PowerManager
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runInterruptible

/** Keeps the app's process, the processor and the Wi-Fi awake for the link to bia. */
class LinkService : Service() {
    private val scope = CoroutineScope(Dispatchers.Default)
    private var wake: PowerManager.WakeLock? = null
    private var wifi: WifiManager.WifiLock? = null
    private var mms: MmsWatcher? = null
    private var net: ConnectivityManager.NetworkCallback? = null

    override fun onBind(intent: Intent?): IBinder? = null

    @SuppressLint("WakelockTimeout")
    @Suppress("DEPRECATION")
    override fun onCreate() {
        super.onCreate()
        getSystemService(NotificationManager::class.java)
            .createNotificationChannel(NotificationChannel("link", Lang.of(this).getString(R.string.channel), NotificationManager.IMPORTANCE_MIN))
        startForeground(1, note(app.state.value))
        wake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "bia:link").apply { acquire() }
        wifi = applicationContext.getSystemService(WifiManager::class.java)
            .createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "bia:link").apply { acquire() }
        Status.listen(applicationContext)
        net = object : ConnectivityManager.NetworkCallback() {
            private var last: Network? = null
            override fun onAvailable(n: Network) {
                // Wi-Fi came back, or mobile data took over: the old connection is dead
                if (last != null && last != n) scope.launch { app.link.networkChanged() }
                last = n
                scope.launch { delay(1500); push() }
            }
        }.also { getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(it) }
        scope.launch {
            app.state.collect {
                // "off" is also the state before the first start(): only an unlinked phone stops
                if (!app.link.linked()) stopSelf()
                else getSystemService(NotificationManager::class.java).notify(1, note(it))
            }
        }
        scope.launch {
            // started by an old start script, or while unlinking: it stops at once
            if (!app.link.linked()) return@launch
            runInterruptible(Dispatchers.IO) { if (Root.ask()) { Root.prepare(this@LinkService); Calls.prepare(this@LinkService); push(); if (app.link.linked()) Root.autostart(this@LinkService, true) } }
            while (true) {
                // it reads Android's messages: once the permission is there
                if (mms == null && Status.serves(this@LinkService)) mms = MmsWatcher(applicationContext).also { it.start() }
                push()
                delay(30_000)
            }
        }
    }

    private fun push() = app.link.setStatus(Status.read(this).toString())

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (!app.link.linked()) { stopSelf(); return START_NOT_STICKY }
        app.link.start()
        getSystemService(NotificationManager::class.java).notify(1, note(app.state.value))
        return START_STICKY
    }

    override fun onDestroy() {
        net?.let { getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(it) }
        mms?.stop()
        wake?.release()
        wifi?.release()
        scope.cancel()
        super.onDestroy()
    }

    private fun note(s: Pair<String, String>): Notification {
        val t = Lang.of(this)
        val text = when (s.first) {
            "connected" -> t.getString(R.string.connected_to, app.link.biaName())
            else -> t.getString(R.string.connecting_to, app.link.biaName().ifEmpty { "bia" })
        }
        return Notification.Builder(this, "link").setSmallIcon(R.drawable.ic_status)
            .setContentTitle(getString(R.string.app_name)).setContentText(text).setOngoing(true)
            .setContentIntent(PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE))
            .build()
    }

    companion object {
        fun start(ctx: Context) {
            ctx.startForegroundService(Intent(ctx, LinkService::class.java))
        }
    }
}
