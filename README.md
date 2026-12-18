# Daimo

Daimo is a voice assistant that hears you, asks your agent and acts on your Windows screen.

```math
\underbrace{a}_{\text{audio}} \overset{\mathrm{Hear}}{\longrightarrow} \underbrace{q}_{\text{text}} \overset{\mathrm{Agent}}{\longrightarrow} \underbrace{r}_{\text{reply, actions}} \overset{\mathrm{See}\,\circ\,\mathrm{Act}}{\longrightarrow} \text{click}, \qquad r \overset{\mathrm{Speak}}{\longrightarrow} \text{voice}
```

**Goal.** Run the PC by voice with any agent, and send it only text.

```math
a \text{ stays on the machine}, \qquad \text{only } q \text{ and } r \text{ cross the network}
```

**Question.** Is the local part fast and precise enough that the agent is the only wait?

![Hear 0.07 s, See 0.28 s, Act 87.9%](docs/img/flow.svg)

| Step | Metric | Value | Conditions |
| :--- | :--- | ---: | :--- |
| Hear | time per phrase | 0.07 s | Parakeet TDT 0.6b v3, candle, CUDA, clean set ([bench](voice/bench/results/parakeet-candle-cuda.md)) |
| See | time per click | 0.28 s | Holo 3.1 0.8B, q8, llama.cpp, 1024 image tokens, 1.8 GB VRAM |
| Act | right element hit | 87.9% | ScreenSpot-v2, 771 tasks |

## Use

Download `daimo-setup.exe` from [Releases](https://github.com/TieBeTie/daimo/releases/latest) and run it. Windows 10 or 11, a microphone, and Claude Code, Codex or an OpenAI-compatible API.

| Key | |
| :--- | :--- |
| F9 | everything on or off |
| F6 | only the microphone |
| F10 | be quiet |
| F7 / F8 | speak slower / faster |

```powershell
cd core
cargo build --release --features cuda
```

Code map in [`core/ARCHITECTURE.md`](core/ARCHITECTURE.md), settings in [`docs/config-keys.md`](docs/config-keys.md). Code under [Apache-2.0](LICENSE), models under their own licenses ([THIRD_PARTY.md](THIRD_PARTY.md)).
