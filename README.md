# Daimo

Can a voice assistant **hear**, **see** and **act** on your screen **locally**, with only the agent remote?

![Hear 0.07 s, See 0.28 s, click accuracy 87.9%, Speak 0.14 s](docs/img/flow.svg)

Yes, Daimo is an open-source voice assistant for Windows: you speak, it does the work and answers aloud.

It clicks for you, explains what it did, and offers a choice when there are several ways.

It works with your programs through MCP servers, and without internet if you choose a local model.

<p align="center">
<img src="docs/img/apps/blender.svg" height="32" alt="Blender">&nbsp;&nbsp;
<img src="docs/img/apps/photoshop.svg" height="32" alt="Adobe Photoshop">&nbsp;&nbsp;
<img src="docs/img/apps/premierepro.svg" height="32" alt="Adobe Premiere Pro">&nbsp;&nbsp;
<img src="docs/img/apps/aftereffects.svg" height="32" alt="Adobe After Effects">&nbsp;&nbsp;
<img src="docs/img/apps/illustrator.svg" height="32" alt="Adobe Illustrator">&nbsp;&nbsp;
<img src="docs/img/apps/vscode.svg" height="32" alt="VS Code">&nbsp;&nbsp;
<img src="docs/img/apps/obsidian.svg" height="32" alt="Obsidian">&nbsp;&nbsp;
<img src="docs/img/apps/chrome.svg" height="32" alt="Google Chrome">&nbsp;&nbsp;
<img src="docs/img/apps/gmail.svg" height="32" alt="Gmail">&nbsp;&nbsp;
<img src="docs/img/apps/drive.svg" height="32" alt="Google Drive">&nbsp;&nbsp;
<img src="docs/img/apps/calendar.svg" height="32" alt="Google Calendar">
</p>

<p align="center">
<a href="https://www.youtube.com/watch?v=pltO8JA9XXg"><img src="docs/img/demo-play.jpg" width="720" alt="Demo video: Daimo, a voice assistant for Windows, explains code and notes on the screen"></a><br>
<sub>Demo in real time, 34 seconds</sub>
</p>

[**Download for Windows**](https://github.com/TieBeTie/daimo/releases/latest) · [Site](https://tiebetie.github.io/daimo/) · [How it works](#how-it-works)

## Control your programs by voice

| | Program | Say, for example | Connects through |
| :---: | :--- | :--- | :--- |
| <img src="docs/img/apps/blender.svg" width="22" height="22" alt=""> | **Blender** | "Add a sun light and make the cube glass" | [MCP for Blender](https://github.com/ahujasid/mcp-for-blender), [setup](#blender-by-voice) |
| <img src="docs/img/apps/photoshop.svg" width="22" height="22" alt=""> | **Adobe Photoshop, Premiere Pro, After Effects, Illustrator** | "Rename all layers by what is on them" | [adb-mcp](https://github.com/mikechambers/adb-mcp) |
| <img src="docs/img/apps/vscode.svg" width="22" height="22" alt=""> | **VS Code, Cursor** | "Show me where the loss is computed" | extension of Daimo |
| <img src="docs/img/apps/obsidian.svg" width="22" height="22" alt=""> | **Obsidian** | "Explain this formula step by step" | plugin of Daimo |
| <img src="docs/img/apps/chrome.svg" width="22" height="22" alt=""> | **Chrome, Brave** | "Find the documentation of this function" | extension of Daimo |
| <img src="docs/img/apps/gmail.svg" width="22" height="22" alt=""> | **Gmail, Google Drive, Calendar** | "What is on my calendar tomorrow?" | connectors of Claude |
| | **Any other program** | "Click Export" | a local model finds the button on the screen |

### Blender by voice

Install the MCP server and its Blender addon in PowerShell:

```powershell
winget install --id=astral-sh.uv -e
uvx mcp-for-blender install-addon
```

Enable the addon in Blender, then add the server to `%APPDATA%\Daimo\config.json` and restart Daimo:

```json
{
  "packs": {
    "blender": {
      "label": "Blender",
      "description": "Blender: 3D scene, objects, materials, render",
      "aliases": ["blender", "блендер"],
      "mcp": { "type": "stdio", "command": "uvx", "args": ["mcp-for-blender"] }
    }
  }
}
```

Any other stdio MCP server is added the same way, for Claude Code and for a model by API.

With Codex, one command is enough: `codex mcp add blender -- uvx mcp-for-blender`.

## How it works

Your voice becomes text on your machine, the agent never gets the audio, and its reply becomes clicks and speech.

```math
\underbrace{a}_{\text{audio}}\ \underset{0.07\ \mathrm{s}}{\overset{\mathrm{Hear}}{\longrightarrow}}\ \underbrace{q}_{\text{text}}\ \overset{\mathrm{Agent}}{\longrightarrow}\ \underbrace{r}_{\text{reply, actions}}\ \underset{0.28\ \mathrm{s},\ 87.9\%}{\overset{\mathrm{See}\,\circ\,\mathrm{Act}}{\longrightarrow}}\ \text{click},\qquad r\ \overset{\mathrm{Speak}}{\longrightarrow}\ \text{voice}.
```

The numbers and their conditions are in [Measurements](#measurements).

## Goal

Make you wait only for the agent, and send it only text.

```math
\min\ \bigl(\Delta t_{\rm Hear}+\Delta t_{\rm See}+\Delta t_{\rm Speak}\bigr)
\quad\text{under}\quad
a\ \text{stays on the machine},\qquad
\sum_{m\ \text{resident}}B(m)\le B_{\rm RAM},\ B_{\rm VRAM}.
```

## Model

Consider one turn of a talk: you speak, the agent answers, Daimo speaks and acts.

```math
\underbrace{a_t}_{\text{microphone}},\qquad
\underbrace{e_t}_{\text{speakers, loopback}},\qquad
\underbrace{q}_{\text{your phrase}},\qquad
\underbrace{r=(s,\ m_1,\ldots,m_k)}_{\text{speech and markers }[[\ldots]]},\qquad
\underbrace{x}_{\text{screenshot}}.
```

Audio comes in ticks of 0.2 s, and every rule below reads the same ticks, see [the audio path](docs/audio-path.md).

```math
\underbrace{\tilde a_t=\mathrm{AEC}(a_t,e_t)}_{\text{your voice without Daimo's}},\qquad
\underbrace{p_t=\mathrm{VAD}(\tilde a_t)}_{\text{chance of speech}},\qquad
\underbrace{\mathrm{rms}_t}_{\text{loudness of the tick}}.
```

Now consider the three tasks that turn $`a_t`$ into an action.

# Task 1. Hear

Turn $`\tilde a_t`$ into your phrase $`q`$ the moment you finish, and never into Daimo's own voice.

| Method / source | Context → computation | Idea |
| :--- | :--- | :--- |
| **Echo**<br>[echo.rs](core/crates/audio/src/echo.rs) | $`\tilde a_t=\mathrm{DTLN}(a_t,e_t)`$ | Removes only what Daimo plays, noise and other voices stay. |
| **End of turn**<br>[endpoint.rs](core/crates/turn/src/endpoint.rs) | $`\displaystyle\begin{aligned}&\text{was: pause}\ge0.9\ \mathrm{s}\\&\text{now: }\mathrm{ST}(q)\lor\text{pause}\ge0.5\ \mathrm{s}\end{aligned}`$<br>ST: Smart Turn says finished | A net decides you are done, not a fixed pause. |
| **Interrupt**<br>[barge.rs](core/crates/turn/src/barge.rs) | $`\displaystyle\begin{aligned}&\mathrm{voiced}_t\land\mathrm{rms}_t\gt\theta_t\ \text{2 ticks}\\&\Rightarrow\mathrm{stop}\\&\theta_t=\max(1.4\,\bar e,\,0.03)\end{aligned}`$<br>$`\bar e`$: peak of the echo | Louder than Daimo's own echo means it is you, so Daimo stops at once. |
| **Voice print**<br>[speaker.rs](core/crates/asr/src/speaker.rs) | $`\displaystyle\begin{aligned}&c=\cos(\mathrm{CAM}(q),v_{\rm you})\\&c\lt0.25\Rightarrow\text{drop}\end{aligned}`$ | Other people in the room are not heard. |
| **Recognition**<br>[asr](core/crates/asr/src/lib.rs) | $`q=\mathrm{ASR}(\tilde a_{[t_0,t_1]})`$<br>ASR: Parakeet or Whisper | Runs in the pause, before the turn ends, so the text is ready when it does. |
| **Learning**<br>[cross-teaching](https://github.com/TieBeTie/cross-teaching) | $`\displaystyle\begin{aligned}&[[\mathrm{heard}:a\mid b]]\ \Rightarrow\ s=q\,[a\mapsto b]\\&\overline{\Delta}\lt0\ \Rightarrow\ \text{accept}\end{aligned}`$<br>off by default, not run on real marks yet | The agent marks the words it is certain were heard wrong, and the recognition is taught those words alone, see [cross-teaching](https://github.com/TieBeTie/cross-teaching). |

# Task 2. Act

Turn the reply $`r`$ into actions while it streams in, each shown with the words about it.

| Method / source | Context → computation | Idea |
| :--- | :--- | :--- |
| **Markers**<br>[marker.rs](core/crates/speech/src/marker.rs) | $`\displaystyle\begin{aligned}&r\mapsto(s,m_1,\ldots,m_k)\\&m_i\in\mathrm{GRAMMAR}\end{aligned}`$ | One grammar gives the agent's prompt, the check in the core and the help. |
| **Timing**<br>[reply.rs](core/crates/speech/src/reply.rs) | $`m_i=[[\mathrm{goto}]]`$ waits for the next sentence of $`s`$ | A place is highlighted while Daimo speaks about it. |
| **Eye**<br>[holo.rs](core/crates/click/src/holo.rs) | $`(u,v)=\mathrm{Holo}(x,\text{phrase})`$<br>Holo 3.1 0.8B | A local model finds the point to click, the agent then gets a new screenshot. |
| **Tools**<br>[api_tools.rs](core/crates/app/src/api_tools.rs) | $`\displaystyle\begin{aligned}&\mathrm{read},\mathrm{search},\mathrm{edit},\\&\mathrm{run},\mathrm{remember},\ldots\end{aligned}`$ | One list builds the API schema, the prompt and the check before each action. |

# Task 3. Speak

Say $`s`$ as soon as its first piece is ready, with the models in memory before they are needed.

| Method / source | Context → computation | Idea |
| :--- | :--- | :--- |
| **Chunks**<br>[chunker.rs](core/crates/speech/src/chunker.rs) | $`s\mapsto(s_1,s_2,\ldots)`$, $`s_1`$ short | The first piece goes out early, so Daimo starts speaking before the reply ends. |
| **Voice**<br>[local.rs](core/crates/voice/src/local.rs) | $`\text{audio}=\mathrm{TTS}(s_i)`$<br>TTS: Zoey, Silero v5 or Microsoft | Local voices on the card, the online one as a choice. |
| **Preload**<br>[preload.rs](core/crates/app/src/preload.rs) | $`\mathrm{use}(m)\Rightarrow\mathrm{signal}(m')`$, $`m'\ne m`$ | The models share one scheduler, [offload](https://github.com/TieBeTie/offload). |

## Measurements

| Step | Metric | Value | Conditions |
| :--- | :--- | ---: | :--- |
| Hear | time per phrase | 0.07 s | Parakeet TDT 0.6b v3, candle, CUDA, clean set ([bench](voice/bench/results/parakeet-candle-cuda.md)) |
| See | time per click | 0.28 s | Holo 3.1 0.8B, q8, llama.cpp, 1024 image tokens, 1.8 GB VRAM |
| Act | right element hit | 87.9% | ScreenSpot-v2, 771 tasks |
| Speak | time to first sound | 0.14 s | Phonon 31M, voice Zoey, q8, warm model, one short sentence ([test](core/crates/voice/src/phonon.rs)) |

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

The code map is in [`docs/code.md`](docs/code.md), the settings in [`docs/config-keys.md`](docs/config-keys.md).

## Limits

- Windows 10 or 11 only, an NVIDIA GPU is recommended.
- The agent is Claude Code, Codex, an OpenAI-compatible API or a local Qwen3.5 on your machine.
- Without internet you need the local model, it is much weaker than Claude, so check what it did.
- The MCP servers for Blender and Adobe are made by other people, Daimo has no tests for them yet.
- Early: used daily by its author and a few testers since autumn 2026.
- Learning on your voice collects phrases and marks, the training itself is not connected to Daimo yet.
- Code under [Apache-2.0](LICENSE), models under their own licenses ([THIRD_PARTY.md](THIRD_PARTY.md)).
