# Daimo

Can a voice assistant **hear**, **see** and **act** on your screen **locally**, with only the agent remote?

![Hear 0.07 s, See 0.28 s, click accuracy 87.9%, Speak 0.14 s](docs/img/flow.svg)

Yes, Daimo is the voice assistant that hears you, asks your agent and acts on Windows.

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
| **Preload**<br>[preload.rs](core/crates/app/src/preload.rs) | $`\mathrm{use}(m)\Rightarrow\mathrm{signal}(m')`$, $`m'\ne m`$ | The models share one scheduler, [predictive-offloading](https://github.com/TieBeTie/predictive-offloading). |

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
- The agent is Claude Code, Codex or an OpenAI-compatible API.
- Early: used daily by its author and a few testers since autumn 2026.
- Learning on your voice collects phrases and marks, the training itself is not connected to Daimo yet.
- Code under [Apache-2.0](LICENSE), models under their own licenses ([THIRD_PARTY.md](THIRD_PARTY.md)).
