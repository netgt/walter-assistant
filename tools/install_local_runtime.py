#!/usr/bin/env python3
"""Устанавливает официальный llama.cpp Android runtime в jniLibs Walter.

Runtime не коммитится и не содержит модель. Источник по умолчанию — уже проверенный
local-model-stand b13069; SHA runtime зафиксирован в local-model-stand/runtime.tsv.
"""
from pathlib import Path
import shutil

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT.parent / "local-model-stand" / "runtime" / "b13069-generic" / "llama-b13069"
TARGET = ROOT / "app" / "src" / "main" / "jniLibs" / "arm64-v8a"

LIBRARIES = [
    "libllama-server-impl.so", "libllama-common.so", "libllama.so", "libmtmd.so",
    "libggml.so", "libggml-base.so", "libggml-rpc.so",
    "libggml-cpu-android_armv8.0_1.so", "libggml-cpu-android_armv8.2_1.so",
    "libggml-cpu-android_armv8.2_2.so", "libggml-cpu-android_armv8.6_1.so",
    "libggml-cpu-android_armv9.0_1.so", "libggml-cpu-android_armv9.2_1.so",
    "libggml-cpu-android_armv9.2_2.so",
]

# Удаляем только известные файлы прежнего Snapdragon-варианта, остальные не трогаем.
STALE_SNAPDRAGON = [
    "libggml-cpu.so", "libggml-opencl.so", "libggml-hexagon.so",
    "libggml-htp-v73.so", "libggml-htp-v75.so", "libggml-htp-v79.so",
    "libggml-htp-v81.so", "libggml-htp-v85.so",
]


def main():
    if not (SOURCE / "llama-server").is_file():
        raise SystemExit(f"Runtime не найден: {SOURCE}")
    TARGET.mkdir(parents=True, exist_ok=True)
    for stale in STALE_SNAPDRAGON:
        (TARGET / stale).unlink(missing_ok=True)
    shutil.copy2(SOURCE / "llama-server", TARGET / "libllama-server-exec.so")
    for name in LIBRARIES:
        shutil.copy2(SOURCE / name, TARGET / name)
    total = sum(path.stat().st_size for path in TARGET.iterdir() if path.is_file())
    print(f"Local runtime installed: {len(LIBRARIES) + 1} files, {total / 1024 / 1024:.1f} MiB")


if __name__ == "__main__":
    main()
