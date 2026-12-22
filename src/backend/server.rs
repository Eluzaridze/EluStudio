use crate::backend::env;
use crate::backend::gpu;
use crate::backend::{kill_pgid, pid_alive, strip_ansi};
use crate::config::{Config, LaunchSettings, data_dir};
use crate::events::UiEvent;
use reqwest::blocking::Client;
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const LOG_LIMIT: usize = 2000;

#[derive(Clone, Debug, PartialEq)]
pub enum ServerPhase {
    Stopped,
    Starting {
        phase_key: &'static str,
        progress: Option<u8>,
    },
    Running,
    Stopping,
    Failed(String),
}

impl ServerPhase {
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Starting { .. } | Self::Running | Self::Stopping)
    }
}

#[derive(Clone, Debug)]
pub struct ServerStatus {
    pub phase: ServerPhase,
    pub host: String,
    pub port: u16,
    pub model: String,
    pub served_name: String,
    pub api_key: String,
    pub pid: Option<u32>,
    #[allow(dead_code)]
    pub started_at: Option<u64>,
}

impl Default for ServerStatus {
    fn default() -> Self {
        Self {
            phase: ServerPhase::Stopped,
            host: "127.0.0.1".to_string(),
            port: 8000,
            model: String::new(),
            served_name: String::new(),
            api_key: String::new(),
            pid: None,
            started_at: None,
        }
    }
}

impl ServerStatus {
    pub fn endpoint_host(&self) -> String {
        match self.host.as_str() {
            "" | "0.0.0.0" | "::" => "127.0.0.1".to_string(),
            other => other.to_string(),
        }
    }

    pub fn base_url(&self) -> String {
        format!("http://{}:{}", self.endpoint_host(), self.port)
    }
}

#[derive(Clone, Debug, Default)]
pub struct MetricsSnapshot {
    pub requests_running: Option<f64>,
    pub requests_waiting: Option<f64>,
    pub kv_cache_pct: Option<f64>,
    pub tokens_per_sec: Option<f64>,
    pub gpu_used: Option<u64>,
    pub gpu_total: Option<u64>,
}

pub struct ServerCtl {
    pub status: ServerStatus,
    pub desired_running: bool,
    pub logs: VecDeque<String>,
    pub metrics: MetricsSnapshot,
}

pub fn new_ctl(cfg: &Config) -> Arc<Mutex<ServerCtl>> {
    Arc::new(Mutex::new(ServerCtl {
        status: ServerStatus {
            host: cfg.host.clone(),
            port: cfg.port,
            ..Default::default()
        },
        desired_running: false,
        logs: VecDeque::new(),
        metrics: MetricsSnapshot::default(),
    }))
}

pub fn build_args(settings: &LaunchSettings, host: &str, port: u16) -> Result<Vec<String>, String> {
    let model = settings.model.trim();
    if model.is_empty() {
        return Err("err_no_model".to_string());
    }
    let mut args: Vec<String> = Vec::new();
    args.push("--model".to_string());
    args.push(model.to_string());
    if !settings.served_name.trim().is_empty() {
        args.push("--served-model-name".to_string());
        args.push(settings.served_name.trim().to_string());
    }
    let host = if host.trim().is_empty() {
        "127.0.0.1"
    } else {
        host.trim()
    };
    args.push("--host".to_string());
    args.push(host.to_string());
    args.push("--port".to_string());
    args.push(port.to_string());
    if settings.max_model_len > 0 {
        args.push("--max-model-len".to_string());
        args.push(settings.max_model_len.to_string());
    }
    if settings.gpu_memory_utilization > 0.0 {
        args.push("--gpu-memory-utilization".to_string());
        args.push(format!(
            "{:.2}",
            settings.gpu_memory_utilization.clamp(0.05, 1.0)
        ));
    }
    if settings.max_num_seqs > 0 {
        args.push("--max-num-seqs".to_string());
        args.push(settings.max_num_seqs.to_string());
    }
    let dtype = settings.dtype.trim();
    if !dtype.is_empty() && dtype != "auto" {
        args.push("--dtype".to_string());
        args.push(dtype.to_string());
    }
    let quantization = settings.quantization.trim();
    if !quantization.is_empty() {
        args.push("--quantization".to_string());
        args.push(quantization.to_string());
    }
    if settings.enforce_eager {
        args.push("--enforce-eager".to_string());
    }
    if settings.trust_remote_code {
        args.push("--trust-remote-code".to_string());
    }
    if settings.tensor_parallel > 1 {
        args.push("--tensor-parallel-size".to_string());
        args.push(settings.tensor_parallel.to_string());
    }
    if !settings.api_key.trim().is_empty() {
        args.push("--api-key".to_string());
        args.push(settings.api_key.trim().to_string());
    }
    let extra = settings.extra_args.trim();
    if !extra.is_empty() {
        let parts = shell_words::split(extra).map_err(|_| "err_bad_args".to_string())?;
        args.extend(parts);
    }
    Ok(args)
}

fn shell_join(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            if arg.is_empty()
                || arg
                    .chars()
                    .any(|c| c.is_whitespace() || matches!(c, '\'' | '"' | '$' | '`' | '\\'))
            {
                format!("'{}'", arg.replace('\'', "'\\''"))
            } else {
                arg.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn redacted_command(settings: &LaunchSettings, host: &str, port: u16) -> String {
    match build_args(settings, host, port) {
        Ok(mut args) => {
            let mut index = 0;
            while index + 1 < args.len() {
                if args[index] == "--api-key" {
                    args[index + 1] = "***".to_string();
                }
                index += 1;
            }
            format!("vllm serve {}", shell_join(&args))
        }
        Err(key) => format!("vllm serve ({key})"),
    }
}

fn resolve_command(cfg: &Config) -> Result<Vec<String>, String> {
    let python = env::resolve_python(cfg).ok_or_else(|| "err_env_not_ready".to_string())?;
    if let Some(parent) = python.parent() {
        let vllm_bin = parent.join("vllm");
        if vllm_bin.is_file() {
            return Ok(vec![vllm_bin.to_string_lossy().to_string()]);
        }
    }
    Ok(vec![
        python.to_string_lossy().to_string(),
        "-m".to_string(),
        "vllm.entrypoints.cli.main".to_string(),
    ])
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn port_available(host: &str, port: u16) -> bool {
    std::net::TcpListener::bind((host, port)).is_ok()
}

pub fn spawn_server(
    cfg: &Config,
    settings: &LaunchSettings,
    tx: Sender<UiEvent>,
    ctl: Arc<Mutex<ServerCtl>>,
) -> Result<(), String> {
    {
        let guard = ctl.lock().unwrap_or_else(|e| e.into_inner());
        if guard.status.phase.is_active() {
            return Err("err_server_busy".to_string());
        }
    }
    let host = if cfg.host.trim().is_empty() {
        "127.0.0.1".to_string()
    } else {
        cfg.host.trim().to_string()
    };
    let port = cfg.port;
    let command = resolve_command(cfg)?;
    let args = build_args(settings, &host, port)?;
    if !port_available(&host, port) {
        return Err("hint_port_in_use".to_string());
    }

    let mut cmd = Command::new(&command[0]);
    if command.len() > 1 {
        cmd.args(&command[1..]);
    }
    cmd.arg("serve").args(&args);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    cmd.env("PYTHONUNBUFFERED", "1");
    cmd.env("HF_HUB_DISABLE_TELEMETRY", "1");
    if !cfg.hf_home.trim().is_empty() {
        cmd.env("HF_HOME", cfg.hf_home.trim());
    }
    if let Some(token) = cfg.hf_token_trimmed() {
        cmd.env("HF_TOKEN", token);
    }
    if !settings.cuda_devices.trim().is_empty() {
        cmd.env("CUDA_VISIBLE_DEVICES", settings.cuda_devices.trim());
    }
    let workdir = data_dir();
    let _ = fs::create_dir_all(&workdir);
    cmd.current_dir(&workdir);

    let mut child = cmd.spawn().map_err(|e| format!("err_spawn: {e}"))?;
    let pid = child.id();
    let api_key = settings.api_key.trim().to_string();
    let served_name = settings.display_name();
    let model = settings.model.trim().to_string();
    let started_at = now_secs();

    let status = {
        let mut guard = ctl.lock().unwrap_or_else(|e| e.into_inner());
        guard.desired_running = true;
        guard.logs.clear();
        guard.metrics = MetricsSnapshot::default();
        guard.status = ServerStatus {
            phase: ServerPhase::Starting {
                phase_key: "phase_starting",
                progress: None,
            },
            host: host.clone(),
            port,
            model: model.clone(),
            served_name,
            api_key: api_key.clone(),
            pid: Some(pid),
            started_at: Some(started_at),
        };
        guard.status.clone()
    };
    let _ = tx.send(UiEvent::ServerStatus(status));
    let preview = redacted_command(settings, &host, port);
    let _ = tx.send(UiEvent::ServerLog(format!(
        "[EluStudio] launching: {preview}"
    )));

    if let Some(pipe) = child.stdout.take() {
        spawn_server_reader(pipe, tx.clone(), ctl.clone(), pid);
    }
    if let Some(pipe) = child.stderr.take() {
        spawn_server_reader(pipe, tx.clone(), ctl.clone(), pid);
    }
    thread::spawn(move || {
        monitor_server(child, pid, tx, ctl, host, port, api_key);
    });
    Ok(())
}

pub fn stop_server(ctl: &Arc<Mutex<ServerCtl>>, tx: &Sender<UiEvent>) {
    let status = {
        let mut guard = ctl.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.status.phase.is_active() {
            return;
        }
        guard.desired_running = false;
        if matches!(
            guard.status.phase,
            ServerPhase::Running | ServerPhase::Starting { .. }
        ) {
            guard.status.phase = ServerPhase::Stopping;
        }
        guard.status.clone()
    };
    let _ = tx.send(UiEvent::ServerStatus(status));
}

pub fn shutdown_blocking(ctl: &Arc<Mutex<ServerCtl>>) {
    let pid = {
        let mut guard = ctl.lock().unwrap_or_else(|e| e.into_inner());
        guard.desired_running = false;
        guard.status.pid
    };
    let Some(pid) = pid else {
        return;
    };
    kill_pgid(pid, libc::SIGTERM);
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && pid_alive(pid) {
        thread::sleep(Duration::from_millis(100));
    }
    if pid_alive(pid) {
        kill_pgid(pid, libc::SIGKILL);
    }
}

fn spawn_server_reader<R: Read + Send + 'static>(
    reader: R,
    tx: Sender<UiEvent>,
    ctl: Arc<Mutex<ServerCtl>>,
    pid: u32,
) {
    thread::spawn(move || {
        for line in BufReader::new(reader).lines().map_while(Result::ok) {
            let clean = strip_ansi(&line);
            if clean.trim().is_empty() {
                continue;
            }
            let clean = env::truncate_chars(clean.trim_end(), 4000);
            let mut changed_status: Option<ServerStatus> = None;
            {
                let mut guard = ctl.lock().unwrap_or_else(|e| e.into_inner());
                if guard.status.pid != Some(pid) {
                    continue;
                }
                if guard.logs.len() >= LOG_LIMIT {
                    guard.logs.pop_front();
                }
                guard.logs.push_back(clean.clone());
                if let ServerPhase::Starting {
                    phase_key: current_key,
                    progress: current_progress,
                } = guard.status.phase.clone()
                    && let Some((key, pct)) = phase_from_line(&clean)
                {
                    let new_progress = if key == current_key {
                        pct.or(current_progress)
                    } else {
                        pct
                    };
                    if key != current_key || new_progress != current_progress {
                        guard.status.phase = ServerPhase::Starting {
                            phase_key: key,
                            progress: new_progress,
                        };
                        changed_status = Some(guard.status.clone());
                    }
                }
            }
            let _ = tx.send(UiEvent::ServerLog(clean));
            if let Some(status) = changed_status {
                let _ = tx.send(UiEvent::ServerStatus(status));
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn monitor_server(
    mut child: Child,
    pid: u32,
    tx: Sender<UiEvent>,
    ctl: Arc<Mutex<ServerCtl>>,
    host: String,
    port: u16,
    api_key: String,
) {
    let Ok(client) = Client::builder()
        .timeout(Duration::from_millis(900))
        .build()
    else {
        return;
    };
    let connect_host = if host.is_empty() || host == "0.0.0.0" || host == "::" {
        "127.0.0.1".to_string()
    } else {
        host
    };
    let base = format!("http://{connect_host}:{port}");
    let mut ready = false;
    let mut stop_time: Option<Instant> = None;
    let mut last_metrics = Instant::now();
    let mut prev_tokens: Option<(f64, Instant)> = None;

    loop {
        match child.try_wait() {
            Ok(Some(exit_status)) => {
                kill_pgid(pid, libc::SIGKILL);
                let (new_status, failed) = {
                    let mut guard = ctl.lock().unwrap_or_else(|e| e.into_inner());
                    if guard.status.pid != Some(pid) {
                        return;
                    }
                    guard.status.pid = None;
                    let desired = guard.desired_running;
                    guard.desired_running = false;
                    if !desired {
                        guard.status.phase = ServerPhase::Stopped;
                        (guard.status.clone(), false)
                    } else {
                        let hint = detect_hint(&guard.logs);
                        guard.status.phase = ServerPhase::Failed(hint.to_string());
                        (guard.status.clone(), true)
                    }
                };
                let _ = tx.send(UiEvent::ServerStatus(new_status));
                if failed {
                    let code = exit_status
                        .code()
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| "signal".to_string());
                    let _ = tx.send(UiEvent::ServerLog(format!(
                        "[EluStudio] server process exited with {code}"
                    )));
                }
                return;
            }
            Ok(None) => {}
            Err(_) => {}
        }

        let desired = ctl
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .desired_running;
        if !desired && stop_time.is_none() {
            kill_pgid(pid, libc::SIGTERM);
            stop_time = Some(Instant::now());
            let status = {
                let mut guard = ctl.lock().unwrap_or_else(|e| e.into_inner());
                guard.status.phase = ServerPhase::Stopping;
                guard.status.clone()
            };
            let _ = tx.send(UiEvent::ServerStatus(status));
        }
        if let Some(since) = stop_time
            && since.elapsed() > Duration::from_secs(15)
        {
            kill_pgid(pid, libc::SIGKILL);
        }

        if !ready && desired && health_ok(&client, &base, &api_key) {
            let status = {
                let mut guard = ctl.lock().unwrap_or_else(|e| e.into_inner());
                if guard.status.pid == Some(pid)
                    && matches!(guard.status.phase, ServerPhase::Starting { .. })
                {
                    guard.status.phase = ServerPhase::Running;
                    Some(guard.status.clone())
                } else {
                    None
                }
            };
            if let Some(status) = status {
                ready = true;
                last_metrics = Instant::now() - Duration::from_secs(3);
                let _ = tx.send(UiEvent::ServerStatus(status));
            }
        }

        if ready && desired && last_metrics.elapsed() >= Duration::from_secs(2) {
            last_metrics = Instant::now();
            let metrics = poll_metrics(&client, &base, &api_key, &mut prev_tokens);
            {
                let mut guard = ctl.lock().unwrap_or_else(|e| e.into_inner());
                if guard.status.pid == Some(pid) {
                    guard.metrics = metrics.clone();
                }
            }
            let _ = tx.send(UiEvent::ServerMetrics(metrics));
        }
        thread::sleep(Duration::from_millis(200));
    }
}

fn http_get(client: &Client, url: &str, api_key: &str) -> Option<reqwest::blocking::Response> {
    let mut request = client.get(url);
    if !api_key.is_empty() {
        request = request.bearer_auth(api_key);
    }
    request.send().ok()
}

fn health_ok(client: &Client, base: &str, api_key: &str) -> bool {
    matches!(http_get(client, &format!("{base}/health"), api_key), Some(resp) if resp.status().is_success())
}

fn poll_metrics(
    client: &Client,
    base: &str,
    api_key: &str,
    prev_tokens: &mut Option<(f64, Instant)>,
) -> MetricsSnapshot {
    let mut snapshot = MetricsSnapshot::default();
    if let Some(gpu) = gpu::gpu_info() {
        snapshot.gpu_used = Some(gpu.memory_used);
        snapshot.gpu_total = Some(gpu.memory_total);
    }
    let Some(response) = http_get(client, &format!("{base}/metrics"), api_key) else {
        return snapshot;
    };
    if !response.status().is_success() {
        return snapshot;
    }
    let Ok(text) = response.text() else {
        return snapshot;
    };
    let map = parse_prometheus(&text);
    snapshot.requests_running = map.get("vllm:num_requests_running").copied();
    snapshot.requests_waiting = map.get("vllm:num_requests_waiting").copied();
    snapshot.kv_cache_pct = map
        .get("vllm:gpu_cache_usage_perc")
        .map(|value| (value * 100.0).clamp(0.0, 100.0));
    let tokens = map
        .get("vllm:generation_tokens_total")
        .or_else(|| map.get("vllm:generation_tokens"))
        .copied()
        .or_else(|| {
            map.iter()
                .find(|(key, _)| key.contains("generation_tokens") && !key.contains("request"))
                .map(|(_, value)| *value)
        });
    if let Some(tokens) = tokens {
        let now = Instant::now();
        if let Some((previous, previous_time)) = *prev_tokens {
            let elapsed = now.duration_since(previous_time).as_secs_f64();
            if elapsed > 0.05 && tokens >= previous {
                snapshot.tokens_per_sec = Some((tokens - previous) / elapsed);
            }
        }
        *prev_tokens = Some((tokens, now));
    }
    snapshot
}

pub fn parse_prometheus(text: &str) -> HashMap<String, f64> {
    let mut map: HashMap<String, f64> = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(first) = line.split_whitespace().next() else {
            continue;
        };
        let name = first.split('{').next().unwrap_or(first);
        let Some(value_token) = line.rsplit(|c: char| c.is_whitespace()).next() else {
            continue;
        };
        let Ok(value) = value_token.parse::<f64>() else {
            continue;
        };
        if value.is_nan() {
            continue;
        }
        *map.entry(name.to_string()).or_insert(0.0) += value;
    }
    map
}

pub fn phase_from_line(line: &str) -> Option<(&'static str, Option<u8>)> {
    let lower = line.to_lowercase();
    if lower.contains("loading weights")
        || lower.contains("loading safetensors")
        || lower.contains("loading model")
    {
        return Some(("phase_loading_weights", parse_percent(line)));
    }
    if lower.contains("capturing cuda graph") || lower.contains("capturing cudagraph") {
        return Some(("phase_capturing_graphs", None));
    }
    if lower.contains("compiling") || lower.contains("torch.compile") {
        return Some(("phase_compiling", None));
    }
    if lower.contains("starting vllm api server")
        || lower.contains("uvicorn running")
        || lower.contains("starting uvicorn")
    {
        return Some(("phase_starting_api", None));
    }
    None
}

fn parse_percent(line: &str) -> Option<u8> {
    let index = line.find('%')?;
    let bytes = &line.as_bytes()[..index];
    let mut start = bytes.len();
    while start > 0 && (bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b'.') {
        start -= 1;
    }
    let number = line[start..index]
        .trim_end_matches('.')
        .parse::<f64>()
        .ok()?;
    Some(number.clamp(0.0, 100.0) as u8)
}

pub fn detect_hint(logs: &VecDeque<String>) -> &'static str {
    let start = logs.len().saturating_sub(300);
    let text = logs
        .iter()
        .skip(start)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n")
        .to_lowercase();
    if text.contains("out of memory") || text.contains("outofmemoryerror") {
        return "hint_oom";
    }
    if text.contains("no available memory for the cache blocks") {
        return "hint_kv_cache";
    }
    if text.contains("larger than the maximum model length") {
        return "hint_max_model_len";
    }
    if text.contains("address already in use") {
        return "hint_port_in_use";
    }
    if text.contains("gatedrepoerror")
        || text.contains("401 client error")
        || text.contains("403 client error")
        || text.contains("repository not found")
    {
        return "hint_hf_token";
    }
    if text.contains("trust_remote_code") {
        return "hint_trust_remote_code";
    }
    if text.contains("no such file or directory") && text.contains("config.json") {
        return "hint_model_not_found";
    }
    "err_server_exited"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> LaunchSettings {
        LaunchSettings {
            model: "Qwen/Qwen3-8B-AWQ".to_string(),
            served_name: "qwen".to_string(),
            max_model_len: 4096,
            gpu_memory_utilization: 0.85,
            max_num_seqs: 8,
            dtype: "bfloat16".to_string(),
            quantization: "awq".to_string(),
            enforce_eager: true,
            trust_remote_code: true,
            tensor_parallel: 2,
            cuda_devices: "0".to_string(),
            api_key: "secret".to_string(),
            extra_args: "--seed 42 --disable-log-requests".to_string(),
        }
    }

    #[test]
    fn builds_expected_args() {
        let args = build_args(&settings(), "127.0.0.1", 8000).unwrap();
        let joined = args.join(" ");
        assert!(joined.contains("--model Qwen/Qwen3-8B-AWQ"));
        assert!(joined.contains("--served-model-name qwen"));
        assert!(joined.contains("--host 127.0.0.1"));
        assert!(joined.contains("--port 8000"));
        assert!(joined.contains("--max-model-len 4096"));
        assert!(joined.contains("--gpu-memory-utilization 0.85"));
        assert!(joined.contains("--max-num-seqs 8"));
        assert!(joined.contains("--dtype bfloat16"));
        assert!(joined.contains("--quantization awq"));
        assert!(joined.contains("--enforce-eager"));
        assert!(joined.contains("--trust-remote-code"));
        assert!(joined.contains("--tensor-parallel-size 2"));
        assert!(joined.contains("--api-key secret"));
        assert!(joined.contains("--seed 42"));
        assert!(joined.contains("--disable-log-requests"));
    }

    #[test]
    fn minimal_args_skip_defaults() {
        let s = LaunchSettings {
            model: "org/model".to_string(),
            ..Default::default()
        };
        let args = build_args(&s, "", 8000).unwrap();
        assert_eq!(
            args,
            vec![
                "--model",
                "org/model",
                "--host",
                "127.0.0.1",
                "--port",
                "8000",
                "--gpu-memory-utilization",
                "0.90"
            ]
        );
    }

    #[test]
    fn rejects_empty_model_and_bad_extra_args() {
        let empty = LaunchSettings::default();
        assert_eq!(
            build_args(&empty, "127.0.0.1", 8000).unwrap_err(),
            "err_no_model"
        );
        let bad = LaunchSettings {
            model: "org/model".to_string(),
            extra_args: "--foo 'unterminated".to_string(),
            ..Default::default()
        };
        assert_eq!(
            build_args(&bad, "127.0.0.1", 8000).unwrap_err(),
            "err_bad_args"
        );
    }

    #[test]
    fn redacts_api_key() {
        let preview = redacted_command(&settings(), "127.0.0.1", 8000);
        assert!(preview.contains("--api-key ***"));
        assert!(!preview.contains("secret"));
    }

    #[test]
    fn parses_metrics() {
        let text = "# HELP vllm:num_requests_running Number of running requests\n\
            vllm:num_requests_running{model_name=\"qwen\"} 2.0\n\
            vllm:num_requests_waiting{model_name=\"qwen\"} 1.0\n\
            vllm:gpu_cache_usage_perc{model_name=\"qwen\"} 0.25\n\
            vllm:generation_tokens_total{model_name=\"qwen\"} 1234.0\n\
            vllm:request_generation_tokens_sum{model_name=\"qwen\"} 99.0\n";
        let map = parse_prometheus(text);
        assert_eq!(map.get("vllm:num_requests_running"), Some(&2.0));
        assert_eq!(map.get("vllm:num_requests_waiting"), Some(&1.0));
        assert_eq!(map.get("vllm:gpu_cache_usage_perc"), Some(&0.25));
        assert_eq!(map.get("vllm:generation_tokens_total"), Some(&1234.0));
    }

    #[test]
    fn parses_phases() {
        assert_eq!(
            phase_from_line("Loading weights:  42%|####      | 42/100"),
            Some(("phase_loading_weights", Some(42)))
        );
        assert_eq!(
            phase_from_line("Capturing CUDA graphs (mixed prefill-decode, PIECEWISE): 100%"),
            Some(("phase_capturing_graphs", None))
        );
        assert_eq!(
            phase_from_line("INFO: Uvicorn running on http://0.0.0.0:8000"),
            Some(("phase_starting_api", None))
        );
        assert_eq!(phase_from_line("some random log line"), None);
    }

    #[test]
    fn detects_oom_hint() {
        let mut logs = VecDeque::new();
        logs.push_back(
            "torch.OutOfMemoryError: CUDA out of memory. Tried to allocate 2.00 GiB".to_string(),
        );
        assert_eq!(detect_hint(&logs), "hint_oom");
        let mut logs = VecDeque::new();
        logs.push_back("ValueError: No available memory for the cache blocks.".to_string());
        assert_eq!(detect_hint(&logs), "hint_kv_cache");
        let logs = VecDeque::new();
        assert_eq!(detect_hint(&logs), "err_server_exited");
    }
}
