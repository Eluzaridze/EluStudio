use crate::backend::gpu::gpu_info;
use crate::backend::{kill_pgid, strip_ansi};
use crate::config::{Config, EnvMode, data_dir, home_dir, managed_venv_dir, tools_dir};
use crate::events::UiEvent;
use std::collections::VecDeque;
use std::env;
use std::fs;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const ERR_CANCELLED: &str = "cancelled";

#[derive(Clone, Debug, Default)]
pub struct EnvInfo {
    pub ready: bool,
    pub version: Option<String>,
    pub cuda: Option<bool>,
    pub python: Option<PathBuf>,
    pub message_key: Option<&'static str>,
    pub detail: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvStage {
    Uv,
    Venv,
    Vllm,
    Kernels,
    Verify,
}

impl EnvStage {
    pub fn key(self) -> &'static str {
        match self {
            Self::Uv => "stage_uv",
            Self::Venv => "stage_venv",
            Self::Vllm => "stage_vllm",
            Self::Kernels => "stage_kernels",
            Self::Verify => "stage_verify",
        }
    }
}

pub fn resolve_python(cfg: &Config) -> Option<PathBuf> {
    match cfg.env_mode {
        EnvMode::Managed => {
            let path = managed_venv_dir().join("bin/python");
            path.is_file().then_some(path)
        }
        EnvMode::Custom => {
            let raw = cfg.custom_python.trim();
            if raw.is_empty() {
                return None;
            }
            let path = PathBuf::from(raw);
            if path.is_dir() {
                let candidate = path.join("bin/python");
                return candidate.is_file().then_some(candidate);
            }
            path.is_file().then_some(path)
        }
    }
}

pub fn find_uv() -> Option<PathBuf> {
    let home = home_dir();
    let mut candidates = vec![
        tools_dir().join("uv"),
        home.join(".local/bin/uv"),
        home.join(".cargo/bin/uv"),
        PathBuf::from("/usr/bin/uv"),
        PathBuf::from("/usr/local/bin/uv"),
    ];
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            candidates.push(dir.join("uv"));
        }
    }
    candidates.into_iter().find(|path| path.is_file())
}

pub fn check_env_blocking(cfg: &Config) -> EnvInfo {
    let Some(python) = resolve_python(cfg) else {
        let message_key = if cfg.env_mode == EnvMode::Managed {
            "env_not_installed"
        } else {
            "env_custom_missing"
        };
        return EnvInfo {
            ready: false,
            message_key: Some(message_key),
            ..Default::default()
        };
    };
    let code = "import vllm, torch; print(vllm.__version__); print('CUDA=' + str(torch.cuda.is_available()))";
    match run_output_timeout(&python, &["-c", code], Duration::from_secs(120)) {
        Ok((status, stdout, stderr)) => {
            if status.success() {
                let mut version = None;
                let mut cuda = None;
                for line in stdout.lines() {
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    if let Some(value) = line.strip_prefix("CUDA=") {
                        cuda = Some(value.trim() == "True");
                    } else if version.is_none() {
                        version = Some(line.to_string());
                    }
                }
                EnvInfo {
                    ready: true,
                    version,
                    cuda,
                    python: Some(python),
                    message_key: None,
                    detail: None,
                }
            } else {
                let detail = tail_text(&stderr, 400).or_else(|| tail_text(&stdout, 400));
                let incomplete = cfg.env_mode == EnvMode::Managed
                    && (stderr.contains("No module named 'vllm'")
                        || stderr.contains("No module named \"vllm\"")
                        || stdout.contains("No module named 'vllm'"));
                EnvInfo {
                    ready: false,
                    python: Some(python),
                    message_key: Some(if incomplete {
                        "env_incomplete"
                    } else {
                        "env_broken"
                    }),
                    detail,
                    ..Default::default()
                }
            }
        }
        Err(err) => EnvInfo {
            ready: false,
            python: Some(python),
            message_key: Some("env_broken"),
            detail: Some(err),
            ..Default::default()
        },
    }
}

pub fn check_env_async(cfg: Config, tx: Sender<UiEvent>) {
    thread::spawn(move || {
        let info = check_env_blocking(&cfg);
        let _ = tx.send(UiEvent::EnvChecked(info));
    });
}

pub fn install_env_async(
    cfg: Config,
    tx: Sender<UiEvent>,
    cancel: Arc<AtomicBool>,
    pid_slot: Arc<Mutex<Option<u32>>>,
) {
    thread::spawn(move || {
        let result = install_flow(&cfg, &tx, &cancel, &pid_slot);
        let _ = tx.send(UiEvent::EnvFinished(result));
    });
}

pub fn cancel_env(cancel: &Arc<AtomicBool>, pid_slot: &Arc<Mutex<Option<u32>>>) {
    cancel.store(true, Ordering::SeqCst);
    let pid = *pid_slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(pid) = pid {
        kill_pgid(pid, libc::SIGKILL);
    }
}

fn install_flow(
    cfg: &Config,
    tx: &Sender<UiEvent>,
    cancel: &Arc<AtomicBool>,
    pid_slot: &Arc<Mutex<Option<u32>>>,
) -> Result<EnvInfo, String> {
    fs::create_dir_all(tools_dir()).map_err(|e| e.to_string())?;
    fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
    if cancel.load(Ordering::SeqCst) {
        return Err(ERR_CANCELLED.to_string());
    }

    let stage = |s: EnvStage| {
        let _ = tx.send(UiEvent::EnvStage(s));
    };
    let log = |line: &str| {
        let _ = tx.send(UiEvent::EnvLog(line.to_string()));
    };

    let uv = match find_uv() {
        Some(path) => {
            log(&format!("Using uv: {}", path.display()));
            path
        }
        None => {
            stage(EnvStage::Uv);
            log("Downloading the uv installer from astral.sh...");
            let script = tools_dir().join("uv-installer.sh");
            download_file("https://astral.sh/uv/install.sh", &script)?;
            let text = fs::read_to_string(&script).map_err(|e| e.to_string())?;
            if !text.starts_with("#!") {
                return Err("downloaded uv installer does not look like a shell script".to_string());
            }
            log("Running the uv installer (installs uv into the EluStudio tools directory)...");
            let envs = vec![
                (
                    "UV_INSTALL_DIR".to_string(),
                    tools_dir().to_string_lossy().to_string(),
                ),
                ("UV_NO_MODIFY_PATH".to_string(), "1".to_string()),
            ];
            run_streaming(
                Path::new("sh"),
                &[script.to_string_lossy().to_string()],
                &envs,
                tx,
                cancel,
                pid_slot,
                None,
            )?;
            find_uv().ok_or_else(|| "uv was installed but could not be found".to_string())?
        }
    };
    if cancel.load(Ordering::SeqCst) {
        return Err(ERR_CANCELLED.to_string());
    }

    let venv = managed_venv_dir();
    let venv_python = venv.join("bin/python");
    if !venv_python.is_file() {
        stage(EnvStage::Venv);
        log(&format!(
            "Creating Python 3.12 environment at {}...",
            venv.display()
        ));
        run_streaming(
            &uv,
            &[
                "venv".to_string(),
                "--python".to_string(),
                "3.12".to_string(),
                "--seed".to_string(),
                "--managed-python".to_string(),
                venv.to_string_lossy().to_string(),
            ],
            &[],
            tx,
            cancel,
            pid_slot,
            None,
        )?;
    } else {
        log(&format!(
            "Reusing existing environment at {}",
            venv.display()
        ));
    }
    if !venv_python.is_file() {
        return Err("the Python environment was not created".to_string());
    }
    if cancel.load(Ordering::SeqCst) {
        return Err(ERR_CANCELLED.to_string());
    }

    stage(EnvStage::Vllm);
    let gpu = gpu_info();
    let old_driver = matches!(gpu, Some(ref g) if g.driver_major > 0 && g.driver_major < 580);
    let mut args: Vec<String> = vec!["pip".to_string(), "install".to_string()];
    let envs: Vec<(String, String)> = if old_driver {
        log(
            "Detected an NVIDIA driver older than 580; installing vLLM 0.32.0 with CUDA 12.9 wheels.",
        );
        args.push("vllm==0.32.0".to_string());
        args.push("--extra-index-url".to_string());
        args.push("https://wheels.vllm.ai/0.32.0/cu129".to_string());
        args.push("--torch-backend=cu129".to_string());
        vec![("UV_TORCH_BACKEND".to_string(), "cu129".to_string())]
    } else {
        args.push("vllm".to_string());
        args.push("--torch-backend=auto".to_string());
        vec![("UV_TORCH_BACKEND".to_string(), "auto".to_string())]
    };
    args.push("--python".to_string());
    args.push(venv_python.to_string_lossy().to_string());
    log(
        "Installing vLLM. The first installation downloads several gigabytes and can take a while...",
    );
    run_streaming(&uv, &args, &envs, tx, cancel, pid_slot, None)?;

    stage(EnvStage::Kernels);
    let vllm_bin = venv.join("bin/vllm");
    if vllm_bin.is_file() {
        log("Downloading prebuilt FlashInfer kernels (vllm download-kernels)...");
        if let Err(err) = run_streaming(
            &vllm_bin,
            &["download-kernels".to_string()],
            &[],
            tx,
            cancel,
            pid_slot,
            None,
        ) {
            if err == ERR_CANCELLED {
                return Err(err);
            }
            log(&format!(
                "Warning: download-kernels failed ({err}); vLLM will compile kernels on first start."
            ));
        }
    }
    if cancel.load(Ordering::SeqCst) {
        return Err(ERR_CANCELLED.to_string());
    }

    stage(EnvStage::Verify);
    log("Verifying the environment...");
    let mut managed_cfg = cfg.clone();
    managed_cfg.env_mode = EnvMode::Managed;
    let info = check_env_blocking(&managed_cfg);
    if info.ready {
        log(&format!(
            "vLLM is ready (version {}).",
            info.version
                .clone()
                .unwrap_or_else(|| "unknown".to_string())
        ));
        Ok(info)
    } else {
        Err(info
            .detail
            .unwrap_or_else(|| "vLLM could not be imported after installation".to_string()))
    }
}

fn download_file(url: &str, dest: &Path) -> Result<(), String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .get(url)
        .send()
        .map_err(|e| format!("download failed: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("download failed: HTTP {}", response.status()));
    }
    let bytes = response.bytes().map_err(|e| e.to_string())?;
    if bytes.is_empty() {
        return Err("download failed: empty response".to_string());
    }
    fs::write(dest, bytes).map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
fn run_streaming(
    program: &Path,
    args: &[String],
    envs: &[(String, String)],
    tx: &Sender<UiEvent>,
    cancel: &Arc<AtomicBool>,
    pid_slot: &Arc<Mutex<Option<u32>>>,
    cwd: Option<&Path>,
) -> Result<(), String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    for (key, value) in envs {
        cmd.env(key, value);
    }
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to start {}: {e}", program.display()))?;
    let pid = child.id();
    *pid_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(pid);

    let tail: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::new()));
    let stdout_handle = child
        .stdout
        .take()
        .map(|pipe| spawn_log_reader(pipe, tx.clone(), tail.clone()));
    let stderr_handle = child
        .stderr
        .take()
        .map(|pipe| spawn_log_reader(pipe, tx.clone(), tail.clone()));

    let mut cancelled = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if cancel.load(Ordering::SeqCst) {
                    kill_pgid(pid, libc::SIGKILL);
                    cancelled = true;
                    let _ = child.wait();
                    break None;
                }
                thread::sleep(Duration::from_millis(100));
            }
            Err(_) => break None,
        }
    };
    if let Some(handle) = stdout_handle {
        let _ = handle.join();
    }
    if let Some(handle) = stderr_handle {
        let _ = handle.join();
    }
    *pid_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;

    if cancelled || cancel.load(Ordering::SeqCst) {
        return Err(ERR_CANCELLED.to_string());
    }
    match status {
        Some(status) if status.success() => Ok(()),
        Some(status) => {
            let code = status
                .code()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "signal".to_string());
            let tail_text = tail
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(" | ");
            Err(format!(
                "process exited with {code}: {}",
                truncate_chars(&tail_text, 600)
            ))
        }
        None => Err("process terminated unexpectedly".to_string()),
    }
}

fn spawn_log_reader<R: Read + Send + 'static>(
    mut reader: R,
    tx: Sender<UiEvent>,
    tail: Arc<Mutex<VecDeque<String>>>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let mut pending: Vec<u8> = Vec::new();
        let mut last_progress = Instant::now() - Duration::from_secs(1);
        let mut last_progress_text = String::new();
        let push_log = |line: &str| {
            let clean = strip_ansi(line);
            let clean = clean.trim();
            if clean.is_empty() {
                return;
            }
            let short = truncate_chars(clean, 400);
            {
                let mut guard = tail.lock().unwrap_or_else(|e| e.into_inner());
                if guard.len() >= 8 {
                    guard.pop_front();
                }
                guard.push_back(short);
            }
            let _ = tx.send(UiEvent::EnvLog(truncate_chars(clean, 4000)));
        };
        let mut send_progress = |line: &str| {
            let clean = strip_ansi(line);
            let clean = clean.trim();
            if clean.is_empty() {
                return;
            }
            let text = truncate_chars(clean, 240);
            if text == last_progress_text || last_progress.elapsed() < Duration::from_millis(80) {
                return;
            }
            last_progress_text = text.clone();
            last_progress = Instant::now();
            let _ = tx.send(UiEvent::EnvProgress(text));
        };
        loop {
            let n = match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(_) => break,
            };
            for &byte in &buf[..n] {
                if byte == b'\n' || byte == b'\r' {
                    if pending.is_empty() {
                        continue;
                    }
                    let raw = String::from_utf8_lossy(&pending).to_string();
                    pending.clear();
                    if byte == b'\r' {
                        send_progress(&raw);
                    } else {
                        push_log(&raw);
                    }
                } else {
                    pending.push(byte);
                    if pending.len() >= 32 * 1024 {
                        let raw = String::from_utf8_lossy(&pending).to_string();
                        pending.clear();
                        send_progress(&raw);
                    }
                }
            }
        }
        if !pending.is_empty() {
            let raw = String::from_utf8_lossy(&pending).to_string();
            push_log(&raw);
        }
    })
}

fn run_output_timeout(
    program: &Path,
    args: &[&str],
    timeout: Duration,
) -> Result<(ExitStatus, String, String), String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    for key in ["HF_TOKEN", "HF_HUB_DISABLE_TELEMETRY"] {
        if let Ok(value) = env::var(key) {
            cmd.env(key, value);
        }
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to start {}: {e}", program.display()))?;
    let pid = child.id();
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let out_handle = thread::spawn(move || read_all(stdout_pipe));
    let err_handle = thread::spawn(move || read_all(stderr_pipe));

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    kill_pgid(pid, libc::SIGKILL);
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err(format!("timed out after {} seconds", timeout.as_secs()));
                }
                thread::sleep(Duration::from_millis(50));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(err.to_string());
            }
        }
    };
    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    Ok((status, stdout, stderr))
}

fn read_all(pipe: Option<impl Read>) -> String {
    let Some(mut pipe) = pipe else {
        return String::new();
    };
    let mut bytes = Vec::new();
    let _ = pipe.read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).to_string()
}

fn tail_text(text: &str, max: usize) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let count = trimmed.chars().count();
    if count <= max {
        Some(trimmed.to_string())
    } else {
        Some(format!(
            "…{}",
            trimmed.chars().skip(count - max).collect::<String>()
        ))
    }
}

pub fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max).collect();
        out.push('…');
        out
    }
}
