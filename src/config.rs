use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

pub const APP_ID: &str = "io.github.eluzaridze.EluStudio";
pub const APP_NAME: &str = "EluStudio";

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum EnvMode {
    #[default]
    Managed,
    Custom,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct LaunchSettings {
    pub model: String,
    pub served_name: String,
    pub max_model_len: u32,
    pub gpu_memory_utilization: f64,
    pub max_num_seqs: u32,
    pub dtype: String,
    pub quantization: String,
    pub enforce_eager: bool,
    pub trust_remote_code: bool,
    pub tensor_parallel: u32,
    pub cuda_devices: String,
    pub api_key: String,
    pub extra_args: String,
}

impl Default for LaunchSettings {
    fn default() -> Self {
        Self {
            model: String::new(),
            served_name: String::new(),
            max_model_len: 0,
            gpu_memory_utilization: 0.9,
            max_num_seqs: 0,
            dtype: "auto".to_string(),
            quantization: String::new(),
            enforce_eager: false,
            trust_remote_code: false,
            tensor_parallel: 1,
            cuda_devices: String::new(),
            api_key: String::new(),
            extra_args: String::new(),
        }
    }
}

impl LaunchSettings {
    pub fn display_name(&self) -> String {
        if !self.served_name.trim().is_empty() {
            return self.served_name.trim().to_string();
        }
        short_model_name(&self.model)
    }
}

pub fn short_model_name(model: &str) -> String {
    let trimmed = model.trim().trim_end_matches('/');
    if let Some(rest) = trimmed.rsplit(['/', '\\']).next()
        && !rest.is_empty()
    {
        return rest.to_string();
    }
    trimmed.to_string()
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Preset {
    pub name: String,
    #[serde(flatten)]
    pub settings: LaunchSettings,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Config {
    pub schema_version: u32,
    pub env_mode: EnvMode,
    pub custom_python: String,
    pub hf_home: String,
    pub extra_model_dirs: Vec<String>,
    pub host: String,
    pub port: u16,
    pub stop_on_exit: bool,
    pub hf_token: String,
    pub language: String,
    pub window_width: i32,
    pub window_height: i32,
    pub launch: LaunchSettings,
    pub presets: Vec<Preset>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: 1,
            env_mode: EnvMode::Managed,
            custom_python: String::new(),
            hf_home: String::new(),
            extra_model_dirs: Vec::new(),
            host: "127.0.0.1".to_string(),
            port: 8000,
            stop_on_exit: true,
            hf_token: String::new(),
            language: "system".to_string(),
            window_width: 1120,
            window_height: 760,
            launch: LaunchSettings::default(),
            presets: Vec::new(),
        }
    }
}

impl Config {
    pub fn load() -> Self {
        let path = config_path();
        let mut cfg: Config = fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        cfg.schema_version = 1;
        cfg
    }

    pub fn save(&self) -> Result<(), String> {
        let dir = config_dir();
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = config_path();
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(&path, text).map_err(|e| e.to_string())?;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        Ok(())
    }

    pub fn hf_home_dir(&self) -> PathBuf {
        if !self.hf_home.trim().is_empty() {
            return PathBuf::from(self.hf_home.trim());
        }
        default_hf_home()
    }

    pub fn hf_cache_dir(&self) -> PathBuf {
        self.hf_home_dir().join("hub")
    }

    pub fn hf_token_trimmed(&self) -> Option<String> {
        let token = self.hf_token.trim();
        if token.is_empty() {
            None
        } else {
            Some(token.to_string())
        }
    }
}

pub fn home_dir() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn non_empty_env(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub fn config_dir() -> PathBuf {
    non_empty_env("XDG_CONFIG_HOME")
        .unwrap_or_else(|| home_dir().join(".config"))
        .join("elustudio")
}

pub fn data_dir() -> PathBuf {
    non_empty_env("XDG_DATA_HOME")
        .unwrap_or_else(|| home_dir().join(".local/share"))
        .join("elustudio")
}

pub fn models_dir() -> PathBuf {
    data_dir().join("models")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn conversations_dir() -> PathBuf {
    data_dir().join("conversations")
}

pub fn managed_venv_dir() -> PathBuf {
    data_dir().join("venv")
}

pub fn tools_dir() -> PathBuf {
    data_dir().join("tools")
}

pub fn worker_script_path() -> PathBuf {
    data_dir().join("worker").join("worker.py")
}

pub fn default_hf_home() -> PathBuf {
    non_empty_env("HF_HOME").unwrap_or_else(|| home_dir().join(".cache/huggingface"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names() {
        assert_eq!(short_model_name("Qwen/Qwen3-8B-AWQ"), "Qwen3-8B-AWQ");
        assert_eq!(short_model_name("/models/foo/"), "foo");
        assert_eq!(short_model_name("simple"), "simple");
    }

    #[test]
    fn launch_defaults() {
        let s = LaunchSettings::default();
        assert_eq!(s.dtype, "auto");
        assert_eq!(s.gpu_memory_utilization, 0.9);
        assert_eq!(s.tensor_parallel, 1);
    }

    #[test]
    fn config_roundtrip() {
        let cfg = Config {
            port: 8123,
            extra_model_dirs: vec!["/tmp/models".to_string()],
            launch: LaunchSettings {
                model: "org/model".to_string(),
                ..LaunchSettings::default()
            },
            ..Config::default()
        };
        let text = serde_json::to_string(&cfg).unwrap();
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.port, 8123);
        assert_eq!(back.extra_model_dirs, vec!["/tmp/models".to_string()]);
        assert_eq!(back.launch.model, "org/model");
    }
}
