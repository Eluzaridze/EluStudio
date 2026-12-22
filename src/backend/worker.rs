use crate::config::worker_script_path;
use serde_json::Value;
use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

const WORKER_PY: &str = include_str!("../../worker/worker.py");

pub fn ensure_worker_script() -> Result<PathBuf, String> {
    let path = worker_script_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let current = fs::read_to_string(&path).ok();
    if current.as_deref() != Some(WORKER_PY) {
        fs::write(&path, WORKER_PY).map_err(|e| e.to_string())?;
    }
    Ok(path)
}

fn parse_event_line(line: &str) -> Option<Value> {
    let trimmed = line.trim();
    if trimmed.is_empty() || !trimmed.starts_with('{') {
        return None;
    }
    serde_json::from_str(trimmed).ok()
}

pub fn run_worker(python: &Path, action: &str, args: &Value) -> Result<Value, String> {
    let script = ensure_worker_script()?;
    let output = Command::new(python)
        .arg(&script)
        .arg(action)
        .arg(args.to_string())
        .env("PYTHONUNBUFFERED", "1")
        .env("HF_HUB_DISABLE_TELEMETRY", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("failed to start worker: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut last_error: Option<String> = None;
    for line in stdout.lines() {
        let Some(value) = parse_event_line(line) else {
            continue;
        };
        match value.get("type").and_then(|v| v.as_str()) {
            Some("result") => return Ok(value.get("data").cloned().unwrap_or(Value::Null)),
            Some("error") => {
                last_error = Some(
                    value
                        .get("message")
                        .and_then(|v| v.as_str())
                        .unwrap_or("worker error")
                        .to_string(),
                );
            }
            _ => {}
        }
    }
    if let Some(err) = last_error {
        return Err(err);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let tail = lines[lines.len().saturating_sub(6)..].join(" | ");
    if tail.is_empty() {
        Err(format!(
            "worker exited with status {:?} without a result",
            output.status.code()
        ))
    } else {
        Err(tail)
    }
}

pub fn spawn_worker_stream<F, G>(
    python: &Path,
    action: &str,
    args: &Value,
    cancel: Arc<AtomicBool>,
    pid_slot: Arc<Mutex<Option<u32>>>,
    on_event: F,
    on_exit: G,
) -> Result<(), String>
where
    F: Fn(Value) + Send + 'static,
    G: FnOnce(Result<Value, String>) + Send + 'static,
{
    let script = ensure_worker_script()?;
    let mut child = Command::new(python)
        .arg(&script)
        .arg(action)
        .arg(args.to_string())
        .env("PYTHONUNBUFFERED", "1")
        .env("HF_HUB_DISABLE_TELEMETRY", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("failed to start worker: {e}"))?;
    let pid = child.id();
    *pid_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(pid);

    thread::spawn(move || {
        let mut result: Option<Result<Value, String>> = None;
        let stderr_pipe = child.stderr.take();
        let err_handle = stderr_pipe.map(|pipe| {
            thread::spawn(move || {
                let mut tail: VecDeque<String> = VecDeque::new();
                for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                    if tail.len() >= 6 {
                        tail.pop_front();
                    }
                    tail.push_back(line);
                }
                tail
            })
        });
        if let Some(pipe) = child.stdout.take() {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                let Some(value) = parse_event_line(&line) else {
                    continue;
                };
                match value.get("type").and_then(|v| v.as_str()) {
                    Some("result") => {
                        result = Some(Ok(value.get("data").cloned().unwrap_or(Value::Null)));
                    }
                    Some("error") => {
                        let message = value
                            .get("message")
                            .and_then(|v| v.as_str())
                            .unwrap_or("worker error")
                            .to_string();
                        result = Some(Err(message));
                    }
                    Some("progress") => on_event(value),
                    _ => {}
                }
            }
        }
        let status = child.wait();
        let stderr_tail = err_handle
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default();
        *pid_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if cancel.load(Ordering::SeqCst) {
            on_exit(Err("cancelled".to_string()));
            return;
        }
        match result {
            Some(res) => on_exit(res),
            None => {
                let detail = if stderr_tail.is_empty() {
                    format!(
                        "worker exited with status {:?}",
                        status.ok().and_then(|s| s.code())
                    )
                } else {
                    stderr_tail.into_iter().collect::<Vec<_>>().join(" | ")
                };
                on_exit(Err(detail));
            }
        }
    });
    Ok(())
}
