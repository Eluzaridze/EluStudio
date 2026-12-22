use crate::backend::chat::ChatUsage;
use crate::backend::env::{EnvInfo, EnvStage};
use crate::backend::gpu::GpuInfo;
use crate::backend::models::{ModelInfo, RemoteModel};
use crate::backend::server::{MetricsSnapshot, ServerStatus};

#[derive(Clone, Debug)]
pub enum UiEvent {
    EnvChecked(EnvInfo),
    EnvStage(EnvStage),
    EnvLog(String),
    EnvProgress(String),
    EnvFinished(Result<EnvInfo, String>),
    GpuUpdated(Option<GpuInfo>),
    ModelsScanned(Vec<ModelInfo>),
    SearchStarted,
    SearchDone(Result<Vec<RemoteModel>, String>),
    DownloadProgress {
        repo: String,
        done: u64,
        total: u64,
    },
    DownloadFinished {
        repo: String,
        ok: bool,
        error: Option<String>,
        cancelled: bool,
    },
    ServerStatus(ServerStatus),
    ServerLog(String),
    ServerMetrics(MetricsSnapshot),
    ChatDelta {
        conv_id: String,
        delta: String,
        reasoning: String,
    },
    ChatFinished {
        conv_id: String,
        usage: ChatUsage,
        error: Option<String>,
        cancelled: bool,
    },
    #[allow(dead_code)]
    Toast(String),
}
