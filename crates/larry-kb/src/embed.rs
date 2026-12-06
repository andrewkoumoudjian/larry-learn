//! Embeddings: model2vec static vectors, downloaded on first use.
//!
//! A static model is one `[vocab, dim]` matrix and a tokenizer: the sentence vector is the (weighted)
//! mean of its token rows, L2-normalised. No attention, no ONNX runtime, no GPU — 256 dimensions at
//! 28 MiB for `potion-base-8M`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use model2vec_rs::model::StaticModel;

use crate::error::{Error, Result};

/// One downloadable embedding model.
#[derive(Debug, Clone, Copy)]
pub struct ModelSpec {
    /// Hugging Face repository id, also the cache directory name.
    pub id: &'static str,
    /// Vector length.
    pub dim: usize,
    /// Licence.
    pub license: &'static str,
    /// `(file, expected bytes)`; the size is the integrity check, since no digest is published with
    /// the file itself. `sha256` of each file is recorded in the research note.
    pub files: &'static [(&'static str, u64)],
}

/// `minishlab/potion-base-8M`: 8 M parameters, 256-dim, MIT, 28 MiB.
pub const POTION_8M: ModelSpec = ModelSpec {
    id: "minishlab/potion-base-8M",
    dim: 256,
    license: "MIT",
    files: &[
        ("config.json", 202),
        ("model.safetensors", 30_236_760),
        ("tokenizer.json", 683_666),
    ],
};

/// A loaded static embedding model.
pub struct Embedder {
    model: StaticModel,
    dir: PathBuf,
    dim: usize,
}

impl Embedder {
    /// Open the default model, downloading it into `cache` when it is not there yet.
    pub fn open(cache: &Path) -> Result<Self> {
        Self::open_with(cache, POTION_8M, None)
    }

    /// Open a specific model.
    pub fn open_with(cache: &Path, spec: ModelSpec, token: Option<&str>) -> Result<Self> {
        let dir = ensure(cache, spec, token)?;
        let model = StaticModel::from_pretrained(&dir, None, None, None)
            .map_err(|error| Error::Model(error.to_string()))?;
        // The config's `seq_length` is not `max_length`, so model2vec-rs would cut at 512 tokens; a
        // 800-token chunk needs room for both halves of the text.
        let model = model.with_max_length(Some(2048));
        Ok(Self {
            model,
            dir,
            dim: spec.dim,
        })
    }

    /// The model directory on disk.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Vector length.
    pub fn dim(&self) -> usize {
        self.dim
    }

    /// Embed many texts (unit vectors).
    pub fn embed(&self, texts: &[String]) -> Vec<Vec<f32>> {
        self.model.encode(texts)
    }

    /// Embed one text.
    pub fn embed_one(&self, text: &str) -> Vec<f32> {
        self.model.encode_single(text)
    }
}

/// Where a model lives inside the cache, downloading any missing file.
///
/// Two subjects opened cold at once, or two windows in the same app, must not fetch 30 MiB twice
/// and must never write each other's temporary file: one process-wide mutex serializes the
/// download, and the staging name is unique to the process and the call, so a leftover from a
/// killed run is never reused. Each file is verified by length — no digest is published beside it —
/// and published by rename, so a reader sees either no file or a whole one.
pub fn ensure(cache: &Path, spec: ModelSpec, token: Option<&str>) -> Result<PathBuf> {
    /// Serializes the downloads below.
    static STAGE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    /// Numbers the staging files, so two downloads of one file cannot pick the same name.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    let dir = cache.join(spec.id.replace('/', "--"));
    std::fs::create_dir_all(&dir).map_err(|error| Error::io(&dir, error))?;
    let present = |path: &Path| std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    for (name, expected) in spec.files {
        let target = dir.join(name);
        if present(&target) == *expected {
            continue;
        }
        let _stage = STAGE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // Again under the lock: the thread that held it before us may have just written this file.
        if present(&target) == *expected {
            continue;
        }
        let bytes = download(spec.id, name, token)?;
        if bytes.len() as u64 != *expected {
            return Err(Error::Model(format!(
                "{}/{}: expected {expected} bytes, got {}",
                spec.id,
                name,
                bytes.len()
            )));
        }
        let call = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let staging = dir.join(format!(".{name}.{}.{call}.part", std::process::id()));
        std::fs::write(&staging, &bytes).map_err(|error| Error::io(&staging, error))?;
        std::fs::rename(&staging, &target).map_err(|error| {
            let _stale = std::fs::remove_file(&staging);
            Error::io(&target, error)
        })?;
    }
    Ok(dir)
}

/// Plain HTTPS from the Hugging Face CDN; no `hf-hub`, no async runtime.
///
/// The agent is built from [`net_trust::agent_config`], so the request trusts the compiled-in roots
/// and the operating system's store (a network that inspects TLS with a company root works).
fn download(repo: &str, file: &str, token: Option<&str>) -> Result<Vec<u8>> {
    let url = format!("https://huggingface.co/{repo}/resolve/main/{file}");
    let agent: ureq::Agent = net_trust::agent_config()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(300)))
        .build()
        .into();
    let mut request = agent.get(&url).header("User-Agent", "larry-learn-kb/0.1");
    if let Some(token) = token {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    let mut response = request
        .call()
        .map_err(|error| Error::Model(format!("{url}: {error}")))?;
    response
        .body_mut()
        .with_config()
        .limit(256 * 1024 * 1024)
        .read_to_vec()
        .map_err(|error| Error::Model(format!("{url}: {error}")))
}

/// Quantise a unit vector to int8 with one scale, for storage.
pub fn quantize(vector: &[f32]) -> (f32, Vec<i8>) {
    let max = vector.iter().fold(0.0f32, |acc, value| acc.max(value.abs()));
    let scale = if max > 0.0 { max / 127.0 } else { 1.0 };
    let data = vector
        .iter()
        .map(|value| (value / scale).round().clamp(-127.0, 127.0) as i8)
        .collect();
    (scale, data)
}

/// Decode an int8 vector and its scale back to floats.
pub fn dequantize(scale: f32, data: &[i8]) -> Vec<f32> {
    data.iter().map(|value| f32::from(*value) * scale).collect()
}

/// Cosine similarity of two unit vectors: the dot product.
pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
