//! bia's own local model: the prebuilt `llama-server` child running a GGUF on 127.0.0.1,
//! reached like any other brain through its OpenAI-style API (see crate::remote).
use anyhow::Result;
use std::path::{Path, PathBuf};

use crate::config::{ModelCfg, SamplingCfg};
use crate::tune::LlamaPlan;

/// How to start the GGUF when its models.json entry becomes the brain.
#[derive(Clone)]
pub struct LocalSpec {
    pub path: PathBuf,
    pub cfg: ModelCfg,
    pub sampling: SamplingCfg,
    pub plan: LlamaPlan,
}

pub struct ModelInfo {
    pub name: String,
    pub arch: String,
    pub n_params: u64,
    pub size_bytes: u64,
    pub n_ctx_train: u32,
    pub experts: Option<String>,
}

pub struct Llm {
    srv: crate::llama_srv::Server,
    /// The GGUF it runs.
    pub path: PathBuf,
    pub threads: i32,
    pub threads_batch: i32,
    pub device: String,
    pub notes: Vec<String>,
    pub mlock: bool,
    pub n_ctx: usize,
    pub info: ModelInfo,
}

impl Llm {
    /// Its OpenAI-style API (`…/v1`).
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.srv.port())
    }

    pub fn load(
        path: &Path,
        cfg: &ModelCfg,
        _sampling: &SamplingCfg,
        plan: &LlamaPlan,
        mut progress: impl FnMut(f32) -> bool + 'static,
    ) -> Result<Llm> {
        let mut plan = plan.clone();
        plan.ctx = cfg.ctx.max(512);
        if plan.mlock {
            // Inherited by llama-server so it can pin the GGUF.
            crate::sys::allow_mlock();
        }
        let (srv, notes) = crate::llama_srv::start(path, &plan, &mut progress)?;
        let meta = crate::gguf::read(path);
        let mut info = ModelInfo {
            name: if meta.name.is_empty() {
                path.file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default()
            } else {
                meta.name
            },
            arch: if meta.arch.is_empty() {
                "?".into()
            } else {
                meta.arch
            },
            n_params: meta.n_params,
            size_bytes: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
            n_ctx_train: meta.n_ctx_train,
            experts: meta.experts,
        };
        if info.n_ctx_train == 0 {
            info.n_ctx_train = plan.ctx.max(512);
        }
        let n_ctx = srv.n_ctx().unwrap_or(plan.ctx).max(512);
        let device = srv.name.clone();
        Ok(Llm {
            srv,
            path: path.to_path_buf(),
            threads: plan.threads,
            threads_batch: plan.threads_batch,
            device,
            notes,
            mlock: plan.mlock,
            n_ctx: n_ctx as usize,
            info,
        })
    }

    pub fn clamp_ctx(want: u32, n_ctx_train: u32) -> u32 {
        want.max(512).min(n_ctx_train.max(512))
    }

    /// Drop the KV cache, allocate `n_ctx` (clamped to the model's train window). On failure the
    /// previous window is loaded again. Returns the window that is actually live.
    pub fn reload_ctx(&mut self, n_ctx: u32) -> Result<u32> {
        let prev = self.n_ctx as u32;
        let want = Self::clamp_ctx(n_ctx, self.info.n_ctx_train);
        if want == prev {
            return Ok(want);
        }
        let live = self.srv.restart(want, &mut |_| true)?;
        self.n_ctx = live as usize;
        Ok(live)
    }
}
