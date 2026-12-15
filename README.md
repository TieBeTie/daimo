# Daimo

Open-source voice computer use for Windows. You talk, Daimo listens on your own machine, an LLM agent decides what to do, and Daimo does it: opens the note, the line of code or the page, edits files, runs commands, clicks on the screen, and answers aloud.

One program in Rust (`tutor-core.exe`). Speech recognition, end-of-turn detection, echo cancellation, the voice and the screen model all run locally. Only the agent itself is remote, and you choose which one.

> Status: early. Daimo has been used daily by its author and a small group of testers since autumn 2026. Expect rough edges.

## What it does

| Part | How |
|---|---|
| Hearing | Parakeet TDT 0.6b v3 on the CPU, or Whisper large-v3-turbo on the GPU. The language is detected automatically. |
| End of your phrase | A small network (Smart Turn v3) decides that you have finished, not a fixed pause. |
| Interrupting | Speak over Daimo and it stops. Echo cancellation (DTLN-aec) and a voice print (CAM++) keep it from hearing itself or other people. |
| Agent | Claude through Claude Code, ChatGPT through the Codex CLI, or any OpenAI-compatible API (`openai.base_url` in the config). Subscriptions work, an API key is not required for the first two. |
| Hands | Markers in the agent's reply: `[[goto: ...]]` opens a place in Obsidian, Cursor, VS Code or the browser and highlights it while Daimo speaks about it, `[[edit: ...]]`, `[[run: ...]]`, `[[read: ...]]`, plus clicks on the screen. |
| Eye | Holo 3.1 0.8B through llama.cpp gets a screenshot and a phrase and returns the point to click. |
| Voice | Local: Zoey (English) and Silero v5 (Russian). Online: Microsoft voices. Speed changes on the fly. |
| Screen | Cards next to the cursor with formulas, steps and reminders. A tray menu with chats, modes, memory and settings. |
| Memory | Daimo keeps what you ask it to remember between talks, in plain files you can read and edit. |
| Modes | Assistant, Tutor (Socratic, does not hand you the answer), Coder, English practice, and your own: a folder with a prompt and a `mode.json`. |

## Daimo and Open-SkyDive

[Open-SkyDive](https://github.com/Steelman-Labs/open-skydive) is a voice computer-use agent for the Mac. The two projects aim at the same idea from different sides. The Open-SkyDive column follows its authors' description on 2026-12-15.

| | Daimo | Open-SkyDive |
|---|---|---|
| System | Windows 10 and 11 | macOS |
| Language | Rust, one executable | Python |
| Speech recognition | Parakeet or Whisper, local | Parakeet, local, streaming |
| Agent | Claude Code, Codex CLI or an OpenAI-compatible API | an OpenAI-compatible API |
| Acting on the computer | file and window markers, editor and browser plugins, clicks through a local screen model | Dexter-1 |
| Voice answer | local or online voices, can be interrupted | see its README |
| Teaching modes, cards with formulas, memory | yes | see its README |
| License | Apache-2.0 | Apache-2.0 |

## Install

Download `daimo-setup.exe` from [Releases](https://github.com/TieBeTie/daimo/releases/latest) and run it. On the first start Daimo introduces itself by voice, finds your editors and browsers, and offers to install its plugins.

You need Windows 10 or 11 (x64), a microphone, and a login to Claude Code or Codex, or an API key for an OpenAI-compatible service. An NVIDIA GPU is recommended for the local voice, Whisper and the screen model. Parakeet runs on the CPU.

| Key | What it does |
|---|---|
| F9 | everything on or off: microphone, recognition, agent |
| F6 | only the microphone |
| F10 | be quiet |
| F7 / F8 | speak slower / faster |

## Build

```powershell
winget install Rustlang.Rustup
cd core
cargo test
cargo build --release
cargo build --release --features cuda   # needs the CUDA Toolkit (CUDA_PATH) and cl.exe on PATH
```

Models are not in the repository. Daimo downloads them on the first start from the addresses in [`voice/catalog.json`](voice/catalog.json).

## Where things are

| Path | What |
|---|---|
| `core/` | the program: a Cargo workspace, see [`core/ARCHITECTURE.md`](core/ARCHITECTURE.md) and [`docs/code.md`](docs/code.md) |
| `voice/config.json` | every setting with its default, described in [`docs/config-keys.md`](docs/config-keys.md) |
| `voice/prompts/`, `voice/modes/` | the prompts of the built-in modes and the extra modes |
| `voice/actions.json`, `voice/phrases/` | what each action tells the agent, and the voice commands |
| `browser-extension/`, `cursor-extension/`, `obsidian-plugin/` | the plugins that report the active tab and file and highlight places |
| `docs/` | the action markers, the audio path, the command grammar (mostly in Russian for now) |

## Privacy

Audio never leaves your computer. The text of your phrases goes to the agent you chose. Daimo keeps its journals locally. Sending them to the developers is off unless you set `logs_url` yourself.

## License

The code, prompts, sounds and icons of Daimo are under the [Apache License 2.0](LICENSE). The models and libraries Daimo downloads keep their own licenses, listed in [THIRD_PARTY.md](THIRD_PARTY.md). Note that the Silero voice is for non-commercial use only.

Made by Ramazan Kozhagulov.
