//! onnxruntime allows one environment per process, and the chrome MCP runs both OCR and
//! call speech: every user takes the environment from here.

pub use ort;
use ort::environment::Environment;
use std::sync::OnceLock;

/// The onnxruntime the image ships for speech (sherpa-onnx).
pub const ORT_LIB: &str = "/usr/local/lib/bia/speech/lib/libonnxruntime.so";

/// The process's environment on `$BIA_ONNXRUNTIME` (else [`ORT_LIB`]), made on first use.
pub fn env() -> Result<&'static Environment, String> {
    static ENV: OnceLock<Result<Environment, String>> = OnceLock::new();
    ENV.get_or_init(|| {
        let lib = std::env::var("BIA_ONNXRUNTIME").unwrap_or_else(|_| ORT_LIB.into());
        ort::init_from(&lib)
            .map_err(|e| format!("onnxruntime {lib}: {e}"))?
            .with_name("bia")
            .build()
            .map_err(|e| format!("onnxruntime: {e}"))
    })
    .as_ref()
    .map_err(Clone::clone)
}
