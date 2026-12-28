package com.ownbia.phoneconnect

import android.app.Application
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import kotlinx.coroutines.flow.MutableStateFlow
import uniffi.bia_phone_link.Listener
import uniffi.bia_phone_link.PhoneLink

/** The link to bia lives as long as the app's process; [LinkService] keeps the process. */
class App : Application() {
    lateinit var link: PhoneLink
        private set

    /** (state, detail) of the link, for the screen and the notification. */
    val state = MutableStateFlow("off" to "")

    /** When the link last came up (ms). */
    @Volatile var connectedAt = 0L
        private set
    val wifi by lazy { Wifi(this) }

    override fun onCreate() {
        super.onCreate()
        val api = LocalApi(this)
        link = PhoneLink(java.io.File(filesDir, "link").path, api.port.toUShort(), api.token, object : Listener {
            override fun onState(state: String, detail: String) {
                if (state == "connected") connectedAt = System.currentTimeMillis()
                this@App.state.value = state to detail
                if (state == "unlinked") kotlin.concurrent.thread { unlinked() }
            }
        })
        api.start()
        if (link.linked()) LinkService.start(this)
    }

    /** The phone is nobody's line any more: no trace of bia's messages stays. */
    fun unlinked() {
        forget()
        Root.autostart(this, false)
    }

    /** Before a new link and after an old one: the log and the MMS files belong to one bia. */
    fun forget() {
        Events.reset(this)
        MmsWatcher.reset(this)
    }
}

val Context.app get() = applicationContext as App

/** The link starts with the phone (and again after the app was updated). */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(ctx: Context, intent: Intent) {
        if (ctx.app.link.linked()) LinkService.start(ctx)
    }
}
