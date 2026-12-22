use crate::config::conversations_dir;
use crate::events::UiEvent;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
    #[serde(default)]
    pub reasoning: Option<String>,
    #[serde(default)]
    pub tps: Option<f64>,
    #[serde(default)]
    pub created_at: u64,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct ChatParams {
    pub system_prompt: String,
    pub temperature: f64,
    pub top_p: f64,
    pub max_tokens: u32,
}

impl Default for ChatParams {
    fn default() -> Self {
        Self {
            system_prompt: String::new(),
            temperature: 0.7,
            top_p: 0.95,
            max_tokens: 0,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub model: String,
    pub params: ChatParams,
    pub messages: Vec<ChatMessage>,
}

#[derive(Clone, Debug, Default)]
pub struct ChatUsage {
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    pub tokens_per_sec: Option<f64>,
}

pub struct ChatRequest {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub conv_id: String,
    pub messages: Vec<ChatMessage>,
    pub params: ChatParams,
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn new_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{nanos:x}")
}

pub fn list_conversations() -> Vec<Conversation> {
    let dir = conversations_dir();
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(&dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        if let Ok(conv) = serde_json::from_str::<Conversation>(&text) {
            out.push(conv);
        }
    }
    out.sort_by_key(|conv| std::cmp::Reverse(conv.updated_at));
    out
}

pub fn save_conversation(conv: &Conversation) -> Result<(), String> {
    let dir = conversations_dir();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{}.json", conv.id));
    let text = serde_json::to_string_pretty(conv).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| e.to_string())
}

pub fn delete_conversation(id: &str) -> Result<(), String> {
    let path = conversations_dir().join(format!("{id}.json"));
    if path.exists() {
        fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(Debug, Default, PartialEq)]
pub struct ChunkParse {
    pub content: String,
    pub reasoning: String,
    pub done: bool,
    pub error: Option<String>,
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
}

pub fn parse_sse_data(data: &str) -> ChunkParse {
    let data = data.trim();
    let mut out = ChunkParse::default();
    if data == "[DONE]" {
        out.done = true;
        return out;
    }
    let Ok(value) = serde_json::from_str::<Value>(data) else {
        return out;
    };
    if let Some(err) = value.get("error") {
        let message = err
            .get("message")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| err.to_string());
        out.error = Some(message);
        return out;
    }
    if let Some(delta) = value
        .get("choices")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|choice| choice.get("delta"))
    {
        if let Some(content) = delta.get("content").and_then(|v| v.as_str()) {
            out.content = content.to_string();
        }
        if let Some(reasoning) = delta
            .get("reasoning_content")
            .or_else(|| delta.get("reasoning"))
            .and_then(|v| v.as_str())
        {
            out.reasoning = reasoning.to_string();
        }
    }
    if let Some(usage) = value.get("usage").filter(|v| !v.is_null()) {
        out.prompt_tokens = usage.get("prompt_tokens").and_then(|v| v.as_u64());
        out.completion_tokens = usage.get("completion_tokens").and_then(|v| v.as_u64());
    }
    out
}

pub fn extract_error_message(text: &str) -> Option<String> {
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        if let Some(message) = value.pointer("/error/message").and_then(|v| v.as_str()) {
            return Some(message.to_string());
        }
        if let Some(message) = value.get("detail").and_then(|v| v.as_str()) {
            return Some(message.to_string());
        }
        if let Some(message) = value.get("message").and_then(|v| v.as_str()) {
            return Some(message.to_string());
        }
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.chars().take(300).collect())
    }
}

pub fn spawn_chat(req: ChatRequest, tx: Sender<UiEvent>, cancel: Arc<AtomicBool>) {
    thread::spawn(move || {
        let mut usage = ChatUsage::default();
        let finish =
            |tx: &Sender<UiEvent>, usage: ChatUsage, error: Option<String>, cancelled: bool| {
                let _ = tx.send(UiEvent::ChatFinished {
                    conv_id: req.conv_id.clone(),
                    usage,
                    error,
                    cancelled,
                });
            };

        let mut messages: Vec<Value> = Vec::new();
        if !req.params.system_prompt.trim().is_empty() {
            messages.push(json!({
                "role": "system",
                "content": req.params.system_prompt.trim(),
            }));
        }
        for message in &req.messages {
            if message.role == "assistant" && message.content.is_empty() {
                continue;
            }
            messages.push(json!({ "role": message.role, "content": message.content }));
        }
        let mut body = json!({
            "model": req.model,
            "messages": messages,
            "stream": true,
            "temperature": req.params.temperature,
            "top_p": req.params.top_p,
            "stream_options": { "include_usage": true },
        });
        if req.params.max_tokens > 0 {
            body["max_tokens"] = json!(req.params.max_tokens);
        }

        let client = match reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .build()
        {
            Ok(client) => client,
            Err(err) => {
                finish(&tx, usage, Some(err.to_string()), false);
                return;
            }
        };
        let url = format!("{}/v1/chat/completions", req.base_url.trim_end_matches('/'));
        let mut builder = client
            .post(&url)
            .header("Accept", "text/event-stream")
            .json(&body);
        if !req.api_key.is_empty() {
            builder = builder.bearer_auth(&req.api_key);
        }
        let response = match builder.send() {
            Ok(response) => response,
            Err(err) => {
                finish(&tx, usage, Some(format!("connection failed: {err}")), false);
                return;
            }
        };
        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().unwrap_or_default();
            let message = extract_error_message(&text).unwrap_or_else(|| format!("HTTP {status}"));
            finish(&tx, usage, Some(message), false);
            return;
        }

        let started = Instant::now();
        let mut first_token: Option<Instant> = None;
        let mut cancelled = false;
        for line in BufReader::new(response).lines() {
            if cancel.load(Ordering::SeqCst) {
                cancelled = true;
                break;
            }
            let Ok(line) = line else {
                break;
            };
            let line = line.trim();
            if line.is_empty() || line.starts_with(':') {
                continue;
            }
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let parsed = parse_sse_data(data);
            if let Some(error) = parsed.error {
                finish(&tx, usage, Some(error), false);
                return;
            }
            if !parsed.content.is_empty() || !parsed.reasoning.is_empty() {
                if first_token.is_none() {
                    first_token = Some(Instant::now());
                }
                let _ = tx.send(UiEvent::ChatDelta {
                    conv_id: req.conv_id.clone(),
                    delta: parsed.content,
                    reasoning: parsed.reasoning,
                });
            }
            if let Some(prompt) = parsed.prompt_tokens {
                usage.prompt_tokens = Some(prompt);
            }
            if let Some(completion) = parsed.completion_tokens {
                usage.completion_tokens = Some(completion);
            }
            if parsed.done {
                break;
            }
        }
        if cancel.load(Ordering::SeqCst) {
            cancelled = true;
        }
        let elapsed = first_token
            .map(|time| time.elapsed().as_secs_f64())
            .unwrap_or_else(|| started.elapsed().as_secs_f64());
        if let Some(completion) = usage.completion_tokens
            && elapsed > 0.05
        {
            usage.tokens_per_sec = Some(completion as f64 / elapsed);
        }
        finish(&tx, usage, None, cancelled);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_content_delta() {
        let parsed = parse_sse_data(
            r#"{"id":"1","choices":[{"index":0,"delta":{"content":"Hello"},"finish_reason":null}]}"#,
        );
        assert_eq!(parsed.content, "Hello");
        assert!(!parsed.done);
        assert!(parsed.error.is_none());
    }

    #[test]
    fn parses_reasoning_delta() {
        let parsed =
            parse_sse_data(r#"{"choices":[{"delta":{"reasoning_content":"thinking..."}}]}"#);
        assert_eq!(parsed.reasoning, "thinking...");
        assert!(parsed.content.is_empty());
    }

    #[test]
    fn parses_done_and_usage() {
        assert!(parse_sse_data("[DONE]").done);
        let parsed =
            parse_sse_data(r#"{"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":20}}"#);
        assert_eq!(parsed.prompt_tokens, Some(10));
        assert_eq!(parsed.completion_tokens, Some(20));
    }

    #[test]
    fn parses_stream_error() {
        let parsed = parse_sse_data(r#"{"error":{"message":"model not found"}}"#);
        assert_eq!(parsed.error.as_deref(), Some("model not found"));
    }

    #[test]
    fn extracts_http_error() {
        assert_eq!(
            extract_error_message(r#"{"error":{"message":"bad request"}}"#).as_deref(),
            Some("bad request")
        );
        assert_eq!(
            extract_error_message(r#"{"detail":"not found"}"#).as_deref(),
            Some("not found")
        );
        assert_eq!(extract_error_message("  "), None);
    }
}
