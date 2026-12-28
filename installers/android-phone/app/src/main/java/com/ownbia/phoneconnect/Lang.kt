package com.ownbia.phoneconnect

import android.content.Context
import android.content.res.Configuration
import java.util.Locale

/** The app's language: the phone's, unless another was chosen in the app. */
object Lang {
    /** Each in its own words. */
    val ALL = listOf("en" to "English", "es" to "Español", "ca" to "Català")

    private fun prefs(ctx: Context) = ctx.getSharedPreferences("lang", Context.MODE_PRIVATE)

    fun choose(ctx: Context, code: String) = prefs(ctx).edit().putString("lang", code).commit()

    /** `ctx` with the app's texts in the chosen language. */
    fun of(ctx: Context): Context {
        val code = prefs(ctx).getString("lang", null) ?: return ctx
        return ctx.createConfigurationContext(Configuration(ctx.resources.configuration).apply { setLocale(Locale.forLanguageTag(code)) })
    }
}
