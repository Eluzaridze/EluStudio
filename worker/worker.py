#!/usr/bin/env python3
"""EluStudio worker process.

Usage: worker.py <action> [json-args]

Writes newline-delimited JSON events to stdout:
  {"type": "progress", "done": <bytes>, "total": <bytes>, "repo": "..."}
  {"type": "result", "data": ...}
  {"type": "error", "message": "..."}

Human-readable logs from libraries are redirected to stderr.
"""
import json
import os
import sys
import time

PROTO_OUT = sys.stdout
sys.stdout = sys.stderr
os.environ.setdefault("HF_HUB_DISABLE_TELEMETRY", "1")


def emit(obj):
    PROTO_OUT.write(json.dumps(obj, ensure_ascii=False) + "\n")
    PROTO_OUT.flush()


def redact(text, token):
    text = str(text)
    if token and token in text:
        text = text.replace(token, "***")
    return text


def make_api(args):
    from huggingface_hub import HfApi

    token = (args.get("token") or "").strip() or None
    return HfApi(token=token), token


def do_search(args):
    import inspect

    hf, _ = make_api(args)
    query = (args.get("query") or "").strip()
    kwargs = {
        "sort": "downloads",
        "limit": 40,
    }
    if query:
        kwargs["search"] = query
    try:
        params = inspect.signature(hf.list_models).parameters
    except (TypeError, ValueError):
        params = {}
    if "direction" in params:
        kwargs["direction"] = -1
    if "pipeline_tag" in params:
        kwargs["pipeline_tag"] = "text-generation"
    try:
        models = hf.list_models(**kwargs)
    except TypeError:
        kwargs.pop("direction", None)
        kwargs.pop("pipeline_tag", None)
        models = hf.list_models(**kwargs)
    out = []
    for model in models:
        tags = list(getattr(model, "tags", None) or [])
        out.append(
            {
                "id": getattr(model, "id", "") or "",
                "downloads": getattr(model, "downloads", None),
                "likes": getattr(model, "likes", None),
                "tags": tags[:25],
                "pipeline_tag": getattr(model, "pipeline_tag", None),
                "gated": bool(getattr(model, "gated", False)),
                "last_modified": str(getattr(model, "last_modified", "") or ""),
            }
        )
    return out


EXCLUDED_SUFFIXES = (
    ".gguf",
    ".pt",
    ".pth",
    ".onnx",
    ".msgpack",
    ".h5",
    ".tflite",
    ".ot",
    ".md",
    ".png",
    ".jpg",
    ".jpeg",
    ".gif",
    ".webp",
    ".pdf",
    ".mp4",
    ".wav",
    ".mp3",
    ".zip",
    ".tar",
    ".gz",
)


def select_files(siblings):
    entries = []
    for sibling in siblings or []:
        name = getattr(sibling, "rfilename", None)
        if not name:
            continue
        size = getattr(sibling, "size", None)
        try:
            size = int(size or 0)
        except Exception:
            size = 0
        entries.append((name, size))
    lower = [name.lower() for name, _ in entries]
    has_safetensors = any(name.endswith(".safetensors") for name in lower)
    has_gguf = any(name.endswith(".gguf") for name in lower)
    files = []
    for name, size in entries:
        low = name.lower()
        base = os.path.basename(low)
        if name.startswith(".") or base == ".gitattributes":
            continue
        if low.endswith(".bin") and has_safetensors:
            continue
        if low.endswith(EXCLUDED_SUFFIXES):
            continue
        if "/" in low and low.split("/", 1)[0] in ("original", "assets", "images", "docs"):
            continue
        files.append({"name": name, "size": size})
    return files, has_safetensors, has_gguf


def do_model_info(args):
    hf, token = make_api(args)
    repo = args["repo"]
    info = hf.model_info(repo, files_metadata=True)
    files, has_safetensors, has_gguf = select_files(getattr(info, "siblings", None))
    total = sum(item["size"] for item in files)
    config = None
    cache_dir = args.get("cache_dir") or None
    try:
        from huggingface_hub import hf_hub_download

        path = hf_hub_download(
            repo_id=repo, filename="config.json", cache_dir=cache_dir, token=token
        )
        with open(path, "r", encoding="utf-8") as handle:
            config = json.load(handle)
    except Exception:
        config = None
    return {
        "repo": repo,
        "files": files,
        "total_size": total,
        "config": config,
        "has_safetensors": has_safetensors,
        "has_gguf": has_gguf,
        "tags": list(getattr(info, "tags", None) or [])[:30],
        "gated": bool(getattr(info, "gated", False)),
        "downloads": getattr(info, "downloads", None),
    }


def do_download(args):
    from huggingface_hub import hf_hub_download
    from tqdm.auto import tqdm as BaseTqdm

    _, token = make_api(args)
    repo = args["repo"]
    files = args.get("files") or []
    cache_dir = args.get("cache_dir") or None
    total = sum(int(item.get("size") or 0) for item in files)
    state = {"base": 0, "cur": 0, "file_size": 0, "last": 0.0}

    def emit_progress(force=False):
        now = time.monotonic()
        if not force and now - state["last"] < 0.15:
            return
        state["last"] = now
        done = state["base"]
        if state["file_size"] > 0:
            done += min(state["cur"], state["file_size"])
        if total > 0:
            done = min(done, total)
        emit(
            {
                "type": "progress",
                "done": int(max(done, 0)),
                "total": int(total),
                "repo": repo,
            }
        )

    class ProgressTqdm(BaseTqdm):
        def update(self, n=1):
            try:
                inc = int(n or 0)
            except Exception:
                inc = 0
            super().update(n)
            state["cur"] += max(inc, 0)
            emit_progress()

    emit({"type": "progress", "done": 0, "total": int(total), "repo": repo})

    if not files:
        from huggingface_hub import snapshot_download

        snapshot_download(
            repo_id=repo, cache_dir=cache_dir, token=token, tqdm_class=ProgressTqdm
        )
        emit_progress(True)
        return {"ok": True}

    for item in files:
        name = item.get("name")
        if not name:
            continue
        size = int(item.get("size") or 0)
        state["file_size"] = size
        state["cur"] = 0
        hf_hub_download(
            repo_id=repo,
            filename=name,
            cache_dir=cache_dir,
            token=token,
            tqdm_class=ProgressTqdm,
        )
        state["base"] += size
        state["cur"] = 0
        state["file_size"] = 0
        emit_progress(True)

    return {"ok": True}


def main():
    if len(sys.argv) < 2:
        emit({"type": "error", "message": "missing action"})
        sys.exit(2)
    action = sys.argv[1]
    try:
        args = json.loads(sys.argv[2]) if len(sys.argv) > 2 else {}
    except Exception as exc:
        emit({"type": "error", "message": "invalid arguments: " + str(exc)})
        sys.exit(2)
    token = (args.get("token") or "") if isinstance(args, dict) else ""
    try:
        if action == "search":
            result = do_search(args)
        elif action == "model_info":
            result = do_model_info(args)
        elif action == "download":
            result = do_download(args)
        else:
            raise ValueError("unknown action: " + str(action))
        emit({"type": "result", "data": result})
    except Exception as exc:
        message = redact(str(exc) or exc.__class__.__name__, token)
        emit({"type": "error", "message": message})
        sys.exit(1)


if __name__ == "__main__":
    main()
