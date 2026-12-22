# EluStudio

EluStudio is a native Linux desktop application for running local LLMs with
[vLLM](https://github.com/vllm-project/vllm). It provides a simple GTK4 +
libadwaita interface so you can install the vLLM environment, search and
download models from Hugging Face, launch an OpenAI-compatible server and chat
with it without touching the terminal.

## Features

- **Models** — browse local models (Hugging Face cache and custom folders),
  estimate whether a model fits your GPU, search Hugging Face and download
  safetensors/AWQ/GPTQ repositories with progress and cancellation.
- **Server** — configure and launch `vllm serve` with advanced options
  (context length, GPU memory utilization, dtype, quantization, tensor
  parallelism, CUDA devices, API key, extra flags) and reusable presets. Live
  logs, startup phases, health checks, metrics (tokens/s, KV cache, VRAM) and
  helpful hints for common failures (OOM, port in use, gated models, ...).
- **Chat** — streaming chat with markdown rendering, reasoning output,
  conversation history, system prompt and generation parameters.
- **Environment** — one-click installation of a managed Python environment
  (`uv` + Python 3.12 + vLLM) in `~/.local/share/elustudio`, or use your own
  Python interpreter / virtual environment.
- **Interface** — English and Russian, light/dark theme follows the system.

GGUF-only models are not supported by vLLM and are filtered out.

## Requirements

- Linux with GTK 4.12+ and libadwaita 1.5+
- NVIDIA GPU with a recent driver for vLLM (driver 580+ recommended for
  CUDA 13 wheels; older drivers fall back to CUDA 12.9 wheels)
- Rust 1.85+ (edition 2024) for building from source
- `uv` is downloaded automatically into `~/.local/share/elustudio/tools` if it
  is not already installed

## Build and run

```bash
cargo build --release --locked
./target/release/elustudio
```

Install into your user profile:

```bash
./install.sh
```

This installs the binary to `~/.local/bin/elustudio`, the desktop entry and
icons to `~/.local/share`.

## AppImage

```bash
LINUXDEPLOY=/path/to/linuxdeploy ./scripts/build-appimage.sh
```

The resulting `EluStudio-x86_64.AppImage` is written to the project root.

## First steps

1. Open **Environment** and click **Install environment**. EluStudio installs
   `uv`, creates a Python virtual environment and installs `vLLM` plus
   prebuilt kernels.
2. Open **Models** and download a model (for example an AWQ or GPTQ variant
   that fits your VRAM), or point EluStudio to an existing Hugging Face cache /
   model folder in **Settings**.
3. Open **Server**, choose the model and click **Start server**.
4. Open **Chat** once the server is running.

## Data locations

- Configuration: `~/.config/elustudio/config.json` (permissions `0600`)
- Data: `~/.local/share/elustudio/` (`venv/`, `tools/`, `worker/`, `conversations/`)
- Hugging Face cache: `$HF_HOME/hub` or `~/.cache/huggingface/hub`
  (configurable in Settings)

## Development

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

The backend is written in Rust; Hugging Face search/downloads run in a small
embedded Python worker (`worker/worker.py`) using `huggingface_hub` from the
managed environment. Translations live in `i18n/en.json` and `i18n/ru.json`
and are validated by tests for completeness and matching placeholders.
