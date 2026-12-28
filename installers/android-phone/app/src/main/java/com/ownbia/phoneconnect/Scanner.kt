package com.ownbia.phoneconnect

import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.MultiFormatReader
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import java.util.concurrent.Executors

/** The camera with a QR reader; `onText` gets every code it reads, on the main thread. */
@Composable
fun Scanner(modifier: Modifier, onText: (String) -> Unit) {
    val ctx = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val got = rememberUpdatedState(onText)
    val view = remember { PreviewView(ctx) }
    DisposableEffect(owner) {
        val main = ContextCompat.getMainExecutor(ctx)
        val worker = Executors.newSingleThreadExecutor()
        val reader = MultiFormatReader().apply {
            setHints(mapOf(DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE), DecodeHintType.TRY_HARDER to true))
        }
        var gone = false
        var provider: ProcessCameraProvider? = null
        val f = ProcessCameraProvider.getInstance(ctx)
        f.addListener({
            if (gone) return@addListener
            val p = f.get()
            provider = p
            val preview = Preview.Builder().build().apply { surfaceProvider = view.surfaceProvider }
            @Suppress("DEPRECATION")
            val analysis = ImageAnalysis.Builder().setTargetResolution(android.util.Size(1280, 960)).build()
            analysis.setAnalyzer(worker) { img ->
                img.use {
                    val y = it.planes[0]
                    val b = ByteArray(y.buffer.remaining()).also { a -> y.buffer.get(a) }
                    // the last row may be shorter than the stride
                    val rows = minOf(it.height, b.size / y.rowStride)
                    val src = PlanarYUVLuminanceSource(b, y.rowStride, rows, 0, 0, minOf(it.width, y.rowStride), rows, false)
                    val text = runCatching { reader.decodeWithState(BinaryBitmap(HybridBinarizer(src))).text }.getOrNull()
                    reader.reset()
                    if (text != null) main.execute { if (!gone) got.value(text) }
                }
            }
            runCatching {
                p.unbindAll()
                p.bindToLifecycle(owner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
            }.onFailure { android.util.Log.w(TAG, "camera: $it") }
        }, main)
        onDispose { gone = true; provider?.unbindAll(); worker.shutdown() }
    }
    AndroidView({ view }, modifier)
}
