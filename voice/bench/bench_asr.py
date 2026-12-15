"""Compares speech recognisers that run on the processor, on my phrases from record_phrases.py.

Runs in its own environment, so the tutor's stays as it is (onnx-asr, sherpa-onnx, jiwer, soundfile):

    ~\\.tutor-mcp\\asr-bench-venv\\Scripts\\python.exe bench\\bench_asr.py          # every model
    ~\\.tutor-mcp\\asr-bench-venv\\Scripts\\python.exe bench\\bench_asr.py report   # only the table

Each model hears every phrase twice: as recorded, and after the GTCRN noise suppressor. The baseline, Whisper turbo
on the video card as the tutor uses it now, comes from baseline_whisper.py in the tutor's environment. Results go
to bench/results/<model>.json, the table to bench/results/report.md.
"""

import json
import os
import re
import sys
import time
from pathlib import Path

import numpy as np
import soundfile as sf

HERE = Path(__file__).parent
TAKES = Path(os.environ.get("BENCH_TAKES", HERE / "takes"))
RESULTS = Path(os.environ.get("BENCH_RESULTS", HERE / "results"))
CACHE = Path.home() / ".tutor-mcp"
os.environ.setdefault("HF_HOME", str(CACHE / "asr-bench-hf"))
os.environ.setdefault("HF_HUB_DISABLE_XET", "1")  # the xet downloader stalls on this network

MODELS = [  # (name in onnx-asr, quantization)
    ("nemo-parakeet-tdt-0.6b-v3", "int8"),
    ("nemo-fastconformer-ru-rnnt", "int8"),
    ("t-tech/t-one", None),
    ("alphacep/vosk-model-ru", "int8"),
    ("alphacep/vosk-model-small-ru", "int8"),
    ("onnx-community/whisper-small", "int8"),
]
TERMS = ["block.py", "attention", "RMSNorm", "RoPE", "softmax", "AdaLN", "LayerNorm", "CUDA", "patch embedding",
         "safetensors", "strict", "True", "einsum", "checkpoint", "Triton", "torch compile", "shift", "scale",
         "self attention", "cross attention", "torch.polar", "VAE"]


def takes():
    return [(p, (p.with_suffix(".txt")).read_text(encoding="utf-8").strip()) for p in sorted(TAKES.glob("*.wav"))]


def denoiser():
    import sherpa_onnx

    cfg = sherpa_onnx.OfflineSpeechDenoiserConfig(
        model=sherpa_onnx.OfflineSpeechDenoiserModelConfig(
            gtcrn=sherpa_onnx.OfflineSpeechDenoiserGtcrnModelConfig(model=str(CACHE / "asr-bench-models" / "gtcrn_simple.onnx")),
            num_threads=2))
    sd = sherpa_onnx.OfflineSpeechDenoiser(cfg)
    return lambda audio, rate: np.asarray(sd(audio.tolist(), rate).samples, dtype=np.float32)


def rss_mb():
    try:
        import psutil
        return psutil.Process().memory_info().rss / 2 ** 20
    except ImportError:
        return None


def run():
    import onnx_asr

    RESULTS.mkdir(exist_ok=True)
    data = takes()
    clean = denoiser()
    audio = {}
    for path, _ in data:
        wav, rate = sf.read(path, dtype="float32")
        t0 = time.perf_counter()
        den = clean(wav, rate)
        audio[path.name] = {"raw": wav, "gtcrn": den, "rate": rate, "denoise_s": time.perf_counter() - t0}
    for name, q in MODELS:
        before = rss_mb()
        model = onnx_asr.load_model(name, quantization=q)
        ram = (rss_mb() - before) if before is not None else None
        model.recognize(audio[data[0][0].name]["raw"], sample_rate=audio[data[0][0].name]["rate"])  # warm-up
        out = {"model": name, "quantization": q, "ram_mb": ram, "items": []}
        for path, ref in data:
            a = audio[path.name]
            item = {"file": path.name, "ref": ref, "dur": len(a["raw"]) / a["rate"], "denoise_s": a["denoise_s"]}
            for variant in ("raw", "gtcrn"):
                t0 = time.perf_counter()
                item[variant] = model.recognize(a[variant], sample_rate=a["rate"])
                item[variant + "_s"] = time.perf_counter() - t0
            out["items"].append(item)
            print(f"{name} {path.name}: {item['raw']}", flush=True)
        (RESULTS / f"{name.replace('/', '_')}.json").write_text(json.dumps(out, ensure_ascii=False, indent=1), encoding="utf-8")
        del model


def norm(s):
    s = s.lower().replace("ё", "е")
    return " ".join(re.findall(r"[\w.]+", s)).replace(" .", " ").strip(". ")


def report():
    import jiwer

    rows = []
    for f in sorted(RESULTS.glob("*.json")):
        r = json.loads(f.read_text(encoding="utf-8"))
        items = r["items"]
        for variant in ("raw", "gtcrn"):
            if variant not in items[0]:
                continue
            refs, hyps = [norm(x["ref"]) for x in items], [norm(x[variant]) for x in items]
            terms = [(t, x) for x in items for t in TERMS if t.lower() in x["ref"].lower()]
            hit = sum(t.lower() in x[variant].lower() for t, x in terms)
            punct = sum(x[variant].strip().endswith(("?", ".", "!")) for x in items)
            q_ok = sum(x[variant].strip().endswith("?") == x["ref"].strip().endswith("?") for x in items)
            speed = sum(x["dur"] for x in items) / sum(x[variant + "_s"] for x in items)
            rows.append((r["model"], variant, jiwer.wer(refs, hyps), jiwer.cer(refs, hyps), hit, len(terms), punct, q_ok,
                         len(items), speed, sum(x[variant + "_s"] for x in items) / len(items), r.get("ram_mb")))
    rows.sort(key=lambda x: x[2])
    lines = ["| модель | звук | WER | CER | термины | знак в конце | «?» верно | быстрее реального времени | с на фразу | память, МБ |",
             "|---|---|---|---|---|---|---|---|---|---|"]
    for m, v, wer, cer, hit, nt, p, q, n, sp, per, ram in rows:
        lines.append(f"| {m} | {v} | {wer:.1%} | {cer:.1%} | {hit}/{nt} | {p}/{n} | {q}/{n} | {sp:.0f}× | {per:.2f} | "
                     f"{'' if ram is None else round(ram)} |")
    text = "\n".join(lines)
    (RESULTS / "report.md").write_text(text + "\n", encoding="utf-8")
    print(text)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    if sys.argv[1:] != ["report"]:
        run()
    report()
