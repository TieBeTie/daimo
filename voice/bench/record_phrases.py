"""Records me reading phrases.txt, one WAV per phrase, for comparing speech recognisers (bench_asr.py).

    .\.venv\Scripts\python.exe bench\record_phrases.py

Enter starts a phrase, Enter stops it; r and Enter records it again, q and Enter quits. Say each phrase the way you
would say it to the tutor, with your «ну», «э» and pauses; the words in the text are what counts as right.
Switch the tutor off with F9 first, or it will answer.
"""

import sys
import wave
from pathlib import Path

import numpy as np
import sounddevice as sd

RATE = 16000
HERE = Path(__file__).parent
OUT = HERE / "takes"


def record():
    chunks = []
    with sd.InputStream(samplerate=RATE, channels=1, dtype="float32", callback=lambda d, n, t, s: chunks.append(d.copy())):
        input("  ● запись... Enter, чтобы остановить ")
    return np.concatenate(chunks)[:, 0] if chunks else np.zeros(0, np.float32)


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    OUT.mkdir(exist_ok=True)
    phrases = [p.strip() for p in (HERE / "phrases.txt").read_text(encoding="utf-8").splitlines() if p.strip()]
    print(f"Микрофон: {sd.query_devices(kind='input')['name']}. Фраз: {len(phrases)}.\n")
    for i, text in enumerate(phrases, 1):
        path = OUT / f"{i:02d}.wav"
        while True:
            answer = input(f"[{i}/{len(phrases)}] {text}\n  Enter, чтобы начать (q выйти): ").strip().lower()
            if answer == "q":
                return
            audio = record()
            level = float(np.sqrt(np.mean(audio ** 2))) if len(audio) else 0.0
            print(f"  {len(audio) / RATE:.1f} с, громкость {level:.3f}")
            if input("  Enter дальше, r перезаписать: ").strip().lower() != "r":
                break
        with wave.open(str(path), "wb") as w:
            w.setnchannels(1)
            w.setsampwidth(2)
            w.setframerate(RATE)
            w.writeframes((np.clip(audio, -1, 1) * 32767).astype(np.int16).tobytes())
        (OUT / f"{i:02d}.txt").write_text(text, encoding="utf-8")
    print(f"\nГотово: {OUT}")


if __name__ == "__main__":
    main()
