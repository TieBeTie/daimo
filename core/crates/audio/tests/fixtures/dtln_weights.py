"""One-off: the weights of the two DTLN-aec graphs (dtln_aec_128_{1,2}.tflite) as one dtln_aec_128.safetensors beside
them, named for crates/audio/src/dtln_net.rs. The numbers are the tensors of the graphs.

    voice/.venv/Scripts/python dtln_weights.py voice/models/dtln_aec
"""

import json
import struct
import sys
from pathlib import Path

import numpy as np
from ai_edge_litert.interpreter import Interpreter

NAMES = {
    1: {"mic_norm.gamma": 6, "mic_norm.beta": 7, "ref_norm.gamma": 8, "ref_norm.beta": 9, "eps": 14,
        "lstm0.w": 19, "lstm0.r": 20, "lstm0.b": 10, "lstm1.w": 17, "lstm1.r": 18, "lstm1.b": 11, "mask.w": 16, "mask.b": 3},
    2: {"encode.w": 20, "encode.b": 21, "mic_norm.gamma": 5, "mic_norm.beta": 6, "ref_norm.gamma": 7, "ref_norm.beta": 8,
        "eps": 13, "lstm0.w": 18, "lstm0.r": 19, "lstm0.b": 9, "lstm1.w": 16, "lstm1.r": 17, "lstm1.b": 10,
        "mask.w": 15, "mask.b": 3, "decode.w": 22},
}

folder = Path(sys.argv[1])
header, blob = {}, b""
for part, names in NAMES.items():
    net = Interpreter(str(folder / f"dtln_aec_128_{part}.tflite"))
    net.allocate_tensors()
    for name, index in names.items():
        x = np.squeeze(net.get_tensor(index)).astype("<f4")
        header[f"{part}.{name}"] = {"dtype": "F32", "shape": list(x.shape), "data_offsets": [len(blob), len(blob) + x.nbytes]}
        blob += x.tobytes()
head = json.dumps(header).encode()
head += b" " * (-len(head) % 8)
(folder / "dtln_aec_128.safetensors").write_bytes(struct.pack("<Q", len(head)) + head + blob)
print(len(header), "tensors,", len(blob), "bytes")
