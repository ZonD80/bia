package com.ownbia.phoneconnect

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/**
 * What happened on the phone (SMS in, SMS sent/delivered, calls, USSD answers), as a
 * numbered log bia's phone MCP reads with /events?after=N. Kept in a file so an SMS
 * that arrives while bia is out of reach is still delivered. Every link to a bia has a log of
 * its own (`log`): bia reads a new one from its start, and nothing of it stays after unlinking.
 */
object Events {
    private const val KEEP = 2000
    private val lock = Object()
    private var loaded = false
    private var seq = 0L
    private val items = ArrayList<JSONObject>()
    private lateinit var file: File
    private fun prefs(ctx: Context) = ctx.getSharedPreferences("events", Context.MODE_PRIVATE)

    /** Which log this is; made with the first look after a reset. */
    fun log(ctx: Context): String = synchronized(lock) {
        prefs(ctx).getString("log", null) ?: java.util.UUID.randomUUID().toString().also {
            prefs(ctx).edit().putString("log", it).commit()
        }
    }

    /** Forget everything: before a new link, and after unlinking. */
    fun reset(ctx: Context) = synchronized(lock) {
        load(ctx)
        items.clear()
        seq = 0
        file.delete()
        prefs(ctx).edit().clear().commit()
        lock.notifyAll()
    }

    private fun load(ctx: Context) {
        if (loaded) return
        file = File(ctx.filesDir, "events.jsonl")
        if (file.exists()) file.forEachLine { l ->
            runCatching { JSONObject(l) }.getOrNull()?.let { items.add(it); seq = maxOf(seq, it.optLong("seq")) }
        }
        loaded = true
    }

    /** Append an event (type + fields); returns its sequence number. */
    fun add(ctx: Context, type: String, fields: JSONObject): Long = synchronized(lock) {
        load(ctx)
        seq += 1
        fields.put("seq", seq).put("type", type).put("at", System.currentTimeMillis() / 1000)
        items.add(fields)
        if (items.size > KEEP) {
            items.subList(0, items.size - KEEP).clear()
            file.writeText(items.joinToString("\n", postfix = "\n") { it.toString() })
        } else file.appendText(fields.toString() + "\n")
        lock.notifyAll()
        seq
    }

    /** Events after `after`, waiting up to `waitMs` for one to arrive. */
    fun after(ctx: Context, after: Long, waitMs: Long): JSONArray = synchronized(lock) {
        load(ctx)
        val until = System.currentTimeMillis() + waitMs
        while (seq <= after) {
            val left = until - System.currentTimeMillis()
            if (left <= 0) break
            lock.wait(left)
        }
        JSONArray(items.filter { it.optLong("seq") > after })
    }

    /** The newest event of `type` whose "id" is `id` (an SMS already sent, after a restart). */
    fun find(ctx: Context, type: String, id: String): JSONObject? = synchronized(lock) {
        load(ctx)
        items.lastOrNull { it.optString("type") == type && it.optString("id") == id }
    }

    fun last(ctx: Context): Long = synchronized(lock) { load(ctx); seq }
}
