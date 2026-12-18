# Daimo

Can a voice assistant **hear**, **see** and **act** on your screen **locally**, with only the agent remote?

![Hear 0.07 s, See 0.28 s, Act 87.9%](docs/img/flow.svg)

Yes, Daimo is the voice assistant that hears you, asks your agent and acts on Windows.

```math
\underbrace{a}_{\text{audio}}\ \underset{0.07\ \mathrm{s}}{\overset{\mathrm{Hear}}{\longrightarrow}}\ \underbrace{q}_{\text{text}}\ \overset{\mathrm{Agent}}{\longrightarrow}\ \underbrace{r}_{\text{reply, actions}}\ \underset{0.28\ \mathrm{s},\ 87.9\%}{\overset{\mathrm{See}\,\circ\,\mathrm{Act}}{\longrightarrow}}\ \text{click},\qquad r\ \overset{\mathrm{Speak}}{\longrightarrow}\ \text{voice}.
```

The numbers and their conditions are in the table below.

## Goal

Make you wait only for the agent, and send it only text.

```math
\Delta t_{\rm Hear}+\Delta t_{\rm See}\ll\Delta t_{\rm Agent},\qquad a\ \text{never leaves the machine}.
```

## Measurements

| Step | Metric | Value | Conditions |
| :--- | :--- | ---: | :--- |
| Hear | time per phrase | 0.07 s | Parakeet TDT 0.6b v3, candle, CUDA, clean set ([bench](voice/bench/results/parakeet-candle-cuda.md)) |
| See | time per click | 0.28 s | Holo 3.1 0.8B, q8, llama.cpp, 1024 image tokens, 1.8 GB VRAM |
| Act | right element hit | 87.9% | ScreenSpot-v2, 771 tasks |

## Use

Download `daimo-setup.exe` from [Releases](https://github.com/TieBeTie/daimo/releases/latest) and run it.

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

The code map is in [`core/ARCHITECTURE.md`](core/ARCHITECTURE.md), the settings in [`docs/config-keys.md`](docs/config-keys.md).

## Limits

- Windows 10 or 11 only, an NVIDIA GPU is recommended.
- The agent is Claude Code, Codex or an OpenAI-compatible API.
- Early: used daily by its author and a few testers since autumn 2026.
- Code under [Apache-2.0](LICENSE), models under their own licenses ([THIRD_PARTY.md](THIRD_PARTY.md)).
