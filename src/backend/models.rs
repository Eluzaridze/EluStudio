use crate::backend::env;
use crate::backend::gpu;
use crate::backend::worker;
use crate::config::{self, Config, short_model_name};
use crate::events::UiEvent;
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;

static SCAN_GENERATION: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FitLevel {
    Fits,
    Tight,
    TooBig,
    Unknown,
}

impl FitLevel {
    pub fn key(self) -> &'static str {
        match self {
            Self::Fits => "fit_fits",
            Self::Tight => "fit_tight",
            Self::TooBig => "fit_too_big",
            Self::Unknown => "fit_unknown",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelSource {
    Cache,
    Directory,
    Auto,
}

#[derive(Clone, Debug)]
pub struct ModelInfo {
    pub id: String,
    pub path: Option<PathBuf>,
    pub source: ModelSource,
    pub display_name: String,
    pub quant: Option<String>,
    pub size_bytes: u64,
    pub params_b: Option<f64>,
    pub max_model_len: Option<u32>,
    #[allow(dead_code)]
    pub recommended_max_len: Option<u32>,
    pub architecture: Option<String>,
    pub fit: FitLevel,
    pub deletable: bool,
    pub has_gguf: bool,
    pub has_safetensors: bool,
}

impl ModelInfo {
    pub fn gguf_only(&self) -> bool {
        self.has_gguf && !self.has_safetensors
    }
}

#[derive(Clone, Debug)]
pub struct RemoteModel {
    pub id: String,
    pub downloads: Option<u64>,
    pub likes: Option<u64>,
    pub tags: Vec<String>,
    pub gated: bool,
    pub quant: Option<String>,
}

#[derive(Clone, Debug)]
pub struct RemoteFile {
    pub name: String,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct RemoteModelInfo {
    #[allow(dead_code)]
    pub repo: String,
    pub files: Vec<RemoteFile>,
    pub total_size: u64,
    pub has_gguf: bool,
    pub has_safetensors: bool,
}

pub fn detect_quant(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let checks = [
        ("awq", "AWQ"),
        ("gptq", "GPTQ"),
        ("fp8", "FP8"),
        ("w8a8", "INT8"),
        ("int8", "INT8"),
        ("w4a16", "INT4"),
        ("int4", "INT4"),
        ("bnb-4bit", "NF4"),
        ("bitsandbytes", "NF4"),
        ("gguf", "GGUF"),
    ];
    for (needle, label) in checks {
        if lower.contains(needle) {
            return Some(label.to_string());
        }
    }
    None
}

fn normalize_quant(method: &str) -> String {
    let lower = method.to_lowercase();
    match lower.as_str() {
        "awq" => "AWQ".to_string(),
        "gptq" => "GPTQ".to_string(),
        "fp8" => "FP8".to_string(),
        "bitsandbytes" => "NF4".to_string(),
        "compressed-tensors" => "Compressed".to_string(),
        _ => method.to_uppercase(),
    }
}

fn quant_bits(quant: Option<&str>) -> f64 {
    match quant {
        Some(q)
            if q.contains("AWQ")
                || q.contains("GPTQ")
                || q.contains("INT4")
                || q.contains("NF4")
                || q.contains("GGUF") =>
        {
            4.0
        }
        Some(q) if q.contains("FP8") || q.contains("INT8") => 8.0,
        _ => 16.0,
    }
}

pub fn estimate_fit(
    size_bytes: u64,
    config: &Value,
    gpu_total: u64,
    util: f64,
) -> (FitLevel, Option<u32>) {
    if gpu_total == 0 {
        return (FitLevel::Unknown, None);
    }
    let layers = config
        .get("num_hidden_layers")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as f64;
    let hidden = config
        .get("hidden_size")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as f64;
    let heads = config
        .get("num_attention_heads")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as f64;
    let kv_heads = config
        .get("num_key_value_heads")
        .and_then(|v| v.as_u64())
        .unwrap_or(heads as u64) as f64;
    let head_dim = config
        .get("head_dim")
        .and_then(|v| v.as_u64())
        .map(|v| v as f64)
        .unwrap_or_else(|| if heads > 0.0 { hidden / heads } else { 0.0 });
    let kv_bytes_per_token = 2.0 * layers * kv_heads * head_dim * 2.0;
    let max_len_config = config
        .get("max_position_embeddings")
        .and_then(|v| v.as_u64())
        .or_else(|| config.get("max_model_len").and_then(|v| v.as_u64()))
        .unwrap_or(4096)
        .min(1_048_576) as f64;
    let util = if util > 0.0 {
        util.clamp(0.1, 0.99)
    } else {
        0.9
    };
    let avail = gpu_total as f64 * util;
    let overhead = 1.2 * 1024.0 * 1024.0 * 1024.0;
    let budget = avail - size_bytes as f64 - overhead;
    if kv_bytes_per_token <= 0.0 {
        let target = max_len_config.min(4096.0);
        return if budget > 0.0 {
            (FitLevel::Fits, Some(target as u32))
        } else {
            (FitLevel::TooBig, None)
        };
    }
    let mut rec = if budget > 0.0 {
        (budget / kv_bytes_per_token).floor()
    } else {
        0.0
    };
    rec = rec.min(max_len_config);
    rec = (rec / 256.0).floor() * 256.0;
    let rec_len = if rec >= 256.0 { Some(rec as u32) } else { None };
    let target = max_len_config.min(4096.0);
    let fit = if rec < 256.0 {
        FitLevel::TooBig
    } else if rec >= target {
        FitLevel::Fits
    } else {
        FitLevel::Tight
    };
    (fit, rec_len)
}

fn dir_size_and_flags(path: &Path) -> (u64, bool, bool) {
    let mut stack = vec![path.to_path_buf()];
    let mut size = 0u64;
    let mut has_gguf = false;
    let mut has_safetensors = false;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name == ".no_exist" {
                continue;
            }
            let child = entry.path();
            let Ok(meta) = fs::metadata(&child) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(child);
            } else if meta.is_file() {
                size = size.saturating_add(meta.len());
                let lower = name.to_lowercase();
                if lower.ends_with(".gguf") {
                    has_gguf = true;
                }
                if lower.ends_with(".safetensors") {
                    has_safetensors = true;
                }
            }
        }
    }
    (size, has_gguf, has_safetensors)
}

pub fn model_dir_in_cache(cfg: &Config, repo: &str) -> Option<PathBuf> {
    let dir_name = format!("models--{}", repo.replace('/', "--"));
    let base = cfg.hf_cache_dir().join(dir_name);
    if !base.is_dir() {
        return None;
    }
    let main_ref = base.join("refs/main");
    if let Ok(hash) = fs::read_to_string(&main_ref) {
        let snapshot = base.join("snapshots").join(hash.trim());
        if snapshot.is_dir() {
            return Some(snapshot);
        }
    }
    let snapshots = base.join("snapshots");
    let mut candidates: Vec<PathBuf> = fs::read_dir(&snapshots)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    candidates.sort();
    candidates.into_iter().next()
}

fn inspect_model_dir(
    path: &Path,
    id: &str,
    display_name: &str,
    source: ModelSource,
    deletable: bool,
    gpu_total: u64,
    util: f64,
) -> ModelInfo {
    let config = fs::read_to_string(path.join("config.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let (size_bytes, has_gguf, has_safetensors) = dir_size_and_flags(path);
    let mut max_model_len = None;
    let mut architecture = None;
    let mut quant = detect_quant(id);
    if let Some(cfg_value) = &config {
        if let Some(value) = cfg_value
            .get("max_position_embeddings")
            .or_else(|| cfg_value.get("max_model_len"))
            .and_then(|v| v.as_u64())
        {
            max_model_len = Some(value.min(1_048_576) as u32);
        }
        if let Some(value) = cfg_value
            .get("architectures")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.first())
            .and_then(|v| v.as_str())
        {
            architecture = Some(value.to_string());
        }
        if let Some(method) = cfg_value
            .pointer("/quantization_config/quant_method")
            .and_then(|v| v.as_str())
        {
            quant = Some(normalize_quant(method));
        }
    }
    if quant.is_none() {
        quant = detect_quant(&path.to_string_lossy());
    }
    let (fit, recommended_max_len) = match &config {
        Some(value) => estimate_fit(size_bytes, value, gpu_total, util),
        None => (FitLevel::Unknown, None),
    };
    let bits = quant_bits(quant.as_deref());
    let params_b = if size_bytes > 0 {
        Some(size_bytes as f64 * 8.0 / bits / 1e9)
    } else {
        None
    };
    ModelInfo {
        id: id.to_string(),
        path: Some(path.to_path_buf()),
        source,
        display_name: display_name.to_string(),
        quant,
        size_bytes,
        params_b,
        max_model_len,
        recommended_max_len,
        architecture,
        fit,
        deletable,
        has_gguf,
        has_safetensors,
    }
}

const SKIP_SCAN_DIRS: &[&str] = &[
    "node_modules",
    ".git",
    ".svn",
    ".hg",
    "__pycache__",
    ".venv",
    "venv",
    "env",
    "site-packages",
    "target",
    ".cache",
    ".local",
    ".config",
    ".cargo",
    ".rustup",
    ".npm",
    ".pnpm-store",
    "snap",
    "proc",
    "sys",
    "dev",
    "run",
    "tmp",
    "lost+found",
];

fn snapshot_repo_name(path: &Path) -> Option<String> {
    let snapshots = path.parent()?;
    if snapshots.file_name()? != "snapshots" {
        return None;
    }
    let base = snapshots.parent()?.file_name()?.to_string_lossy();
    let rest = base.strip_prefix("models--")?;
    Some(rest.replacen("--", "/", 1))
}

fn auto_scan_roots() -> Vec<(PathBuf, usize)> {
    let home = config::home_dir();
    let mut roots: Vec<(PathBuf, usize)> = Vec::new();
    roots.push((config::models_dir(), 5));
    for name in [
        "models",
        "Models",
        "LLM",
        "LLMs",
        "llm",
        "llms",
        "AI",
        "ai",
        "AI Models",
        "models_dir",
        "text-generation-webui/models",
    ] {
        roots.push((home.join(name), 4));
    }
    for name in ["Downloads", "Documents", "Desktop"] {
        roots.push((home.join(name), 3));
    }
    roots.push((home.join(".cache/lm-studio/models"), 4));
    roots.push((home.join(".lmstudio/models"), 4));
    roots.push((home.join(".local/share/models"), 4));
    roots.push((PathBuf::from("/opt/models"), 3));
    roots.push((PathBuf::from("/models"), 3));
    let mut seen = HashSet::new();
    roots
        .into_iter()
        .filter(|(path, _)| path.is_dir())
        .filter(|(path, _)| {
            let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.clone());
            seen.insert(canonical)
        })
        .collect()
}

fn collect_model_dirs(root: &Path, max_depth: usize, budget: &mut usize, out: &mut Vec<PathBuf>) {
    if *budget == 0 {
        return;
    }
    if is_model_dir(root) {
        out.push(root.to_path_buf());
        return;
    }
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if *budget == 0 {
            break;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if *budget == 0 {
                break;
            }
            let child = entry.path();
            if !child.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || SKIP_SCAN_DIRS.contains(&name.as_str()) {
                continue;
            }
            *budget = budget.saturating_sub(1);
            if is_model_dir(&child) {
                out.push(child);
            } else if depth + 1 < max_depth {
                stack.push((child, depth + 1));
            }
        }
    }
}

struct ModelScan<'a> {
    out: &'a mut Vec<ModelInfo>,
    seen: &'a mut HashSet<PathBuf>,
    gpu_total: u64,
    util: f64,
}

impl ModelScan<'_> {
    fn push(
        &mut self,
        path: &Path,
        id: &str,
        display: String,
        source: ModelSource,
        deletable: bool,
    ) {
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if !self.seen.insert(canonical) {
            return;
        }
        self.out.push(inspect_model_dir(
            path,
            id,
            &display,
            source,
            deletable,
            self.gpu_total,
            self.util,
        ));
    }
}

fn contains_model_weights(path: &Path, depth: usize) -> bool {
    if depth > 3 {
        return false;
    }
    let Ok(entries) = fs::read_dir(path) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if contains_model_weights(&path, depth + 1) {
                return true;
            }
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if [".safetensors", ".gguf", ".bin", ".pt", ".pth", ".onnx"]
            .iter()
            .any(|extension| name.ends_with(extension))
        {
            return true;
        }
    }
    false
}

fn is_model_dir(path: &Path) -> bool {
    if path.join("config.json").is_file() {
        return contains_model_weights(path, 0);
    }
    let Ok(entries) = fs::read_dir(path) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        if !path.is_file() {
            return false;
        }
        let name = entry.file_name().to_string_lossy().to_lowercase();
        [".safetensors", ".gguf"]
            .iter()
            .any(|extension| name.ends_with(extension))
    })
}

pub fn scan_local_models(cfg: &Config) -> Vec<ModelInfo> {
    let gpu = gpu::gpu_info();
    let gpu_total = gpu.as_ref().map_or(0, |g| g.memory_total);
    let util = if cfg.launch.gpu_memory_utilization > 0.0 {
        cfg.launch.gpu_memory_utilization
    } else {
        0.9
    };
    let mut out = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut scan = ModelScan {
        out: &mut out,
        seen: &mut seen,
        gpu_total,
        util,
    };
    let mut budget = 20_000usize;

    let hub = cfg.hf_cache_dir();
    if let Ok(entries) = fs::read_dir(&hub) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Some(rest) = name.strip_prefix("models--") else {
                continue;
            };
            let repo = rest.replacen("--", "/", 1);
            let Some(snapshot) = model_dir_in_cache(cfg, &repo) else {
                continue;
            };
            if !is_model_dir(&snapshot) {
                continue;
            }
            scan.push(
                &snapshot,
                &repo,
                short_model_name(&repo),
                ModelSource::Cache,
                true,
            );
        }
    }

    for raw in &cfg.extra_model_dirs {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let dir = PathBuf::from(raw);
        if !dir.is_dir() || budget == 0 {
            continue;
        }
        let mut found = Vec::new();
        collect_model_dirs(&dir, 4, &mut budget, &mut found);
        for path in found {
            let id = path.to_string_lossy().to_string();
            let display = snapshot_repo_name(&path)
                .map(|repo| short_model_name(&repo))
                .unwrap_or_else(|| short_model_name(&id));
            scan.push(&path, &id, display, ModelSource::Directory, false);
        }
    }

    for (root, max_depth) in auto_scan_roots() {
        if budget == 0 {
            break;
        }
        let mut found = Vec::new();
        collect_model_dirs(&root, max_depth, &mut budget, &mut found);
        for path in found {
            let id = path.to_string_lossy().to_string();
            let display = snapshot_repo_name(&path)
                .map(|repo| short_model_name(&repo))
                .unwrap_or_else(|| short_model_name(&id));
            scan.push(&path, &id, display, ModelSource::Auto, false);
        }
    }

    out.sort_by(|a, b| {
        a.display_name
            .to_lowercase()
            .cmp(&b.display_name.to_lowercase())
    });
    out
}

pub fn scan_local_async(cfg: Config, tx: Sender<UiEvent>) {
    let generation = SCAN_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    thread::spawn(move || {
        let models = scan_local_models(&cfg);
        if generation == SCAN_GENERATION.load(Ordering::SeqCst) {
            let _ = tx.send(UiEvent::ModelsScanned(models));
        }
    });
}

pub fn delete_model(cfg: &Config, model: &ModelInfo) -> Result<(), String> {
    if !model.deletable {
        return Err("not managed by EluStudio".to_string());
    }
    let hub = fs::canonicalize(cfg.hf_cache_dir()).map_err(|e| e.to_string())?;
    let dir_name = format!("models--{}", model.id.replace('/', "--"));
    let target = cfg.hf_cache_dir().join(dir_name);
    let canonical = fs::canonicalize(&target).map_err(|e| e.to_string())?;
    if !canonical.starts_with(&hub) {
        return Err("refusing to delete outside the Hugging Face cache".to_string());
    }
    fs::remove_dir_all(&canonical).map_err(|e| e.to_string())
}

pub fn parse_search_result(data: &Value) -> Vec<RemoteModel> {
    let Some(items) = data.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        let id = item
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if id.is_empty() {
            continue;
        }
        let tags: Vec<String> = item
            .get("tags")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let lower_id = id.to_lowercase();
        let has_gguf =
            lower_id.contains("gguf") || tags.iter().any(|t| t.eq_ignore_ascii_case("gguf"));
        if has_gguf {
            continue;
        }
        let quant = detect_quant(&id).or_else(|| tags.iter().find_map(|t| detect_quant(t)));
        let gated = item
            .get("gated")
            .map(|v| match v {
                Value::Bool(b) => *b,
                Value::String(s) => !s.is_empty(),
                _ => false,
            })
            .unwrap_or(false);
        out.push(RemoteModel {
            id,
            downloads: item.get("downloads").and_then(|v| v.as_u64()),
            likes: item.get("likes").and_then(|v| v.as_u64()),
            tags: tags.into_iter().take(8).collect(),
            gated,
            quant,
        });
    }
    out
}

pub fn search_remote_async(python: PathBuf, query: String, tx: Sender<UiEvent>) {
    thread::spawn(move || {
        let _ = tx.send(UiEvent::SearchStarted);
        let args = serde_json::json!({ "query": query });
        let result = match worker::run_worker(&python, "search", &args) {
            Ok(data) => Ok(parse_search_result(&data)),
            Err(err) => Err(err),
        };
        let _ = tx.send(UiEvent::SearchDone(result));
    });
}

pub fn parse_model_info(repo: &str, data: &Value) -> Result<RemoteModelInfo, String> {
    let files: Vec<RemoteFile> = data
        .get("files")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    Some(RemoteFile {
                        name: item.get("name")?.as_str()?.to_string(),
                        size: item.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let total_size = data
        .get("total_size")
        .and_then(|v| v.as_u64())
        .unwrap_or_else(|| files.iter().map(|f| f.size).sum());
    Ok(RemoteModelInfo {
        repo: repo.to_string(),
        files,
        total_size,
        has_gguf: data
            .get("has_gguf")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        has_safetensors: data
            .get("has_safetensors")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    })
}

pub fn fetch_remote_model_info(
    python: &Path,
    repo: &str,
    cache_dir: &Path,
    token: Option<&str>,
) -> Result<RemoteModelInfo, String> {
    let args = serde_json::json!({
        "repo": repo,
        "cache_dir": cache_dir.to_string_lossy(),
        "token": token.unwrap_or(""),
    });
    let data = worker::run_worker(python, "model_info", &args)?;
    parse_model_info(repo, &data)
}

pub fn start_download(
    python: PathBuf,
    repo: String,
    cfg: Config,
    tx: Sender<UiEvent>,
    cancel: Arc<AtomicBool>,
    pid_slot: Arc<Mutex<Option<u32>>>,
) {
    thread::spawn(move || {
        let cache_dir = cfg.hf_cache_dir();
        let token = cfg.hf_token_trimmed();
        let info = match fetch_remote_model_info(&python, &repo, &cache_dir, token.as_deref()) {
            Ok(info) => info,
            Err(err) => {
                let _ = tx.send(UiEvent::DownloadFinished {
                    repo,
                    ok: false,
                    error: Some(err),
                    cancelled: false,
                });
                return;
            }
        };
        if info.has_gguf && !info.has_safetensors {
            let _ = tx.send(UiEvent::DownloadFinished {
                repo,
                ok: false,
                error: Some("GGUF_ONLY".to_string()),
                cancelled: false,
            });
            return;
        }
        let _ = tx.send(UiEvent::DownloadProgress {
            repo: repo.clone(),
            done: 0,
            total: info.total_size,
        });
        let files: Vec<Value> = info
            .files
            .iter()
            .map(|f| serde_json::json!({ "name": f.name, "size": f.size }))
            .collect();
        let args = serde_json::json!({
            "repo": repo,
            "files": files,
            "cache_dir": cache_dir.to_string_lossy(),
            "token": token.unwrap_or_default(),
        });
        let tx_progress = tx.clone();
        let repo_progress = repo.clone();
        let tx_exit = tx.clone();
        let repo_exit = repo.clone();
        let cancel_exit = cancel.clone();
        let result = worker::spawn_worker_stream(
            &python,
            "download",
            &args,
            cancel,
            pid_slot,
            move |value| {
                let done = value.get("done").and_then(|v| v.as_u64()).unwrap_or(0);
                let total = value.get("total").and_then(|v| v.as_u64()).unwrap_or(0);
                let _ = tx_progress.send(UiEvent::DownloadProgress {
                    repo: repo_progress.clone(),
                    done,
                    total,
                });
            },
            move |result| {
                let cancelled = cancel_exit.load(Ordering::SeqCst);
                match result {
                    Ok(_) => {
                        let _ = tx_exit.send(UiEvent::DownloadFinished {
                            repo: repo_exit,
                            ok: true,
                            error: None,
                            cancelled: false,
                        });
                    }
                    Err(err) => {
                        let _ = tx_exit.send(UiEvent::DownloadFinished {
                            repo: repo_exit,
                            ok: false,
                            error: if cancelled { None } else { Some(err) },
                            cancelled,
                        });
                    }
                }
            },
        );
        if let Err(err) = result {
            let _ = tx.send(UiEvent::DownloadFinished {
                repo,
                ok: false,
                error: Some(err),
                cancelled: false,
            });
        }
    });
}

pub fn cancel_download(cancel: &Arc<AtomicBool>, pid_slot: &Arc<Mutex<Option<u32>>>) {
    cancel.store(true, Ordering::SeqCst);
    let pid = *pid_slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(pid) = pid {
        crate::backend::kill_pgid(pid, libc::SIGKILL);
    }
}

#[allow(dead_code)]
pub fn python_for(cfg: &Config) -> Option<PathBuf> {
    env::resolve_python(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn quant_detection() {
        assert_eq!(detect_quant("Qwen3-8B-AWQ").as_deref(), Some("AWQ"));
        assert_eq!(
            detect_quant("meta-llama/Llama-3-GPTQ-Int4").as_deref(),
            Some("GPTQ")
        );
        assert_eq!(detect_quant("model-fp8").as_deref(), Some("FP8"));
        assert_eq!(detect_quant("plain-model"), None);
    }

    #[test]
    fn fit_estimation_basic() {
        let config = json!({
            "num_hidden_layers": 32,
            "hidden_size": 4096,
            "num_attention_heads": 32,
            "num_key_value_heads": 8,
            "max_position_embeddings": 32768
        });
        let gpu_total = 8 * 1024 * 1024 * 1024u64;
        // 4 GB weights should fit comfortably in 8 GB with 0.9 utilization
        let (fit, rec) = estimate_fit(4_000_000_000, &config, gpu_total, 0.9);
        assert_eq!(fit, FitLevel::Fits);
        assert!(rec.unwrap() >= 4096);
        // 7.8 GB weights cannot fit
        let (fit, rec) = estimate_fit(7_800_000_000, &config, gpu_total, 0.9);
        assert_eq!(fit, FitLevel::TooBig);
        assert!(rec.is_none());
        // No GPU
        let (fit, _) = estimate_fit(1_000_000, &config, 0, 0.9);
        assert_eq!(fit, FitLevel::Unknown);
    }

    #[test]
    fn parse_search_filters_gguf() {
        let data = json!([
            {"id": "org/model-awq", "downloads": 100, "likes": 5, "tags": ["transformers", "awq"], "gated": false},
            {"id": "unsloth/model-GGUF", "downloads": 500, "likes": 10, "tags": ["gguf"], "gated": false},
            {"id": "org/gated-model", "downloads": 50, "tags": [], "gated": "manual"}
        ]);
        let parsed = parse_search_result(&data);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].id, "org/model-awq");
        assert_eq!(parsed[0].quant.as_deref(), Some("AWQ"));
        assert!(parsed[1].gated);
    }

    #[test]
    fn parse_remote_info() {
        let data = json!({
            "files": [{"name": "config.json", "size": 500}, {"name": "model.safetensors", "size": 1000}],
            "total_size": 1500,
            "has_gguf": false,
            "has_safetensors": true
        });
        let info = parse_model_info("org/model", &data).unwrap();
        assert_eq!(info.repo, "org/model");
        assert_eq!(info.files.len(), 2);
        assert_eq!(info.total_size, 1500);
        assert!(info.has_safetensors);
    }

    #[test]
    fn model_dir_detects_weights_with_or_without_config() {
        let root =
            std::env::temp_dir().join(format!("elustudio-model-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("config.json"), "{}").unwrap();
        assert!(!is_model_dir(&root));
        fs::write(root.join("model.gguf"), b"weights").unwrap();
        assert!(is_model_dir(&root));
        fs::remove_file(root.join("model.gguf")).unwrap();
        fs::write(root.join("model.safetensors"), b"weights").unwrap();
        assert!(is_model_dir(&root));
        fs::remove_dir_all(&root).unwrap();
    }
}
