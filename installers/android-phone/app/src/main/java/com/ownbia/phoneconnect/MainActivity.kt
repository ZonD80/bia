package com.ownbia.phoneconnect

import android.Manifest
import android.app.admin.DevicePolicyManager
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.bia_phone_link.LinkException

class MainActivity : ComponentActivity() {
    override fun attachBaseContext(base: Context) = super.attachBaseContext(Lang.of(base))

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            MaterialTheme(if (isSystemInDarkTheme()) darkColorScheme() else lightColorScheme()) {
                Surface(Modifier.fillMaxSize()) { Main(this) }
            }
        }
    }
}

@Composable
private fun Main(act: MainActivity) {
    val app = act.app
    val state by app.state.collectAsState()
    val scope = rememberCoroutineScope()
    var scanning by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf("") }
    var asked by remember { mutableStateOf(false) }
    var tick by remember { mutableIntStateOf(0) }
    var asking by remember { mutableStateOf(false) }
    /** Also each time the person comes back, from Magisk for one. */
    fun askRoot(again: Boolean) {
        if (asking || Root.granted == true && !again) return
        asking = true
        scope.launch {
            withContext(Dispatchers.IO) { // not linked: a start script an earlier installation left behind goes
                if (Root.ask()) {
                    withContext(Dispatchers.Main) { tick++ } // shown at once, the rest takes a while
                    Root.prepare(app); Root.autostart(app, app.link.linked())
                } }
            asking = false
            tick++
        }
    }
    // the checklist looks again when the person comes back from Android's settings or Magisk
    LifecycleResumeEffect(Unit) { tick++; askRoot(false); onPauseOrDispose {} }
    LaunchedEffect(Unit) { while (true) { delay(3000); tick++ } }
    val linked = remember(state, tick) { app.link.linked() }

    fun pair(text: String) {
        if (busy) return
        busy = true
        scanning = false
        error = ""
        scope.launch {
            error = withContext(Dispatchers.IO) {
                try {
                    if (!app.link.linked()) app.forget()
                    app.link.setStatus(Status.read(app).toString())
                    app.link.pair(text, Status.name())
                    LinkService.start(app)
                    Root.autostart(app, true)
                    ""
                } catch (e: LinkException.NotBia) { act.getString(R.string.err_not_bia)
                } catch (e: LinkException.OldCode) { act.getString(R.string.err_old_code)
                } catch (e: LinkException.Unreachable) { act.getString(R.string.err_unreachable, e.reason)
                } catch (e: LinkException.Failed) { act.getString(R.string.err_failed, e.reason)
                } catch (e: Exception) { act.getString(R.string.err_failed, e.toString()) }
            }
            busy = false
            tick++
        }
    }

    // debug builds: `adb shell am start -n …/.MainActivity --es pair <QR text>` stands in for the camera
    LaunchedEffect(Unit) {
        if (BuildConfig.DEBUG) act.intent.getStringExtra("pair")?.let { act.intent.removeExtra("pair"); pair(it) }
    }

    val camera = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { ok ->
        if (ok) scanning = true else error = act.getString(R.string.err_camera)
    }
    if (scanning) {
        BackHandler { scanning = false }
        Box(Modifier.fillMaxSize()) {
            Scanner(Modifier.fillMaxSize()) { pair(it) }
            Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Surface(shape = MaterialTheme.shapes.medium) { Text(stringResource(R.string.scan_hint), Modifier.padding(12.dp)) }
                Spacer(Modifier.height(12.dp))
                Button({ scanning = false }) { Text(stringResource(R.string.cancel)) }
            }
        }
        return
    }

    Column(Modifier.fillMaxSize().safeDrawingPadding().verticalScroll(rememberScrollState()).padding(20.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        Text(stringResource(R.string.app_name), style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
        if (linked) {
            val up = state.first == "connected"
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(stringResource(if (up) R.string.connected_to else R.string.connecting_to, app.link.biaName()),
                        style = MaterialTheme.typography.titleMedium, color = if (up) GOOD else BAD)
                    if (!up && state.second.isNotEmpty()) Text(stringResource(R.string.keeps_trying, state.second), style = MaterialTheme.typography.bodySmall)
                    Text(stringResource(R.string.leave_running), style = MaterialTheme.typography.bodyMedium)
                }
            }
        } else {
            Text(stringResource(if (state.first == "unlinked") R.string.was_unlinked else R.string.intro))
            Button({ error = ""; camera.launch(Manifest.permission.CAMERA) }, Modifier.fillMaxWidth(), enabled = !busy) {
                Text(stringResource(if (busy) R.string.linking else R.string.scan))
            }
        }
        if (error.isNotEmpty()) Text(error, color = MaterialTheme.colorScheme.error)

        Text(stringResource(R.string.checklist), style = MaterialTheme.typography.titleMedium)
        key(tick) {
            // debug builds: --ez roothelp true shows the instructions on a phone that has root
            if (Root.granted == true && !(BuildConfig.DEBUG && act.intent.getBooleanExtra("roothelp", false))) Check(true, R.string.c_root, R.string.c_root, null) {}
            else RootHelp(act, asking) { askRoot(true) }
            Check(Status.wifiName(act).isNotEmpty(), R.string.c_wifi, R.string.c_wifi_no, R.string.c_settings) {
                act.startActivity(Intent(Settings.ACTION_WIFI_SETTINGS))
            }
            Check(!Status.locked(act), R.string.c_lock, R.string.c_lock_no, R.string.c_settings) {
                act.startActivity(Intent(DevicePolicyManager.ACTION_SET_NEW_PASSWORD))
            }
            val sim = Status.read(act).optJSONObject("mobile")?.optString("sim")
            Check(sim == "ready", R.string.c_sim, R.string.c_sim_no, null) {}
        }

        if (linked) {
            OutlinedButton({ asked = true }, Modifier.fillMaxWidth()) { Text(stringResource(R.string.unlink)) }
        }
        val now = stringResource(R.string.lang)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Center) {
            Lang.ALL.forEach { (code, name) ->
                TextButton({
                    Lang.choose(act, code)
                    if (app.link.linked()) LinkService.start(app) // its notice changes too
                    act.recreate()
                }, enabled = code != now) { Text(name) }
            }
        }
        Text(stringResource(R.string.version, BuildConfig.VERSION_NAME), Modifier.fillMaxWidth(), textAlign = TextAlign.Center,
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    if (asked) AlertDialog(
        onDismissRequest = { asked = false },
        title = { Text(stringResource(R.string.unlink)) },
        text = { Text(stringResource(R.string.unlink_text, app.link.biaName())) },
        dismissButton = { TextButton({ asked = false }) { Text(stringResource(R.string.cancel)) } },
        confirmButton = {
            TextButton({
                asked = false
                scope.launch { withContext(Dispatchers.IO) { app.link.unlink(); app.unlinked() }; tick++ }
            }) { Text(stringResource(R.string.unlink)) }
        },
    )
}

/** No root: how to switch it on by hand, as root managers may refuse without showing a question. */
@Composable
private fun RootHelp(act: MainActivity, asking: Boolean, again: () -> Unit) {
    val m = Root.manager(act)
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(stringResource(if (asking) R.string.root_asking else R.string.c_root_no), color = BAD, fontWeight = FontWeight.SemiBold)
            if (asking) Text(stringResource(R.string.root_tap_grant), style = MaterialTheme.typography.bodyMedium)
            else {
                val steps = when {
                    m == Root.Manager.MAGISK -> listOf(R.string.root_magisk_1, R.string.root_magisk_2, R.string.root_magisk_3, R.string.root_back)
                    m != null -> listOf(R.string.root_other_1, R.string.root_other_2, R.string.root_back)
                    Root.present -> listOf(R.string.root_hidden)
                    else -> listOf(R.string.root_none)
                }
                val name = m?.let { mgr -> act.packageManager.run { getApplicationLabel(getApplicationInfo(mgr.pkg, 0)).toString() } }.orEmpty()
                steps.forEachIndexed { i, s ->
                    val t = stringResource(s, name)
                    Text(if (steps.size > 1) "${i + 1}. $t" else t, style = MaterialTheme.typography.bodyMedium)
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (m != null) Button({ act.packageManager.getLaunchIntentForPackage(m.pkg)?.let(act::startActivity) }) {
                        Text(stringResource(R.string.root_open, name))
                    }
                    OutlinedButton(again) { Text(stringResource(R.string.root_check)) }
                }
            }
        }
    }
}

private val GOOD = Color(0xFF2E9E5B)
private val BAD = Color(0xFFD9822B)

@Composable
private fun Check(ok: Boolean, good: Int, bad: Int, action: Int?, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(if (ok) "✓" else "!", color = if (ok) GOOD else BAD, fontWeight = FontWeight.Bold)
        Text(stringResource(if (ok) good else bad), Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        if (!ok && action != null) TextButton(onClick) { Text(stringResource(action)) }
    }
}
