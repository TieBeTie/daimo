import pickle, re, sys, unicodedata, time
from eng_to_ru_transcriber import Transcriber
import eng_to_ru_transcriber, os
d = os.path.join(os.path.dirname(eng_to_ru_transcriber.__file__), "data", "en_dict.pkl")
words = pickle.load(open(d, "rb"))
print(type(words), len(words))
keys = [w for w in words if re.fullmatch(r"[a-z]{2,24}", w)]
print("keys", len(keys))
t = Transcriber()
out = {}
t0 = time.time()
for w in keys:
    r = t.transcribe(w)
    r = unicodedata.normalize("NFC", r).replace("́", "")
    if r and r != w and re.fullmatch(r"[а-яё\- ]+", r):
        out[w] = r
print("done", len(out), round(time.time() - t0, 1), "s")
with open("terms_big.tsv", "w", encoding="utf-8", newline="\n") as f:
    for w in sorted(out):
        f.write(f"{w}={out[w]}\n")
