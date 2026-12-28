package com.ownbia.phoneconnect

import android.annotation.SuppressLint
import android.app.Activity
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.provider.Telephony
import android.telephony.PhoneNumberUtils
import android.telephony.SmsManager
import android.telephony.TelephonyManager
import org.json.JSONObject

/** SMS of bia's phone line. */
@SuppressLint("MissingPermission")
@Suppress("DEPRECATION")
object Sms {
    const val SENT = "com.ownbia.phoneconnect.SMS_SENT"
    const val DELIVERED = "com.ownbia.phoneconnect.SMS_DELIVERED"

    /** Ids already handed to the radio: the same id is never sent twice (bia asks again after a
     *  lost answer). */
    private val done = LinkedHashMap<String, JSONObject>()

    @Synchronized
    fun send(ctx: Context, to: String, text: String, id: String): JSONObject {
        if (id.isEmpty() || to.isBlank() || text.isEmpty()) return JSONObject().put("error", "to, text and id are needed")
        done[id]?.let { return JSONObject(it.toString()).put("repeat", true) }
        Events.find(ctx, "sms_out", id)?.let {
            return JSONObject().put("id", id).put("parts", it.optInt("parts", 1)).put("repeat", true)
        }
        val sm = SmsManager.getDefault()
        val parts = sm.divideMessage(text)
        fun pi(action: String, n: Int) = PendingIntent.getBroadcast(ctx, (id.hashCode() * 31 + n) and 0x7fffffff,
            Intent(action).setClass(ctx, SmsStatusReceiver::class.java).putExtra("id", id).putExtra("to", to),
            PendingIntent.FLAG_ONE_SHOT)
        val sent = ArrayList(parts.indices.map { if (it == parts.size - 1) pi(SENT, it) else null })
        val delivered = ArrayList(parts.indices.map { if (it == parts.size - 1) pi(DELIVERED, 1000 + it) else null })
        sm.sendMultipartTextMessage(to, null, parts, sent, delivered)
        Events.add(ctx, "sms_out", JSONObject().put("id", id).put("to", to).put("parts", parts.size))
        val r = JSONObject().put("id", id).put("parts", parts.size)
        done[id] = r
        while (done.size > 500) done.remove(done.keys.first())
        return r
    }

    /** National numbers (625640810) in international form (+34600111222), from the network's country. */
    fun e164(ctx: Context, n: String): String {
        if (n.startsWith("+") || n.any { it.isLetter() }) return n
        val tm = ctx.getSystemService(TelephonyManager::class.java)
        return PhoneNumberUtils.formatNumberToE164(n, tm.networkCountryIso.ifEmpty { tm.simCountryIso }.uppercase()) ?: n
    }
}

/** Incoming SMS (parts joined per sender). Android starts the app for it if needed. */
class SmsReceiver : BroadcastReceiver() {
    override fun onReceive(ctx: Context, intent: Intent) {
        if (intent.action != Telephony.Sms.Intents.SMS_RECEIVED_ACTION || !ctx.app.link.linked()) return
        val parts = Telephony.Sms.Intents.getMessagesFromIntent(intent) ?: return
        parts.groupBy { it.displayOriginatingAddress ?: it.originatingAddress ?: "" }.forEach { (from, msgs) ->
            Events.add(ctx, "sms", JSONObject().put("from", Sms.e164(ctx, from))
                .put("text", msgs.joinToString("") { it.displayMessageBody ?: it.messageBody ?: "" })
                .put("sent_at", (msgs.firstOrNull()?.timestampMillis ?: System.currentTimeMillis()) / 1000))
        }
        LinkService.start(ctx)
    }
}

/** Sent and delivered reports of the SMS bia sent. */
class SmsStatusReceiver : BroadcastReceiver() {
    override fun onReceive(ctx: Context, intent: Intent) {
        val id = intent.getStringExtra("id") ?: return
        val why = when (resultCode) {
            Activity.RESULT_OK -> ""
            SmsManager.RESULT_ERROR_GENERIC_FAILURE -> "the network refused it"
            SmsManager.RESULT_ERROR_NO_SERVICE -> "no mobile service"
            SmsManager.RESULT_ERROR_NULL_PDU -> "empty message"
            SmsManager.RESULT_ERROR_RADIO_OFF -> "radio off (airplane mode?)"
            else -> "error $resultCode"
        }
        Events.add(ctx, "sms_status", JSONObject().put("id", id).put("to", intent.getStringExtra("to"))
            .put("state", if (why.isNotEmpty()) "failed" else if (intent.action == Sms.DELIVERED) "delivered" else "sent").put("error", why))
    }
}
