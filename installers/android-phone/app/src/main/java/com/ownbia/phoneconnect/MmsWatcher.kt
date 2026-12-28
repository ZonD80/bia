package com.ownbia.phoneconnect

import android.content.Context
import android.database.ContentObserver
import android.net.Uri
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/**
 * MMS that arrive on this phone. Android's default SMS app (Messages) downloads them
 * (that needs mobile data); this watches the MMS store and turns each new incoming one
 * into an "mms" event: the sender, the text parts, and the other parts (pictures, audio,
 * video) kept for bia, whose phone MCP fetches them into files/inbox/phone/<number>/.
 */
class MmsWatcher(private val ctx: Context) {
    private val thread = HandlerThread("mms").apply { start() }
    private val handler = Handler(thread.looper)
    private val prefs = ctx.getSharedPreferences("mms", Context.MODE_PRIVATE)

    fun stop() {
        ctx.contentResolver.unregisterContentObserver(observer)
        thread.quitSafely()
    }

    private val observer = object : ContentObserver(handler) {
        override fun onChange(selfChange: Boolean) { handler.removeCallbacksAndMessages(null); handler.postDelayed({ scan() }, 1500) }
    }

    fun start() {
        if (!prefs.contains("last")) prefs.edit().putLong("last", maxId()).apply() // only new ones
        ctx.contentResolver.registerContentObserver(Uri.parse("content://mms"), true, observer)
        handler.post { scan() }
    }

    private fun maxId(): Long = ctx.contentResolver.query(Uri.parse("content://mms/inbox"), arrayOf("_id"), null, null, "_id DESC")
        ?.use { if (it.moveToFirst()) it.getLong(0) else 0L } ?: 0L

    private fun scan() = try {
        val last = prefs.getLong("last", 0)
        val cur = ctx.contentResolver.query(Uri.parse("content://mms/inbox"), arrayOf("_id", "date", "m_type"),
            "_id > ?", arrayOf(last.toString()), "_id ASC")
        cur?.use {
            while (it.moveToNext()) {
                val id = it.getLong(0)
                // 132 = retrieve-conf: the downloaded MMS (130 is only the notification)
                if (it.getInt(2) != 132) continue
                deliver(id, it.getLong(1))
                prefs.edit().putLong("last", id).apply()
            }
        }
    } catch (e: Exception) { Log.w(TAG, "mms scan: $e") }

    private fun deliver(id: Long, date: Long) {
        val from = sender(id)
        val texts = ArrayList<String>()
        val files = JSONArray()
        ctx.contentResolver.query(Uri.parse("content://mms/part"), arrayOf("_id", "ct", "name", "cl", "text"),
            "mid = ?", arrayOf(id.toString()), null)?.use { p ->
            while (p.moveToNext()) {
                val partId = p.getLong(0)
                val ct = p.getString(1) ?: ""
                when {
                    ct == "application/smil" -> {}
                    ct.startsWith("text/") -> texts.add(p.getString(4) ?: read(partId)?.toString(Charsets.UTF_8) ?: "")
                    else -> {
                        val name = (p.getString(2) ?: p.getString(3) ?: "part$partId").replace(Regex("[^A-Za-z0-9._-]"), "_")
                        val bytes = read(partId) ?: continue
                        files.put(keep("${date}-$partId-${name.takeLast(80)}", bytes))
                    }
                }
            }
        }
        Events.add(ctx, "mms", JSONObject().put("from", Sms.e164(ctx, from)).put("text", texts.joinToString("\n").trim())
            .put("files", files).put("sent_at", date))
    }

    private fun sender(id: Long): String = ctx.contentResolver.query(Uri.parse("content://mms/$id/addr"),
        arrayOf("address", "type"), "type = 137", null, null)?.use { if (it.moveToFirst()) it.getString(0) ?: "" else "" } ?: ""

    private fun read(partId: Long): ByteArray? = try {
        ctx.contentResolver.openInputStream(Uri.parse("content://mms/part/$partId"))?.use { it.readBytes() }
    } catch (e: Exception) { null }

    /** Kept here until bia has fetched it (`GET /mms/<file>`); a month at most. */
    private fun keep(name: String, bytes: ByteArray): JSONObject {
        val d = dir(ctx)
        d.listFiles()?.filter { it.lastModified() < System.currentTimeMillis() - 30L * 86_400_000 }?.forEach { it.delete() }
        val f = File(d, name).apply { writeBytes(bytes) }
        return JSONObject().put("name", name).put("path", "/mms/" + f.name).put("size", bytes.size)
    }

    companion object {
        fun dir(ctx: Context) = File(ctx.filesDir, "mms").apply { mkdirs() }

        /** Forget the files, and take only what arrives from now on. */
        fun reset(ctx: Context) {
            dir(ctx).deleteRecursively()
            ctx.getSharedPreferences("mms", Context.MODE_PRIVATE).edit().clear().commit()
        }
    }
}
