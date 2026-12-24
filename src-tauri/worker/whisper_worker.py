#!/usr/bin/env python3
"""Agion Whisper sidecar.

Persistent worker process that loads Whisper large-v3 once with
faster-whisper / CTranslate2 on the NVIDIA GPU and transcribes 16 kHz mono
float32 utterances sent as newline-delimited JSON on stdin.

Protocol
--------
stdin  : {"cmd":"transcribe","session":1,"seq":2,"final":false,
          "language":"auto","beam_size":5,"samples":"<base64 f32le>"}
stdout : {"type":"result","session":1,"seq":2,"final":false,"ok":true,
          "text":"...","elapsed_ms":123,"language":"fr"}

At startup it prints {"type":"ready","device":"cuda","compute_type":"float16",
"load_ms":...} or {"type":"fatal","message":"..."} and then serves requests.
Only protocol lines are written to stdout; nothing else.
"""
from __future__ import annotations

import argparse
import base64
import glob
import json
import os
import sys
import time


def prepare_cuda_dlls() -> None:
    """Make the pip-installed cuBLAS/cuDNN DLLs discoverable on Windows."""
    if os.name != "nt":
        return
    site_packages = os.path.join(sys.prefix, "Lib", "site-packages")
    bin_dirs = sorted(glob.glob(os.path.join(site_packages, "nvidia", "*", "bin")))
    for d in bin_dirs:
        try:
            os.add_dll_directory(d)
        except OSError:
            pass
    if bin_dirs:
        os.environ["PATH"] = os.pathsep.join(bin_dirs) + os.pathsep + os.environ.get("PATH", "")


def emit(obj: dict) -> None:
    sys.stdout.write(json.dumps(obj, ensure_ascii=False) + "\n")
    sys.stdout.flush()


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--model-dir", required=True)
    parser.add_argument("--cpu-threads", type=int, default=8)
    args = parser.parse_args()

    prepare_cuda_dlls()
    try:
        import numpy as np
        from faster_whisper import WhisperModel
    except Exception as exc:  # pragma: no cover - environment failure
        emit({"type": "fatal", "message": f"Import faster-whisper impossible: {exc}"})
        return 1

    model = None
    chosen = None
    errors: list[str] = []
    # Prefer the GPU. The CPU int8 fallback keeps Agion usable on machines
    # where CUDA/cuDNN cannot be initialised, at the cost of speed.
    attempts = [
        ("cuda", "float16"),
        ("cpu", "int8"),
    ]
    for device, compute_type in attempts:
        try:
            started = time.perf_counter()
            candidate = WhisperModel(
                args.model_dir,
                device=device,
                compute_type=compute_type,
                local_files_only=True,
                cpu_threads=args.cpu_threads,
                num_workers=1,
            )
            if device == "cuda":
                # Force CUDA kernels to initialise now so a broken cuDNN install
                # falls back cleanly instead of failing on the first dictation.
                warm = np.zeros(16000, dtype=np.float32)
                list(
                    candidate.transcribe(
                        warm,
                        language="fr",
                        beam_size=1,
                        temperature=0.0,
                        vad_filter=False,
                        condition_on_previous_text=False,
                        without_timestamps=True,
                    )[0]
                )
            model = candidate
            chosen = (device, compute_type, started)
            break
        except Exception as exc:
            errors.append(f"{device}/{compute_type}: {exc}")

    if model is None or chosen is None:
        emit({"type": "fatal", "message": " | ".join(errors) or "Chargement du modèle impossible"})
        return 1

    device, compute_type, started = chosen
    emit(
        {
            "type": "ready",
            "device": device,
            "compute_type": compute_type,
            "load_ms": int((time.perf_counter() - started) * 1000),
        }
    )

    for raw_line in sys.stdin:
        line = raw_line.strip()
        if not line:
            continue
        session = None
        seq = None
        final = False
        try:
            req = json.loads(line)
            if req.get("cmd") == "quit":
                break
            session = req.get("session")
            seq = req.get("seq")
            final = bool(req.get("final"))
            raw_audio = base64.b64decode(req.get("samples", ""))
            audio = np.frombuffer(raw_audio, dtype="<f4").astype(np.float32, copy=True)
            if audio.size == 0:
                emit(
                    {
                        "type": "result",
                        "session": session,
                        "seq": seq,
                        "final": final,
                        "ok": True,
                        "text": "",
                        "elapsed_ms": 0,
                        "language": "",
                    }
                )
                continue
            language = req.get("language") or "auto"
            if language in ("auto", "", "none"):
                language = None
            beam_size = int(req.get("beam_size") or 5)
            started_at = time.perf_counter()
            segments, info = model.transcribe(
                audio,
                language=language,
                beam_size=beam_size,
                best_of=beam_size,
                temperature=0.0,
                vad_filter=False,
                condition_on_previous_text=False,
                without_timestamps=True,
                word_timestamps=False,
            )
            text = " ".join(
                segment.text.strip() for segment in segments if segment.text and segment.text.strip()
            ).strip()
            emit(
                {
                    "type": "result",
                    "session": session,
                    "seq": seq,
                    "final": final,
                    "ok": True,
                    "text": text,
                    "language": getattr(info, "language", "") or "",
                    "elapsed_ms": int((time.perf_counter() - started_at) * 1000),
                }
            )
        except Exception as exc:
            emit(
                {
                    "type": "result",
                    "session": session,
                    "seq": seq,
                    "final": final,
                    "ok": False,
                    "text": "",
                    "error": str(exc),
                    "elapsed_ms": 0,
                    "language": "",
                }
            )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
