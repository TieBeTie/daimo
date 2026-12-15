//! tutor-core: the voice tutor without Python on its hot path.
//!
//!     tutor-core                   the voice tutor with its icon, the microphone closed until F9
//!     tutor-core --listen          the same with the microphone open from the start
//!     tutor-core --text            messages from stdin, the answer spoken
//!
//!     tutor-core --replay rec.wav --silent   a recorded talk in place of the microphone, the answers not heard
//!     tutor-core --draw "what to draw" [--to dir]   one figure, as [[draw]] makes it; prints the path of the PNG
//!
//! Options: --mode tutor|assistant|director, --no-remote (no Remote Control session). TUTOR_STATE_DIR moves the saved
//! conversation elsewhere, so that a check does not continue the real talk.
//!
//! This file only puts the parts together; what happens when is in session.rs.
// a window program: a tester sees no console; a terminal that starts it is attached to below, the log goes to a file
// when there is no output at all (log.rs)
#![windows_subsystem = "windows"]

mod browser;
mod browsers;
mod chat_config;
mod doing;
mod registry;
mod exec;
mod extension;
mod extension_load;
mod local_models;
mod api_tools;
mod eye;
mod handoff;
mod trouble;
mod upload;
mod machine;
mod feedback;
mod welcome;
mod web_tools;
mod update;
mod plugins;
mod plugin_update;
mod own_model;
mod secret;
mod actions;
mod chats;
mod commands;
mod complaints;
mod compose;
mod config;
mod cpu;
mod crash;
mod draw;
mod extract;
mod hearing;
mod journal;
mod listen;
mod turn_net;
use trayui::locale;
mod log;
mod mailbox;
mod marks;
mod memory;
mod voice_print;
mod gpu;
mod main_window;
mod menu;
mod metrics;
mod modes;
mod places;
mod preload;
use trayui::popup;
mod readiness;
mod rules;
mod resident;
mod session;
mod settings;
mod shortcut_chat;
mod screenshot;
mod sound;
mod state;
mod talk;
use trayui::theme;
use trayui::tray;
mod ui;
mod windows;

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use turn::VoiceFloor;
use voice::player::Player;
use voice::local::{LocalSynth, SwitchSynth};
use voice::speaker::{EdgeSynth, Event, Output, Speaker, Voices};

use crate::actions::{Actions, Drawer, Roots};
use crate::listen::{Heard, ListenCfg, Listener};
use crate::log::say_log;
use crate::session::Session;
use crate::talk::TalkEvent;

fn main() {
    // started from a terminal (--text, --draw, the author's checks): its console takes the output and the input
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let value = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();

    let Some(voice_dir) = config::voice_dir() else {
        eprintln!("no voice/config.json above this program; set TUTOR_VOICE_DIR");
        std::process::exit(2);
    };
    // voice/config.json is the standard config and is only read; what the user changes goes to %APPDATA%\Tutor
    let config_file = voice_dir.join("config.json");
    config::use_user_file(config::user_file());
    // the numbers of the talk, from journals: tutor-core --metrics voice/sessions/2026-11-21.jsonl ... (--barge-metrics too)
    if flag("--metrics") || flag("--barge-metrics") {
        for path in args.iter().skip_while(|a| *a != "--metrics" && *a != "--barge-metrics").skip(1) {
            match metrics::read(Path::new(path)) {
                Ok(events) => {
                    let b = metrics::barge(&events);
                    println!("{path}: cut-ins {}, median after the voice {:?} s, false {:?}", b.cut_ins, b.median_s, b.false_share);
                    let e = metrics::ends(&events);
                    println!("{path}: ends {}, median after the last word {:?} s, too early {:?}", e.ends, e.median_s, e.early_share);
                }
                Err(e) => eprintln!("{path}: {e}"),
            }
        }
        return;
    }
    if let Some(what) = value("--draw") {
        let d = draw::Draw {
            voice_dir: voice_dir.clone(),
            state_dir: config::state_dir(),
            claude: which("claude").unwrap_or_else(|| "claude".into()),
        };
        let to = value("--to").map(PathBuf::from);
        let png = d.draw(&what, to.as_deref(), &|m| eprintln!("draw: {m}"));
        println!("{}", png.map_or("failed".into(), |p| p.display().to_string()));
        return;
    }
    let cfg_json: serde_json::Value = config::read(&config_file).unwrap_or_default();
    let mut cfg = match config::Config::load(&config_file) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    speech::set_rest_whole(cfg.speech_chunking != "sentences");
    voice::pauses::set(cfg.pauses_ms.iter().filter_map(|(k, v)| Some((k.chars().next()?, *v))));
    if let Some(m) = value("--mode") {
        cfg.prompt = m;
    }
    if flag("--no-remote") {
        cfg.remote_control = false;
    }
    let replay = value("--replay").map(PathBuf::from);
    let silent = flag("--silent");
    let state_dir: PathBuf = std::env::var_os("TUTOR_STATE_DIR").map(Into::into).unwrap_or_else(config::state_dir);
    // a panic is kept in crash.log of the state folder, whatever happens to the log of this run (crash.rs)
    crash::install(state_dir.clone(), cfg_json["crash_log"]["records_per_run"].as_u64().unwrap_or(20) as usize);
    // the modes: a broken built-in one stops the program like a broken config, a broken one of the user is named
    if let Err(e) = cfg.load_modes(&voice_dir, &state_dir) {
        eprintln!("{e}");
        std::process::exit(2);
    }
    for e in &cfg.modes.errors {
        say_log("mode", e);
    }
    let sounds = Arc::new(sound::Sounds { dir: voice_dir.join("sounds"), config: config_file.clone() });
    // «Глаз»: the model of config.json eye, a unit of the preload (eye.rs)
    let eye_model = config::get_str(&config_file, "eye").and_then(|id| cfg.models.eye_model(&id).cloned());
    let root = root_config(&voice_dir);
    // a replay's journal goes beside its conversation, not among the real talks. What it keeps is the user's
    // choice (config.json share): everything, numbers only, or nothing. Unset, it is numbers.
    let welcome_dir = config_file.parent().unwrap_or_else(|| Path::new(".")).join("memory/welcome");
    // the receiver and its code ship in every build: what goes follows the person's answer, numbers before it
    let route = upload::route(&cfg_json);
    let configured_share = journal::Share::parse(cfg_json["share"].as_str().unwrap_or("numbers"));
    let share = upload::scope(&welcome_dir, configured_share);
    let sessions = if replay.is_some() { state_dir.join("sessions") } else { voice_dir.join("sessions") };
    journal::open(sessions.clone(), share);
    crash::report(&state_dir);
    update::configure_list(cfg.update_releases.per_page, cfg.update_releases.timeout_s);
    tray::set_centre(cfg.tray_centre.centre());
    let mut upload_wake = None;
    if let Some((url, invite)) = route.filter(|_| replay.is_none()) {
        let (wake, requested) = std::sync::mpsc::sync_channel(1);
        upload_wake = Some(wake);
        let state = state_dir.clone();
        let workspace = voice_dir.clone();
        let welcome = welcome_dir.clone();
        let every = Duration::from_secs_f64(cfg_json["logs_every_s"].as_f64().unwrap_or(600.0).max(60.0));
        let codex_there = crate::draw::codex_exe(&cfg_json).is_some();
        std::thread::spawn(move || {
            let mut worker = upload::Worker::new(state, workspace, sessions, welcome, url, invite, configured_share);
            loop {
                worker.run(|| {
                    let windows = machine::ask_windows();
                    let nvidia = windows["gpus"].as_array().is_some_and(|g| {
                        g.iter().any(|x| x["name"].as_str().is_some_and(|n| n.contains("NVIDIA")))
                    });
                    let found = serde_json::json!({
                        "claude": find_claude().is_some(), "codex": codex_there,
                        "obsidian": actions::obsidian_installed(), "nvidia": nvidia,
                        "editor": actions::editor(which).map(|p| p.file_stem().unwrap_or_default().to_string_lossy().to_string()),
                    });
                    machine::report(&windows, &found, env!("CARGO_PKG_VERSION"))
                });
                if matches!(requested.recv_timeout(every), Err(std::sync::mpsc::RecvTimeoutError::Disconnected)) {
                    break;
                }
            }
        });
    }

    if replay.is_some() {
        cfg.echo_cancel = false; // the recordings are what went to recognition, already cleaned
                                 // the model may not run commands either: a recorded «запусти лайв» must not start it again
        cfg.permission_mode = "default".into();
        cfg.complaint_book = false;
    }
    let rt = tokio::runtime::Runtime::new().expect("tokio");
    // the speaker reports the end of the speech to the actions, which are made after it
    let actions_cell: Arc<OnceLock<Arc<Actions>>> = Arc::new(OnceLock::new());
    let (s2, a2) = (sounds.clone(), actions_cell.clone());
    // the voice that reads aloud: Microsoft's online one, or a local model (config.json tts, chosen in the menu)
    let local = Arc::new(
        // Silero v5 in Rust, in this process (the model: voice/models/silero-v5-ru)
        LocalSynth::new(voice_dir.join("models/silero-v5-ru")).with_log(|m| say_log("tts", &m)),
    );
    if replay.is_none() {
        // only chosen: the model loads with F9 and leaves with it, nothing is in memory while the microphone is off
        if let Some(v) = config::get_str(&config_file, "tts").filter(|v| !v.is_empty() && v != "microsoft" && cfg.models.server_voice(v).is_none()) {
            local.choose(&v);
        }
    }
    // a voice of the person's own server (config.json models.mouth, engine wyoming), when one is chosen
    let server_voice = Arc::new(std::sync::Mutex::new(config::get_str(&config_file, "tts").and_then(|v| cfg.models.server_voice(&v))));
    // English sentences of a local voice: Phonon in this process (config.json phonon_model, phonon_voice)
    // Zoey on the card (config.json phonon_card, a build with the feature cuda and its libraries here): Daimo puts her
    // there while no owner of the card runs (gpu_owners) and its free memory is above the reserve (preload.reserve_fraction)
    let gpu_owners: Vec<String> = cfg_json["gpu_owners"].as_array().into_iter().flatten().filter_map(|o| o.as_str().map(String::from)).collect();
    let phonon_card_possible = cfg!(feature = "cuda") && gpu::libraries_present(&cuda_late_libraries());
    let phonon_card = Arc::new(AtomicBool::new(config::get_bool(&config_file, "phonon_card").unwrap_or(cfg.phonon_card)));
    let placer = {
        let chosen = phonon_card.clone();
        let owners = gpu_owners.clone();
        let reserve = cfg.preload.reserve_fraction.card;
        let card = std::sync::Mutex::new(None::<gpu::Card>);
        move || {
            if !phonon_card_possible || !chosen.load(Ordering::SeqCst) {
                return voice::phonon::Place::Processor;
            }
            let mut card = card.lock().unwrap();
            if card.is_none() {
                *card = gpu::Card::open();
            }
            match card.as_ref() {
                Some(c) if gpu::card_free(&c.look(&[std::process::id()]), &owners, reserve) => voice::phonon::Place::Card,
                _ => voice::phonon::Place::Processor,
            }
        }
    };
    // the threshold of the head of a Zoey sentence (config.json phonon_head_db), changed by voice from the next sentence
    let phonon_head_db = Arc::new(std::sync::atomic::AtomicI32::new(
        config::get_f64(&config_file, "phonon_head_db").map_or(cfg.phonon_head_db, |db| db.round() as i32),
    ));
    let english = (!cfg.phonon_model.is_empty() && voice_dir.join(&cfg.phonon_model).is_dir()).then(|| {
        Arc::new(
            voice::phonon::PhononSynth::new(voice_dir.join(&cfg.phonon_model), &cfg.phonon_voice)
                .with_log(|m| say_log("tts", &m))
                .placed_by(placer)
                .with_head_db(phonon_head_db.clone()),
        )
    });
    let phonon_available = english.is_some();
    // Daimo's scheduler of its models (preload.rs, config.json preload): when each one loads and leaves the memory
    let card_share = Arc::new(gpu::CardShare::default());
    let preload = {
        let share = card_share.clone();
        let (zoey, owners, reserve) = (english.clone(), gpu_owners.clone(), cfg.preload.reserve_fraction.card);
        let card = std::sync::Mutex::new(None::<gpu::Card>);
        let room = move || {
            let mut card = card.lock().unwrap();
            if card.is_none() {
                *card = gpu::Card::open();
            }
            card.as_ref().map_or(0, |c| {
                share.room(&c.look(&[std::process::id()]), &owners, reserve, zoey.as_ref().is_some_and(|z| z.on_card()) as u64)
            })
        };
        let whisper = asr::whisper::WhisperCfg::from_config(&voice_dir, &cfg_json).map_or_else(|_| PathBuf::new(), |w| w.model);
        let dirs = [
            ("silero", voice_dir.join("models/silero-v5-ru")),
            ("zoey", voice_dir.join(&cfg.phonon_model)),
            ("parakeet", voice_dir.join(PARAKEET)),
            ("whisper", whisper),
            ("formula", formula_config(&root, &voice_dir).and_then(Result::ok).map_or_else(PathBuf::new, |f| f.model_dir)),
            // the eye may change while Daimo runs, its unit's bytes may not: room for the largest model on this disk
            ("eye", cfg.models.eye.iter().map(|m| voice_dir.join(&m.files)).max_by_key(|dir| local_models::folder_bytes(dir)).unwrap_or_default()),
        ];
        // a block of Parakeet's encoder (parakeet.0 to parakeet.23): its own bytes in the safetensors
        let blocks = asr::CandleParakeet::block_bytes(&voice_dir.join(PARAKEET)).unwrap_or_default();
        let block = |name: &str| name.strip_prefix("parakeet.").and_then(|i| i.parse::<usize>().ok()).and_then(|i| blocks.get(i).copied());
        let bytes = |name: &str| block(name).unwrap_or_else(|| dirs.iter().find(|(n, _)| *n == name).map_or(0, |(_, d)| local_models::folder_bytes(d)));
        // each load, unload and use of a model goes to the journal with the memory at that moment (kind "preload"),
        // written on a thread of its own: the scheduler and the uses only send
        let (told, lines) = std::sync::mpsc::channel::<serde_json::Value>();
        let told = std::sync::Mutex::new(told);
        std::thread::Builder::new()
            .name("preload-journal".into())
            .spawn(move || {
                let card = gpu::Card::open();
                for mut line in lines {
                    let look = card.as_ref().map(|c| c.look(&[std::process::id()]));
                    if let (Some(line), serde_json::Value::Object(memory)) = (line.as_object_mut(), gpu::memory_fields(look.as_ref())) {
                        line.extend(memory);
                    }
                    journal::jlog("preload", line);
                }
            })
            .expect("the thread of the scheduler's journal");
        let tell = move |line| {
            let _ = told.lock().map(|t| t.send(line));
        };
        Arc::new(preload::Preload::start_told(&cfg.preload, bytes, room, tell).unwrap_or_else(|e| panic!("config.json preload: {e}")))
    };
    let voice_uses = {
        let l = local.clone();
        let _ = preload.own("silero", offload::owners::Owner::new(move || l.load(), { let l = local.clone(); move || l.unload() }));
        if let Some(en) = english.clone() {
            let e = en.clone();
            let _ = preload.own("zoey", offload::owners::Owner::new(move || e.model().map(|_| ()).map_err(|x| x.to_string()), move || en.unload()));
        }
        let unit = |name: &str| preload.unit(name).unwrap_or_else(|| panic!("config.json preload.units has no {name}"));
        Arc::new(voice::local::VoiceUses {
            silero: unit("silero"),
            zoey: unit("zoey"),
            waits: std::sync::Mutex::new(preload.notifier()),
            hints: std::sync::Mutex::new(preload.notifier()),
            soon: preload::Signal::SentenceSoon as u32,
            keeps: preload.keeps(),
        })
    };
    if let Some(model) = eye_model {
        if let Err(e) = eye::start(&voice_dir, model, &preload) {
            say_log("eye", &format!("off: {e}"));
        }
    }
    // the person's choice when there is one, else by the language of the interface (trouble.rs)
    let english_on = Arc::new(AtomicBool::new(
        config::get_bool(&config_file, "phonon").unwrap_or_else(|| trouble::english_voice_by_default(&cfg.locale)),
    ));
    // the speakers chosen in the menu, shared with each player opened: a new choice makes the next sentence reopen
    let speaker_choice = Arc::new(std::sync::Mutex::new(cfg.speaker_device.clone()));
    let speaker_choice_menu = speaker_choice.clone();
    let speaker = Speaker::new(
        Box::new(SwitchSynth {
            server: server_voice.clone(),
            online: Box::new(EdgeSynth::new(rt.handle().clone(), cfg.edge()).with_log(|m| say_log("tts", &m))),
            local: local.clone(),
            english,
            english_on: english_on.clone(),
            preload: voice_uses,
            sentences: Default::default(),
            russian_voice: cfg.voice_ru_local.clone(),
        }),
        Box::new(move || {
            if silent {
                return Arc::new(voice::speaker::Silent::default()) as Arc<dyn Output>;
            }
            match Player::open_with(speaker_choice.clone()) {
                Ok(p) => Arc::new(p) as Arc<dyn Output>,
                Err(e) => panic!("speakers: {e}"),
            }
        }),
        Voices { ru: cfg.voice_ru.clone(), ru_spare: cfg.voice_ru_spare.clone(), en: cfg.voice_en.clone() },
        cfg.speaker(),
        Box::new(move |e| match e {
            Event::FirstAudio(d) => {
                marks::mark("tts_ready");
                say_log("tts", &format!("first chunk {:.2}s after the sentence was taken", d.as_secs_f64()))
            }
            Event::Retry { attempt, why } => say_log("tts", &format!("{why}, asking again ({attempt} of 3)")),
            Event::Holes(line) => say_log("sound", &line),
            Event::Failed(why) => {
                say_log("tts error", &why);
                s2.play("error");
            }
            Event::RunningDry => {
                std::thread::spawn(talk::drain_now); // off the speaker's thread: it keeps playing
            }
            Event::Idle => {
                if let Some(a) = a2.get() {
                    a.release_frames(); // the frames held while the tutor spoke may go
                }
            }
            Event::Playing(_) => {
                marks::mark("play_start");
                marks::report();
            }
        }),
    );
    speaker.set_lead(voice::speaker::Lead {
        guarded: cfg.drain_lead.profile != "median",
        window: cfg.drain_lead.window,
        default_s: cfg.drain_lead.default_ms / 1000.0,
        spare_s: cfg.drain_lead.spare_ms / 1000.0,
    });

    let (drawn_tx, mut drawn_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let (tool_tx, mut tool_rx) = tokio::sync::mpsc::unbounded_channel::<actions::ToolDone>();
    let (later_tx, mut later_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let drawer = Drawer {
        // the Manim environment is in the real ~/.tutor-mcp, also when TUTOR_STATE_DIR moves the conversation
        draw: Arc::new(draw::Draw {
            voice_dir: voice_dir.clone(),
            state_dir: config::state_dir(),
            claude: which("claude").unwrap_or_else(|| "claude".into()),
        }),
        done: drawn_tx,
        tool_done: tool_tx,
        later: later_tx,
        busy: Arc::new(AtomicBool::new(false)),
    };
    let roots = Roots {
        allowed: list(&root, "allowed_roots").into_iter().map(PathBuf::from).collect(),
        blocked: list(&root, "blocked_parts"),
        new_notes: root["new_notes_dir"].as_str().map(PathBuf::from),
    };
    // the memory of this user in the state folder, the standard grammars of the modes beside the prompts
    let memory = Arc::new(memory::Memory::new(&state_dir.join("memory"), &voice_dir.join("grammar"), cfg.memory.clone()));
    let actions = Arc::new(Actions::new(cfg.live_port, roots, sounds.clone(), state_dir.clone(), Some(drawer)).with_scroll_ms(cfg.scroll_ms).with_timeouts(&cfg.timeouts_ms).with_live_start(cfg.live_start.clone()).with_click_settle(cfg.tool_harness.click_settle.clone())
        .with_tools(api_tools::for_workspace(&daimo_workspace(&cfg), cfg.exec(Some(&exec::outputs_dir(&state_dir))), cfg.tool_harness.clone(), Some(memory.clone()))).with_memory(memory));
    ui::configure_results(Duration::from_secs_f64(cfg.tool_harness.result_hint_s));
    // the local models of «Ухо» with their files and compiled cache: the rows of the menu, measured when it is built
    // the models of the catalog with files on this disk, of either part: one group to measure, install and delete
    let with_files = cfg.models.ear.iter().chain(&cfg.models.mouth).chain(&cfg.models.eye).filter(|m| !m.files.is_empty()).cloned().collect();
    let installable = local_models::Group::load(with_files, &voice_dir, &state_dir).map(Arc::new);
    let whisper_cache = cfg.models.ear.iter().find(|model| model.engine == local_models::Engine::Whisper).map(|model| state_dir.join(&model.cache));
    actions.dry.store(replay.is_some(), std::sync::atomic::Ordering::SeqCst);
    let _ = actions_cell.set(actions.clone());

    let (talk_tx, mut talk_rx) = tokio::sync::mpsc::unbounded_channel::<TalkEvent>();
    // a value chosen in the hint of a setting's change goes the way of [[set: KEY = VALUE]]
    let set_tx = talk_tx.clone();
    let setup = talk::Setup {
        cfg: cfg.clone(),
        voice_dir: voice_dir.clone(),
        state_dir: state_dir.clone(),
        cwd: config::claude_cwd(),
        claude_exe: find_claude().unwrap_or_else(|| "claude".into()),
        actions: actions.clone(),
        events: talk_tx,
        keys: Arc::new(crate::secret::System),
    };
    // a `claude --resume` typed by hand in the tutor's folder runs on the same model and effort
    if let Err(e) = cfg.write_project_settings(&setup.cwd) {
        eprintln!("project settings: {e}");
    }
    let mut talk = talk::Talk::new(setup, speaker.clone());

    if flag("--text") {
        rt.block_on(text_mode(&mut talk, &speaker, cfg.loop_tick_ms));
        std::process::exit(0);
    }

    let nets = Arc::new(listen::Nets {
        echo: AtomicBool::new(cfg.echo_cancel),
        // «Только мой голос» works only with a print of my voice (voice_print.rs)
        speaker: AtomicBool::new(cfg_json["speaker_check"].as_bool().unwrap_or(false) && voice_print::exists(&state_dir, &state_dir.join("voice-print.json"), cfg.voice_print.phrases)),
        ear: match local_models::Chosen::of(&cfg.models, cfg_json["stt"].as_str().unwrap_or_default()) {
            Ok(chosen) => chosen,
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(2);
            }
        },
        smart_turn: AtomicBool::new(cfg.smart_turn),
        turn_wait_ms: cfg.turn_wait_ms.into(),
        whisper_cpu: AtomicBool::new(cfg_json["whisper_device"].as_str() == Some("cpu")),
        mic_device: std::sync::Mutex::new(cfg.mic_device.clone()),
        mic_changed: AtomicBool::new(false),
        capture: std::sync::Mutex::new(None),
        stt_stuck: AtomicBool::new(false),
    });
    let voice_setup = listen::VoiceSetup {
        model: on_candle(voice_dir.join("models/speaker/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx")),
        base: voice_dir.clone(),
        takes: cfg_json["speaker_takes"].as_str().unwrap_or("bench/takes/*.wav").to_string(),
        cache: state_dir.join("voice-print.json"),
        own: state_dir.clone(),
        min: cfg.speaker_min,
        min_s: cfg.speaker_min_s,
        live_every: cfg.speaker_live_ms / 1000.0,
    };
    let barge_speaker_min = cfg_json["barge_speaker_min"].as_f64().map(|v| v as f32);
    if barge_speaker_min.is_none() {
        say_log("barge", "config.json has no \"barge_speaker_min\": a cut-in is not checked for my voice");
    }
    let listen_cfg = ListenCfg {
        turn_model: voice_dir.join("models/smart-turn-v3/smart-turn-v3.2-cpu.onnx"),
        barge: cfg.barge(barge_speaker_min.unwrap_or(f32::NEG_INFINITY)),
        windows: cfg.windows(),
        // no threshold in config.json: no voice check of a cut-in, as before
        voice: barge_speaker_min.map(|_| voice_setup.clone()),
        barge_in: cfg.barge_in,
        floor: VoiceFloor::new(cfg.floor(), load_levels(&state_dir, cfg.voice_levels_kept)),
        levels_file: state_dir.join("voice-levels.json"),
        vad_model: vad_model(&voice_dir),
        replay: replay.clone(),
        nets: nets.clone(),
        // a replay's phrases are already recordings
        #[cfg(feature = "debug")]
        record: (cfg_json["record_input"].as_bool().unwrap_or(false) && share.keeps_words() && replay.is_none())
            .then(|| voice_dir.join("recordings")),
        echo: replay.is_none().then(|| listen::EchoSetup {
            litert: config::first_there(config::exe_dir().join("libLiteRt.dll"), voice_dir.join(".venv/Lib/site-packages/ai_edge_litert/libLiteRt.dll")),
            models: voice_dir.join("models/dtln_aec"),
            lead_ms: cfg.echo_lead_ms,
            offset_ms: cfg.echo_offset_ms,
        }),
    };
    let composer = composer(&cfg, &root, &voice_dir, &state_dir, &preload);
    let keys = keys(&config_file);
    let open = flag("--listen") || replay.is_some();
    let replay_mode = replay.is_some();

    let voice_dir_menu = voice_dir.clone();
    rt.block_on(async move {
        let replace = cfg_json["stt_replace"].as_object().map(hearing::replacements).unwrap_or_default();
        // the cores and threads of recognition from this processor, unless the config names them
        let cpu_plan = cpu::resolve(
            &cfg.cpu_stt_threads,
            cfg_json["cpu_stt_cores"].as_str().unwrap_or_default(),
            cfg_json["cpu_stt_cores_live"].as_str().unwrap_or_default(),
            cpu::detect(),
        );
        say_log("stt", &format!("processor plan: {cpu_plan:?}"));
        // the language of recognition, shared with every call of Whisper: a choice in the settings holds from the next phrase
        let speech_language = Arc::new(std::sync::Mutex::new(cfg.language.clone()));
        // the terms Whisper is told to spell, shared the same way: a chat brings its own back (chat_config)
        let speech_glossary = Arc::new(std::sync::Mutex::new(cfg_json["glossary"].as_str().unwrap_or_default().to_string()));
        let rec = hearing::Hearing::spawn(hearing::HearingCfg {
            model: voice_dir.join(PARAKEET),
            openvino: config::first_there(config::exe_dir().join("openvino"), voice_dir.join(".venv/Lib/site-packages/openvino/libs")),
            cache: state_dir.join("openvino-cache-rs"),
            vad_model: vad_model(&voice_dir),
            whisper: match asr::whisper::WhisperCfg::from_config(&voice_dir, &cfg_json) {
                Ok(w) => Some(asr::whisper::WhisperCfg { cuda_cache: whisper_cache.clone(), language: speech_language.clone(), glossary: speech_glossary.clone(), ..w }),
                Err(e) => {
                    say_log("stt", &format!("Whisper is not set up, only Parakeet runs: {e}"));
                    None
                }
            },
            cores: cpu_plan.cores,
            cores_live: cpu_plan.cores_live,
            threads: cpu_plan.threads,
            cut_ms: cfg.cpu_stt_cut_ms,
            resident: cfg.stt_resident,
            reload_late_s: cfg.stt_reload_late_s,
            replace,
            live_port: cfg.live_port,
            // the voice is checked before recognition (listen.rs Gate): a phrase found mine goes whole
            voice: None,
            nets: nets.clone(),
            stuck_s: cfg.stt_stuck_s,
            gpu_owners: cfg_json["gpu_owners"].as_array().into_iter().flatten().filter_map(|o| o.as_str().map(String::from)).collect(),
            card_possible: phonon_card_possible,
            card_share: card_share.clone(),
            card_reserve: cfg.preload.reserve_fraction.card,
            language: cfg.locale.clone(),
            preload: preload.clone(),
        });
        let (heard_tx, mut heard_rx) = tokio::sync::mpsc::unbounded_channel();
        let listener = Listener::spawn(listen_cfg, speaker.clone(), rec.clone(), heard_tx, false);
        let (loaded_tx, mut loaded_rx) = tokio::sync::mpsc::unbounded_channel::<bool>();
        let book = complaints::Book::new(
            Duration::from_secs_f64(cfg.complaint_every_s),
            voice_dir.join("complaints"),
            voice_dir.join("memory"),
        );
        let (tick_ms, live_check_s) = (cfg.loop_tick_ms, cfg.live_check_s);
        let mut s =
            Session::new(talk, speaker, actions, rec, composer, sounds, listener, cfg, config_file, loaded_tx, book);
        // Whisper on the card: without an NVIDIA card the first F9 says so (trouble.rs)
        s.no_card_warning = !trouble::nvidia_present();
        if s.no_card_warning {
            // a card without its driver is told apart from no card: its driver page is opened (trouble::Card)
            s.no_card_driver = trouble::card_of(&trouble::display_ids(), false) == trouble::Card::NoDriver;
        }
        s.refresh_chats();

        let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        // «да» to an offer said aloud (install, sign in) goes the way of the menu
        s.act = Some(cmd_tx.clone());
        // a newer release of an installed Daimo is fetched in the background and offered (update.rs)
        let update_dir = state_dir.join("update");
        // «Проверить обновления» wakes the same loop: a check at once, as the one by the clock
        let mut update_wake: Option<std::sync::mpsc::Sender<()>> = None;
        if let Some((program, level)) = std::env::current_exe().ok().and_then(|e| update::installed(&e)) {
            let dir = update_dir.clone();
            // at once at the start (update_first_s 0), then every update_every_s; a ready one is told to the session
            let (first, every) = update::schedule(&cfg_json);
            let ready = cmd_tx.clone();
            let (wake, woken) = std::sync::mpsc::channel();
            update_wake = Some(wake);
            std::thread::spawn(move || {
                update::run(first, every, woken, || match update::check(&program, &level, &dir, env!("CARGO_PKG_VERSION")) {
                    Ok(Some(tag)) => {
                        update::report(update::Status::Ready(tag.clone()));
                        let _ = ready.send(ui::Command::UpdateReady(tag));
                    }
                    Ok(None) => update::report(update::Status::Latest),
                    Err(error) => {
                        update::report(update::Status::Failed(error.clone()));
                        say_log("update", &format!("{error}; will retry"));
                    }
                });
            });
        }
        s.upload_wake = upload_wake;
        s.restore_welcome();
        let lights = s.lights.clone();
        // the programs of the assistants, looked for once: one installed later is seen after a restart
        // looked for again after an install from the menu, so the menu shows it at once
        let claude_found = Arc::new(AtomicBool::new(find_claude().is_some()));
        let codex_exe = crate::draw::codex_exe(&cfg_json);
        let codex_found = Arc::new(AtomicBool::new(codex_exe.is_some()));
        let (claude_menu, codex_menu) = (claude_found.clone(), codex_found.clone());
        // the assistant being installed from the menu or by voice: its row says «устанавливается»
        let installing: Arc<std::sync::Mutex<Option<&'static str>>> = Default::default();
        let installing_menu = installing.clone();
        // the local model being fetched again from its row, and the one whose delete waits for «да»
        let installing_model: Arc<std::sync::Mutex<Option<String>>> = Default::default();
        let confirm_delete: Arc<std::sync::Mutex<Option<String>>> = Default::default();
        let (installing_model_menu, confirm_delete_menu, ear_menu) = (installing_model.clone(), confirm_delete.clone(), installable.clone());
        let update_menu: Arc<std::sync::Mutex<Option<String>>> = Default::default();
        let update_shown = update_menu.clone();
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
        // listing the sound devices takes Windows seconds: asked once at the start in a thread, the menu never waits
        let devices = audio::devices::Watch::spawn();
        let menu_view = |s: &mut Session| crate::menu::MenuView {
            // looked for at each menu: a program installed by hand while the tutor runs shows at once
            claude_found: claude_menu.load(Ordering::SeqCst) || find_claude().is_some(),
            codex_found: codex_menu.load(Ordering::SeqCst) || crate::draw::codex_exe(&cfg_json).is_some(),
            installing: *installing_menu.lock().unwrap(),
            update: update_shown.lock().unwrap().clone().filter(|_| !s.cfg.silent_update), // silent: no row, no question
            // signed in when the program keeps its credentials, read at each menu: a sign-in shows at once
            claude_signed_in: trouble::signed_in("claude", &home),
            codex_signed_in: trouble::signed_in("codex", &home),
            inputs: devices.lists().0,
            outputs: devices.lists().1,
            mic_device: nets.mic_device.lock().unwrap().clone(),
            speaker_device: speaker_choice_menu.lock().unwrap().clone(),
            echo_on: nets.echo.load(Ordering::SeqCst),
            speaker_on: nets.speaker.load(Ordering::SeqCst),
            voice_print: voice_print::exists(&state_dir, &state_dir.join("voice-print.json"), s.cfg.voice_print.phrases),
            stt: nets.ear.get().id,
            language: s.cfg.language.clone(),
            models: s.cfg.models.clone(),
            ear_models: ear_menu.as_ref().map(|group| {
                let installing = installing_model_menu.lock().unwrap().clone();
                s.cfg.models.ear.iter().filter_map(|m| group.row(&m.id, m.id == chosen_row(&nets), s.open(), installing.as_deref())).collect()
            }).unwrap_or_default(),
            mouth_models: ear_menu.as_ref().map(|group| {
                let installing = installing_model_menu.lock().unwrap().clone();
                s.cfg.models.mouth.iter().filter_map(|m| group.row(&m.id, m.voices.contains(&local.voice()), local.loaded(), installing.as_deref())).collect()
            }).unwrap_or_default(),
            eye: eye::chosen(),
            eye_models: ear_menu.as_ref().map(|group| {
                let (installing, chosen) = (installing_model_menu.lock().unwrap().clone(), eye::chosen());
                s.cfg.models.eye.iter().filter_map(|m| group.row(&m.id, m.id == chosen, eye::loaded(), installing.as_deref())).collect()
            }).unwrap_or_default(),
            confirm_delete: confirm_delete_menu.lock().unwrap().clone(),
            tts: server_voice.lock().unwrap().as_ref().map_or_else(|| local.voice(), |v| v.id.clone()),
            phonon_available,
            phonon_on: english_on.load(Ordering::SeqCst),
            phonon_card_possible,
            phonon_card: phonon_card.load(Ordering::SeqCst),
            debug: cfg!(feature = "debug"),
            other_built: other_build().is_file(),
            sources: config::voice_dir().unwrap_or_default().join("../core/Cargo.toml").is_file(),
            building: BUILDING.load(Ordering::SeqCst),
            ..s.menu_view()
        };
        let view = Arc::new(std::sync::Mutex::new(menu_view(&mut s)));
        if crate::menu::log_at_start(cfg!(feature = "debug"), config::voice_dir().unwrap_or_default().join("../core/Cargo.toml").is_file()) {
            show_log(&voice_dir);
        }
        // the version before the greeting: the greeting marks itself shown, and a first install is no update
        // each version with the day it first started, for the history of «Обновления»
        update::record_version(&state_dir, env!("CARGO_PKG_VERSION"), &chrono::Local::now().format("%Y-%m-%d").to_string());
        let updated = crate::welcome::updated_once(&welcome_dir, env!("CARGO_PKG_VERSION"))
            .map(|before| (Some(before).filter(|b| !b.is_empty()), env!("CARGO_PKG_VERSION").to_string(), Duration::from_secs_f64(cfg_json["updated_note_s"].as_f64().unwrap_or(5.0))));
        let hello = crate::welcome::hello_once(&welcome_dir);
        // the first start of a new version sets up again an extension set up before and not proven with this one
        // (extension::due_again): the testers' extensions were set up in another browser than the one they use
        let extension_again = updated.is_some() && crate::extension::shipped_version(&crate::extension::folder(&voice_dir))
            .is_some_and(|version| crate::extension::due_again(&state_dir, &version));
        let shown_view = view.clone();
        if replay_mode {
            say_log("replay", "no keys and no icon: the tutor that runs keeps them")
        } else if let Err(e) =
            ui::spawn(keys, cmd_tx.clone(), lights.mic.clone(), move || lights.state(), move || {
                // the check of the releases runs on its own thread: its words are read fresh each time the view is
                let mut v = shown_view.lock().unwrap().clone();
                v.update_status = update::status().words(v.silent_update, &v.locale);
                v.update_now = update::status();
                v.releases = update::RELEASES.kept();
                v.version = env!("CARGO_PKG_VERSION").to_string();
                v
            }, hello, updated)
        {
            say_log("ui", &format!("no keys and no icon: {e}"));
        } else {
            // a click on a shortcut: the chat now, and on each later click while Daimo runs
            if !shortcut_chat::listen() {
                say_log("ui", "no event for the shortcuts: a click on one will not open the chat");
            }
            if shortcut_chat::chat_at_start(&args) {
                ui::open_main();
            }
        }
        // the model to think with: a chosen one that is missing gives way to the other that is here, and with none
        // Daimo says so at the first starts and answers any phrase shortly (trouble::brain_to_use, no_brain)
        let (claude_here, codex_here) = (find_claude().is_some(), crate::draw::codex_exe(&cfg_json).is_some());
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
        let (claude_state, codex_state) = ((claude_here, trouble::signed_in("claude", &home)), (codex_here, trouble::signed_in("codex", &home)));
        if let Some(b) = trouble::brain_to_use(&s.cfg.brain, claude_state, codex_state) {
            say_log("brain", &format!("{} is missing here: {b} answers instead", s.cfg.brain));
            s.change_brain(b).await;
        }
        let own_model = crate::own_model::ready(&s.own_servers());
        // no model ready to think with (none installed, or the chosen one not signed in): Daimo names none, opens its
        // menu and asks to choose one (the trial said «я думаю через Claude» with no sign-in, 2026-11-26)
        let (claude_state, codex_state) = ((find_claude().is_some(), trouble::signed_in("claude", &home)), (crate::draw::codex_exe(&cfg_json).is_some(), trouble::signed_in("codex", &home)));
        s.no_brain = !trouble::model_ready(&s.cfg.brain, claude_state, codex_state, own_model);
        if extension_again && !s.welcome_due {
            say_log("extension", "a new version: the extension is set up again");
            s.install_browser_extension(false);
        }
        // the first start opens the microphone by itself: «Мастер» begins at once, without waiting for F9
        if open || s.welcome_due {
            let _ = cmd_tx.send(ui::Command::Toggle);
        } else {
            say_log("mic", "muted, press F9 to start");
        }
        // the model the person chose, kept while the model answers with another of its list ([[set: model = ID]])
        let mut model_before: Option<String> = None;
        // «Записать мой голос» under way: the phrase to repeat now (voice_print.rs)
        let mut calibration: Option<voice_print::Calibration> = None;
        let voice_cache = state_dir.join("voice-print.json");
        // the card with «Стоп» and the phrase read out, both in the language of the interface now
        let ask_repeat = |s: &mut Session, c: &voice_print::Calibration| {
            *nets.capture.lock().unwrap() = Some(c.take());
            crate::ui::voice_print(&c.card(&s.cfg.locale), &s.cfg.locale);
            s.speaker.say(&c.phrase(&s.cfg.locale).unwrap_or_default(), vec![]);
        };
        let mut live_check = tokio::time::interval(Duration::from_secs_f64(live_check_s));
        let mailbox_dir = state_dir.join("inbox"); // messages from a project thread or the coordinator
        loop {
            tokio::select! {
                c = cmd_rx.recv() => match c {
                    Some(ui::Command::Toggle) => s.toggle().await,
                    Some(ui::Command::Click) => {
                        let command = ui::left_click(s.open());
                        say_log("tray", &format!("click runs {command:?}"));
                        match command {
                            ui::Command::Mic => s.mic(),
                            _ => s.toggle().await,
                        }
                    }
                    Some(ui::Command::Mic) => s.mic(),
                    Some(ui::Command::Stop) => s.stop().await,
                    Some(ui::Command::ChooseBrowser(browser, profile)) => {
                        // the browser of goto, web_search, web_fetch and the extension, with its profile
                        config::set_key(&s.config_file, "browser", serde_json::Value::String(browser.clone()));
                        config::set_key(&s.config_file, "browser_profile", serde_json::Value::String(profile.clone()));
                        say_log("browser", &format!("{browser} {profile} chosen in the tools"));
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::CutIn) => if s.speaker.is_speaking() { s.stop().await },
                    // every change of a setting is the [[set]] of its key: one way, its card always shown
                    Some(c @ (ui::Command::Slower | ui::Command::Faster | ui::Command::Rate(_) | ui::Command::Volume(_)
                    | ui::Command::SoundVolume(_) | ui::Command::Chunking(_) | ui::Command::EditSetting(..))) => {
                        // one way for every change of a setting: the same Set a [[set]] marker sends
                        if let Some((key, value)) = settings::as_set(&c, &menu_view(&mut s), s.cfg.rate_step) {
                            let by = crate::rules::HAND;
                            let deferred = (crate::rules::rule("set", by).to_model == crate::rules::ToModel::NextUser).then(|| s.queue_target());
                            let _ = set_tx.send(TalkEvent::Set { key: key.to_string(), value, show: None, by, deferred });
                        }
                    }
                    Some(ui::Command::MicDevice(name)) => {
                        // the listener reopens the microphone at once, between phrases
                        say_log("mic", &format!("device: {}", name.as_deref().unwrap_or("Windows default")));
                        *nets.mic_device.lock().unwrap() = name.clone();
                        nets.mic_changed.store(true, Ordering::SeqCst);
                        config::set_key(&s.config_file, "mic_device", name.map_or(serde_json::Value::Null, serde_json::Value::String));
                        s.sounds.play("change");
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::SpeakerDevice(name)) => {
                        // the next sentence finds its player no longer current and opens the speakers chosen
                        say_log("tts", &format!("speakers: {}", name.as_deref().unwrap_or("Windows default")));
                        *speaker_choice_menu.lock().unwrap() = name.clone();
                        config::set_key(&s.config_file, "speaker_device", name.map_or(serde_json::Value::Null, serde_json::Value::String));
                        s.sounds.play("change");
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    // the tour from the modes of the menu: as by its name, the microphone opens and it begins
                    Some(ui::Command::ShowLog) => show_log(&voice_dir),
                    Some(ui::Command::Mode(m)) if m == "welcome" => {
                        if s.open() {
                            s.welcome().await
                        } else {
                            s.welcome_due = true;
                            s.toggle().await
                        }
                    }
                    Some(ui::Command::Mode(m)) => s.change_mode(&m, true).await,
                    Some(ui::Command::Brain(brain)) => {
                        s.request_brain(brain);
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::SwitchBrain(brain, choice)) => {
                        s.choose_brain(brain, choice).await;
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::WaitWork) => ui::hide_hint(),
                    Some(ui::Command::StopWork(work)) => s.stop_work(work).await,
                    Some(ui::Command::Retry) if s.open() => s.retry(),
                    Some(ui::Command::Retry) => {}
                    // a local model of «Ухо» (local_models.rs): the row starts it, deletes it after «да», fetches it again
                    Some(ui::Command::ModelStart(id)) => {
                        // a model of the voice: its first voice reads from now on
                        if let Some(first) = s.cfg.models.mouth.iter().find(|m| m.id == id).and_then(|m| m.voices.first()) {
                            choose_voice(first, &s.cfg.models, &server_voice, &local, &s.config_file);
                        } else if let Some(model) = s.cfg.models.eye_model(&id).cloned() {
                            choose_eye(model, &s.config_file, "from the menu");
                        } else if id != chosen_row(&nets) {
                            let _ = cmd_tx.send(ui::Command::Stt(id));
                        } else if !s.open() {
                            s.toggle().await;
                        }
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::ModelDelete(id)) => {
                        *confirm_delete.lock().unwrap() = Some(id);
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::ModelDeleteNo) => {
                        *confirm_delete.lock().unwrap() = None;
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::ModelDeleteYes(id)) => {
                        if let Some((group, model)) = installable.as_ref().and_then(|group| group.find(&id).map(|model| (group, model))) {
                            // in memory now: the recognition chosen with the microphone on, or the voice model reading
                            let in_use = (id == chosen_row(&nets) && s.open()) || (model.voices.contains(&local.voice()) && local.loaded()) || (id == eye::chosen() && eye::loaded());
                            match model.delete(&group.place(), in_use) {
                                Ok(freed) => {
                                    say_log("models", &format!("{id} deleted, {freed} bytes freed"));
                                    *confirm_delete.lock().unwrap() = None;
                                    s.sounds.play("change");
                                }
                                // loaded since the question: the question stays and now says to unload first
                                Err(e) => say_log("models", &e),
                            }
                        }
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::ModelInstall(id)) => {
                        if let Some(group) = installable.clone().filter(|group| group.find(&id).is_some()) {
                            *installing_model.lock().unwrap() = Some(id.clone());
                            *view.lock().unwrap() = menu_view(&mut s);
                            let tx = cmd_tx.clone();
                            std::thread::spawn(move || {
                                let model = group.find(&id).unwrap();
                                let fetched = model.install(&group.place(), &models::http_get);
                                if let Err(e) = &fetched {
                                    say_log("models", &format!("{id}: {e}"));
                                }
                                let _ = tx.send(ui::Command::ModelInstalled(id, fetched.is_ok()));
                            });
                        }
                    }
                    Some(ui::Command::ModelInstalled(id, ok)) => {
                        *installing_model.lock().unwrap() = None;
                        let label = installable.as_ref().and_then(|group| group.find(&id)).map(|model| model.label.clone()).unwrap_or(id);
                        let st = crate::locale::strings(&s.cfg.locale);
                        s.speaker.say(&st.f(if ok { "say.model_installed" } else { "say.model_install_failed" }, &[&label]), vec![]);
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::Claude(key, value)) => {
                        s.change_claude(key, &value).await;
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::Settings(section)) => ui::open_settings(section),
                    Some(ui::Command::OpenMain) => ui::open_main(),
                    // the folder of the person's own modes, made if it is not there yet: a new mode goes there
                    Some(ui::Command::OpenModes) => {
                        if let Some(dir) = s.cfg.modes.dirs.first() {
                            if let Err(e) = std::fs::create_dir_all(dir) {
                                say_log("modes", &format!("folder {}: {e}", dir.display()));
                            }
                            actions::open_uri(&dir.to_string_lossy());
                        }
                    }
                    // a typed line of the main window takes the path of a spoken phrase
                    Some(ui::Command::Typed(text)) => {
                        s.typed(text).await;
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::TypedImage(text, image)) => s.typed_image(text, image).await,
                    Some(ui::Command::OpenChat(provider, id)) => {
                        s.open_chat(provider, &id);
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    // the chats of the main window (docs/scenario-graph.md, «Тип чата», «Голосовой чат»)
                    Some(ui::Command::NewChatPage) => {
                        s.new_chat_page();
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::NewChat(provider)) => {
                        s.new_chat(provider);
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::VoiceChat(provider, id)) => {
                        s.voice_chat(provider, &id);
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::ChatPicker(key)) => ui::ask_menu(ui::Asked::Picker(key)),
                    Some(ui::Command::ChatMenu(key)) => ui::ask_menu(ui::Asked::ChatMenu(key)),
                    Some(ui::Command::DeviceMenu(section)) => ui::ask_menu(ui::Asked::Devices(section)),
                    Some(ui::Command::VoiceOut) => {
                        s.toggle_voice_out();
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::ChatModel(key, provider, model)) => {
                        s.chat_model(&key, provider, &model, None).await;
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::ChatApiModel(key, address, model)) => {
                        s.chat_model(&key, "api", &model, Some(&address)).await;
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::ChatEffort(key, effort)) => {
                        s.chat_effort(&key, &effort).await;
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    // asked on its own button by the thread of the icon (ui::opens_here), it never comes here
                    Some(ui::Command::DeleteChat(_)) => {}
                    Some(ui::Command::DeleteChatYes(key)) => {
                        s.queue_chat_deletion(&key);
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::HideChat(key)) => {
                        s.hide_chat(&key);
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::ChatOlder(key)) => {
                        s.older_chat(&key);
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::Share(value)) => {
                        s.choose_share(value);
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::SilentUpdate) => {
                        s.toggle_silent_update();
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::ResetSettings) => {
                        s.confirm_reset = true;
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::ResetSettingsNo) => {
                        s.confirm_reset = false;
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::ResetSettingsYes(folder)) => {
                        let done = s.reset_settings(folder);
                        let st = crate::locale::strings(&s.cfg.locale);
                        s.speaker.say(&st.t(if done { "say.settings_reset" } else { "say.settings_not_reset" }), vec![]);
                        s.sounds.play(if done { "change" } else { "error" });
                        *view.lock().unwrap() = menu_view(&mut s);
                        ui::apply_language();
                    }
                    Some(ui::Command::PackMode(key, mode)) => {
                        s.choose_pack_mode(&key, mode).await;
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::ClickMode(brain, mode)) => {
                        s.choose_click_mode(&brain, mode).await;
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::DaimoTools(brain)) => {
                        s.toggle_daimo_tools(brain).await;
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::DaimoTool(brain, tool)) => {
                        s.toggle_daimo_tool(&brain, &tool).await;
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::MemoryDaimo) => {
                        s.toggle_memory_daimo().await;
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::OwnModel) => s.ask_own_model(cmd_tx.clone()),
                    Some(ui::Command::OwnModelCheck) => {
                        s.check_own_model(cmd_tx.clone());
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::ApiModel(address, id)) => {
                        s.choose_api_model_at(&id, Some(&address)).await;
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::OwnModelProgress) => *view.lock().unwrap() = menu_view(&mut s),
                    Some(ui::Command::OwnModelKept(kept)) => {
                        s.own_model_kept(kept).await;
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::Codex(key, value)) => {
                        s.change_codex(key, &value).await;
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::Theme(theme)) => {
                        s.change_theme(theme);
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::Language(lang)) => {
                        s.change_language(lang);
                        *view.lock().unwrap() = menu_view(&mut s);
                        ui::open_language();
                        // a recording under way shows its phrase in the new language
                        if let Some(c) = &calibration {
                            crate::ui::voice_print(&c.card(&s.cfg.locale), &s.cfg.locale);
                        }
                    }
                    Some(ui::Command::OpenRemote(url)) => actions::open_uri(&url),
                    Some(ui::Command::SignIn(brain)) => sign_in(brain, crate::draw::codex_exe(&cfg_json).as_deref(), "login"), // looked for again: it may have been installed since the start
                    Some(ui::Command::SignOut(brain)) => sign_in(brain, crate::draw::codex_exe(&cfg_json).as_deref(), "logout"),
                    Some(ui::Command::Install(brain)) => {
                        *installing.lock().unwrap() = Some(brain);
                        *view.lock().unwrap() = menu_view(&mut s);
                        let name = if brain == "codex" { "Codex" } else { "Claude Code" };
                        let st = crate::locale::strings(&s.cfg.locale);
                        s.speaker.say(&st.f("say.installing", &[name]), vec![]);
                        let tx = cmd_tx.clone();
                        std::thread::spawn(move || {
                            let r = trouble::install(brain);
                            if let Err(e) = &r {
                                say_log("install", &format!("{brain}: {e}"));
                            }
                            let _ = tx.send(ui::Command::Installed(brain, r.is_ok()));
                        });
                    }
                    Some(ui::Command::Installed(brain, ok)) => {
                        *installing.lock().unwrap() = None;
                        // the program may have landed outside the PATH this process started with: looked for by name
                        let there = if brain == "codex" { crate::draw::codex_exe(&cfg_json).is_some() } else { find_claude().is_some() };
                        if brain == "codex" { &codex_found } else { &claude_found }.store(there, Ordering::SeqCst);
                        let name = if brain == "codex" { "Codex" } else { "Claude Code" };
                        let st = crate::locale::strings(&s.cfg.locale);
                        let key = if ok && there { "say.installed" } else { "say.install_failed" };
                        s.speaker.say(&st.f(key, &[name]), vec![]);
                        if ok && there {
                            if std::mem::replace(&mut s.no_brain, false) {
                                s.change_brain(brain).await; // the first model of this computer answers from now on
                            }
                            s.offer_sign_in(brain); // «установлен, открыть вход?»: the next «да» opens it
                        }
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::Feedback) => s.feedback().await,
                    Some(ui::Command::HintAnswer(text)) if s.open() => s.answer_hint(text),
                    Some(ui::Command::ToolFile(path, line)) => {
                        let opened = line.and_then(|line| actions::editor(which).map(|editor| (editor, line)))
                            .is_some_and(|(editor, line)| {
                                spawn::command(editor).arg("--goto")
                                    .arg(format!("{}:{line}", path.display())).spawn().is_ok()
                            });
                        if !opened {
                            actions::open_uri(&path.to_string_lossy());
                        }
                    }
                    Some(ui::Command::InstallBrowserExtension) => s.install_browser_extension(false),
                    Some(ui::Command::RetryWizardBrowserExtension) => s.install_browser_extension(true),
                    Some(ui::Command::WelcomeChoice(shown, choice)) if s.open() => s.welcome_choice(shown, choice).await,
                    Some(ui::Command::ConfirmVoiceShare(offered, yes)) if s.open() => s.confirm_voice_share(offered, yes),
                    Some(ui::Command::LeaveWelcome) if s.open() => s.leave_welcome().await,
                    Some(ui::Command::HintAnswer(_) | ui::Command::WelcomeChoice(..) | ui::Command::ConfirmVoiceShare(..)
                        | ui::Command::SkipWelcome | ui::Command::LeaveWelcome | ui::Command::Dismiss | ui::Command::Nothing) => {}
                    // the refresh beside «Установлена» and «Обновить» of the newest release: the list asked again and the
                    // same check as the one by the clock, at once (it fetches and unpacks the newest)
                    Some(ui::Command::CheckUpdate | ui::Command::UpdateTo(_)) => {
                        update::RELEASES.clear();
                        update::load_list();
                        match &update_wake {
                            Some(wake) => {
                                update::report(update::Status::Checking);
                                let _ = wake.send(());
                            }
                            None => update::report(update::Status::Failed(crate::locale::strings(&s.cfg.locale).t("update.status.not_installed"))),
                        }
                    }
                    Some(ui::Command::UpdateReady(tag)) => {
                        *update_menu.lock().unwrap() = Some(tag.clone());
                        s.update_ready = Some(tag);
                        s.ask_update(); // not when silent: applied in a quiet moment or at the next start
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::Update) => {
                        // the same path as the silent update: this Daimo ends, the launcher starts the version beside
                        let exe = std::env::current_exe().ok();
                        let restart = s.update_ready.clone().zip(exe).and_then(|(tag, exe)| update::restart_into(&exe, &tag, env!("CARGO_PKG_VERSION"), std::process::id()));
                        match restart {
                            Some(mut restart) => {
                                let st = crate::locale::strings(&s.cfg.locale);
                                s.speaker.say(&st.t("say.update.now"), vec![]);
                                tokio::time::sleep(Duration::from_millis(1500)).await;
                                match restart.spawn() {
                                    Ok(_) => {
                                        say_log("update", "confirmed: the new version starts");
                                        break;
                                    }
                                    Err(e) => say_log("update", &format!("the restart did not start: {e}")),
                                }
                            }
                            None => say_log("update", "nothing to apply"),
                        }
                    }
                    Some(ui::Command::Welcome) => {
                        if s.open() {
                            s.welcome().await
                        } else {
                            // the tour is a talk: the microphone opens and the tour begins with it
                            s.welcome_due = true;
                            s.toggle().await
                        }
                    }
                    Some(ui::Command::MemoryForget(fact)) => {
                        if let Some(m) = &s.actions.memory {
                            if let Err(e) = m.forget(&fact) {
                                say_log("memory", &format!("forget of {}:{}: {e}", fact.file, fact.line));
                            }
                        }
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::HintTab(slot)) => ui::hint_tab(slot),
                    Some(ui::Command::HintClose(slot)) => ui::hint_close(slot),
                    Some(ui::Command::MemoryUndo(file)) => {
                        if let Some(m) = &s.actions.memory {
                            if let Err(e) = memory::undo(m.dir(), &file) {
                                say_log("memory", &format!("undo of {}: {e}", file.display()));
                            }
                        }
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::VoicePrint(true)) => {
                        let st = crate::locale::strings(&s.cfg.locale);
                        if s.open() {
                            let c = voice_print::Calibration::start(&state_dir, s.cfg.voice_print.phrases);
                            // the print made before does not judge the voice that records the new one
                            nets.speaker.store(false, Ordering::SeqCst);
                            s.speaker.say(&st.f("voice_print.intro", &[&s.cfg.voice_print.phrases.to_string()]), vec![]);
                            ask_repeat(&mut s, &c);
                            crate::journal::jlog("voice_print", serde_json::json!({"started": true, "phrases": s.cfg.voice_print.phrases}));
                            calibration = Some(c);
                        } else {
                            s.speaker.say(&st.t("voice_print.mic_closed"), vec![]);
                        }
                    }
                    // «Стоп» on its card or Esc: the recording ends at once and its card goes; the print before stays
                    Some(ui::Command::VoicePrintStop | ui::Command::Escape) => {
                        if let Some(c) = calibration.take() {
                            c.stop();
                            *nets.capture.lock().unwrap() = None;
                            crate::ui::hide_hint();
                            s.speaker.stop(false);
                            s.speaker.say(&crate::locale::strings(&s.cfg.locale).t("voice_print.stopped"), vec![]);
                            crate::journal::jlog("voice_print", serde_json::json!({"stopped": true}));
                            *view.lock().unwrap() = menu_view(&mut s);
                        }
                    }
                    Some(ui::Command::VoicePrint(false)) => {
                        voice_print::forget(&state_dir, &voice_cache);
                        nets.speaker.store(false, Ordering::SeqCst);
                        config::set_key(&s.config_file, "speaker_check", serde_json::Value::Bool(false));
                        crate::journal::jlog("voice_print", serde_json::json!({"deleted": true}));
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::Net("speaker_check")) if !voice_print::exists(&state_dir, &voice_cache, s.cfg.voice_print.phrases) => {
                        say_log("nets", "speaker_check needs a print of the voice first");
                    }
                    Some(ui::Command::Net(key)) => {
                        let net = if key == "echo_cancel" { &nets.echo } else { &nets.speaker };
                        let on = !net.load(Ordering::SeqCst);
                        net.store(on, Ordering::SeqCst);
                        config::set_key(&s.config_file, key, serde_json::Value::Bool(on));
                        say_log("nets", &format!("{key} {}", if on { "on" } else { "off" }));
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::Stt(id)) => {
                        let Some(model) = s.cfg.models.ear_model(&id).cloned() else { continue };
                        nets.ear.set(model);
                        // a row of the menu runs on its own device: Whisper's goes to the card again
                        nets.whisper_cpu.store(false, Ordering::SeqCst);
                        config::set_key(&s.config_file, "stt", serde_json::Value::String(id.clone()));
                        config::set_key(&s.config_file, "whisper_device", serde_json::Value::String("auto".into()));
                        s.recognition_switched();
                        say_log("stt", &format!("{id} chosen from the menu"));
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::Tts(voice)) => {
                        choose_voice(&voice, &s.cfg.models, &server_voice, &local, &s.config_file);
                        // a Silero voice taken from the list holds the one check: Phonon is off again
                        english_on.store(false, Ordering::SeqCst);
                        config::set_key(&s.config_file, "phonon", serde_json::Value::Bool(false));
                        say_log("tts", &format!("{voice} chosen from the menu"));
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(command @ (ui::Command::Phonon | ui::Command::PhononCard)) => {
                        // Zoey reads every sentence, on the processor or on the card while it is free
                        let card = command == ui::Command::PhononCard;
                        english_on.store(true, Ordering::SeqCst);
                        phonon_card.store(card, Ordering::SeqCst);
                        config::set_key(&s.config_file, "phonon", serde_json::Value::Bool(true));
                        config::set_key(&s.config_file, "phonon_card", serde_json::Value::Bool(card));
                        say_log("tts", &format!("phonon on the {} from the menu", if card { "card" } else { "processor" }));
                        *view.lock().unwrap() = menu_view(&mut s);
                    }
                    Some(ui::Command::Restart) => {
                        if BUILT.swap(false, Ordering::SeqCst) && other_build().is_file() {
                            restart_other(&voice_dir_menu);
                            break;
                        }
                        // always the newest code: cargo brings the other build up to date in the background (the
                        // tutor keeps working, the menu item reads «Сборка…»; nothing changed takes seconds), then
                        // restarts into it by the same command
                        if !BUILDING.swap(true, Ordering::SeqCst) {
                            *view.lock().unwrap() = menu_view(&mut s);
                            let (voice_dir_build, tx) = (voice_dir_menu.clone(), cmd_tx.clone());
                            std::thread::spawn(move || {
                                let ok = build_other(&voice_dir_build);
                                BUILDING.store(false, Ordering::SeqCst);
                                if ok {
                                    BUILT.store(true, Ordering::SeqCst);
                                    let _ = tx.send(ui::Command::Restart);
                                }
                            });
                        }
                    }
                    // «Выход» just quits: the feedback is asked from the menu and by «я заканчиваю», not on the way out
                    Some(ui::Command::Quit) | None => {
                        // a fetched update is unpacked beside already: the next start through the launcher is the new version
                        break;
                    }
                },
                Some(cpu) = loaded_rx.recv() => s.loaded(cpu),
                h = heard_rx.recv() => match h {
                    Some(Heard::VoiceStarted) => {
                        s.quiet_since = std::time::Instant::now();
                        s.actions.clear_frames();
                        // the card of a voice recording stays while the phrase is repeated: its «Стоп» is there to press
                        if s.talk.mode() != "welcome" && calibration.is_none() {
                            ui::hide_hint();
                        }
                    },
                    Some(Heard::CutIn) => { s.actions.clear_frames(); s.cut_in().await; },
                    Some(Heard::Phrase(t)) if calibration.is_some() => {
                        say_log("you", &format!("{t} (a take of the voice print)"));
                        let next = calibration.as_mut().map(voice_print::Calibration::repeated);
                        match (next, calibration.clone()) {
                            (Some(voice_print::Next::More), Some(c)) => ask_repeat(&mut s, &c),
                            _ => {
                                calibration = None;
                                *nets.capture.lock().unwrap() = None;
                                // the print is made again from the new takes the next time «Только мой голос» is on
                                let _ = std::fs::remove_file(&voice_cache);
                                nets.speaker.store(false, Ordering::SeqCst);
                                crate::ui::hide_hint();
                                s.speaker.say(&crate::locale::strings(&s.cfg.locale).t("voice_print.done"), vec![]);
                                crate::journal::jlog("voice_print", serde_json::json!({"done": true}));
                                *view.lock().unwrap() = menu_view(&mut s);
                            }
                        }
                    }
                    Some(Heard::Phrase(t)) => s.heard(t).await,
                    Some(Heard::NoMic(_)) => s.no_mic(),
                    Some(Heard::TooQuiet) => s.too_quiet(),
                    None => break,
                },
                Some(ev) = talk_rx.recv() => match ev {
                TalkEvent::Connect { pack, on } => s.connect(&pack, on, true).await,
                TalkEvent::Error(e) => s.brain_error(&e),
                TalkEvent::Hint(hint) => s.show_hint(hint),
                TalkEvent::Step { hint, label, body, hints } => s.keep_step(hint, label, body, hints),
                TalkEvent::QuestionWithoutHint | TalkEvent::SilentWait => {}
                TalkEvent::OnlyThought => s.speaker.say(&crate::locale::strings(&s.cfg.locale).t("say.only_thought"), vec![]),
                TalkEvent::Look => s.request_look(),
                TalkEvent::Set { .. } if s.in_welcome() => {},
                // a chat opened brings a value this computer cannot take (a model removed since, a language off the
                // list): it stays as it is, and the model, which asked for nothing, hears nothing
                TalkEvent::Set { key, value, by, .. } if by == crate::rules::CHAT && !settings::fits_chat(&key, &value, &menu_view(&mut s)) => {
                    say_log("chat", &format!("{key} = {value} of the chat cannot be set here, it stays as it is"));
                }
                // [[set: COMPONENT]]: its keys, values now and allowed values go back to the model as a result
                TalkEvent::Set { key, value, by, .. } if value.is_empty() && key != "help" && by != crate::rules::CHAT => {
                    let described = settings::describe(&key, &menu_view(&mut s));
                    say_log("settings", &format!("{key} asked: {}", if described.is_some() { "described" } else { "unknown" }));
                    s.note(described.unwrap_or_else(|| format!("[No component or key {key} in the settings. {}]", settings::prompt_lines())));
                }
                // [[set: KEY = VALUE]] outside the schema of its component: refused with what is allowed
                TalkEvent::Set { key, value, .. } if matches!(settings::check(&key, &value, &menu_view(&mut s)), Some(Err(_))) => {
                    let why = settings::check(&key, &value, &menu_view(&mut s)).and_then(Result::err).unwrap_or_default();
                    say_log("settings", &format!("refused: {key} = {value}"));
                    s.note(format!("[Setting rejected: {why}]"));
                }
                TalkEvent::Set { key, value, show, by, deferred } => {
                    // the model switches a setting: those that can change now do, the rest wait for the next start
                    let before = settings::find(&key, &menu_view(&mut s)).and_then(|k| k.now);
                    let asked = value.clone();
                    let switch = crate::commands::hear(&s.cfg.locale).switch(&value);
                    let on = switch == Some(true);
                    match key.as_str() {
                        "mode" => {
                            let live = s.cfg.live_mode();
                            if live.as_deref() == Some(s.talk.mode()) && s.cfg.modes.get(&value).is_some() && Some(&value) != live.as_ref() {
                                // the director gives a phrase that is not about the video back: it is answered there
                                s.hand_back(&value).await
                            } else if s.cfg.shown_modes().contains(&value) && value != "welcome" {
                                s.change_mode(&value, false).await
                            } else {
                                s.settings_help(true)
                            }
                        }
                        // the model switches itself to another model of its brain's list for a hard question it answered
                        // weakly, and «back» to the one the person chose (a tester found Daimo «туповатый», 2026-11-25)
                        "model" => {
                            let codex = s.cfg.brain == "codex";
                            let now = if codex { s.cfg.codex.model.clone().unwrap_or_default() } else { s.cfg.model.clone() };
                            let known: Vec<String> = s.cfg.models_of_brain().into_iter().map(|c| c.id).collect();
                            match trouble::model_switch(&value, &now, &mut model_before, &known) {
                                Some(m) => {
                                    say_log("model", &format!("{m}, chosen by the model ({value})"));
                                    if codex { s.change_codex("model", &m).await } else { s.change_claude("model", &m).await }
                                }
                                None if value != now && value != "back" => s.settings_help(true),
                                None => {}
                            }
                        }
                        "tts" => {
                            choose_voice(&value, &s.cfg.models, &server_voice, &local, &s.config_file);
                            say_log("tts", &format!("{value} chosen by the model"));
                        }
                        "stt" if s.cfg.models.ear_model(&value).is_some() => {
                            if let Some(model) = s.cfg.models.ear_model(&value).cloned() {
                                nets.ear.set(model);
                            }
                            config::set_key(&s.config_file, "stt", serde_json::Value::String(value.clone()));
                            s.recognition_switched();
                            say_log("stt", &format!("{value} chosen by the model"));
                        }
                        // checked against the list of the config above (settings::check)
                        "language" => {
                            speech_language.lock().unwrap().clone_from(&value);
                            s.cfg.language.clone_from(&value);
                            config::set_key(&s.config_file, "language", serde_json::Value::String(value.clone()));
                            say_log("stt", &format!("language {value}, from the next phrase"));
                            *view.lock().unwrap() = menu_view(&mut s);
                        }
                        "eye" => match s.cfg.models.eye_model(&value).cloned() {
                            // a model with files missing would fail at the next click: its row of the window fetches them
                            Some(model) if installable.as_ref().is_some_and(|group| model.installed(&group.place())) => {
                                choose_eye(model, &s.config_file, if by == crate::rules::CHAT { "by the chat" } else { "by the model" });
                            }
                            _ if by == crate::rules::CHAT => say_log("chat", &format!("the eye {value} of the chat is not on this computer, the eye stays")),
                            _ => s.settings_help(true),
                        },
                        "locale" if matches!(value.as_str(), "ru" | "en") => {
                            s.change_language(&value);
                            *view.lock().unwrap() = menu_view(&mut s);
                            ui::apply_language();
                        }
                        "help" => s.settings_help(value == "invalid"),
                        "share" if matches!(value.as_str(), "text" | "numbers" | "off") => s.request_voice_share(&value),
                        "share" | "locale" | "stt" | "logs_url" | "invite" | "record_input" => s.settings_help(true),
                        // the browser's extension: the same setup as the menu row (extension.rs), the page and the steps shown
                        "plugin" if value == "browser" => s.install_browser_extension(false),
                        // a plugin of Daimo removed from «Инструменты»; the browser's own extension the person removes on its page
                        // a plugin of Daimo installed or removed from «Инструменты» (plugins.rs): the person sees the outcome
                        // on a hint, the model hears it too. The browser's own extension the person removes on its page.
                        "plugin" | "plugin_remove" if matches!(value.as_str(), "cursor" | "obsidian") || (key == "plugin_remove" && value == "browser") => {
                            use plugins::Trouble;
                            let removing = key == "plugin_remove";
                            let obsidian_json = std::fs::read_to_string(plugins::obsidian_json()).ok();
                            let outcome: Result<Option<std::path::PathBuf>, Trouble> = match (value.as_str(), removing) {
                                ("browser", _) => {
                                    crate::extension::remove(&state_dir);
                                    let browser = crate::extension::browser(&s.config_file);
                                    if let Some(b) = browser {
                                        // its page typed into a blank tab: Chrome opens none of its own pages from the command line
                                        if crate::browser::launch_in(b, crate::browser::profile(&s.config_file).as_deref(), "about:blank") {
                                            crate::extension_load::spawn_open(b, crate::extension::extensions_page(b), std::time::Duration::from_secs_f64(s.cfg.extension_load_wait_s.page));
                                        }
                                    }
                                    crate::journal::extension("removed", browser.unwrap_or("none"), true, "");
                                    Ok(None)
                                }
                                ("cursor", _) => match plugins::editor_cli_here() {
                                    None => Err(Trouble::NoEditor),
                                    Some(cli) if removing => plugins::remove_extension(&cli).map(|_| None).map_err(Trouble::Other),
                                    Some(cli) => plugins::install_extension(&voice_dir.join("plugins").join("active-tab-reporter.vsix"), &cli).map(|_| None).map_err(Trouble::Other),
                                },
                                (_, true) => crate::plugin_update::obsidian_folders(obsidian_json.as_deref()).iter()
                                    .filter_map(|folder| folder.ancestors().nth(3))
                                    .try_for_each(plugins::remove_obsidian).map(|_| None).map_err(Trouble::Other),
                                (_, false) => match plugins::obsidian_target(&s.cfg.workspace, obsidian_json.as_deref()) {
                                    Err(_) => Err(Trouble::NoVault),
                                    Ok(vault) => plugins::install_obsidian(&crate::plugin_update::shipped(&voice_dir, crate::plugin_update::OBSIDIAN), &vault, &plugins::obsidian_json())
                                        .map(|_| {
                                            actions::open_uri(&format!("obsidian://open?path={}", urlencoding::encode(&vault.display().to_string())));
                                            Some(vault)
                                        })
                                        .map_err(Trouble::Other),
                                },
                            };
                            if outcome.is_ok() {
                                plugins::set_declined(&state_dir, &value, removing);
                            }
                            let shown = plugins::shown(crate::locale::strings(&s.cfg.locale), &value, removing, &outcome);
                            say_log("plugin", &format!("{key} {value}: {outcome:?}"));
                            crate::journal::jlog("plugin", serde_json::json!({"step": if removing { "removed" } else { "installed" }, "plugin": value, "ok": outcome.is_ok(), "text": shown}));
                            let _ = crate::ui::offer_hint(speech::Hint { frame: None, duration: None, text: shown.clone(), buttons: Vec::new(), id: 0 }, false, &s.cfg.locale);
                            let rule = crate::rules::rule("plugin", crate::rules::HAND);
                            if outcome.is_ok() && rule.to_model == crate::rules::ToModel::NextUser {
                                let target = s.queue_target();
                                s.applied_locally(target, format!("plugin {value}"), if removing { "removed" } else { "installed" }.into());
                            } else if rule.sends(outcome.is_ok()) {
                                s.note(format!("[Plugin {value}, {}: the person sees «{shown}». Say nothing more unless asked.]", if removing { "remove" } else { "install" }));
                            }
                        }
                        "check" | "welcome" => {}
                        "screen_error" => s.screen_report(value),
                        "speech_chunking" if value == "first_then_rest" || value == "sentences" => {
                            speech::set_rest_whole(value == "first_then_rest");
                            config::set_key(&s.config_file, "speech_chunking", serde_json::Value::String(value.clone()));
                            say_log("speech", &format!("speech_chunking = {value} chosen by the model, from the next answer"));
                        }
                        "speech_chunking" => s.settings_help(true),
                        "rate_percent" => match value.trim_start_matches('+').parse::<i32>() {
                            // a chat's own rate comes back with the chat: no sound of a change nobody made
                            Ok(p) if by == crate::rules::CHAT => s.rate_to(p),
                            Ok(p) => s.set_rate(p),
                            Err(_) => s.settings_help(true),
                        },
                        "volume_percent" => match value.trim_end_matches('%').parse::<u32>() {
                            Ok(p) => s.set_volume(p),
                            Err(_) => s.settings_help(true),
                        },
                        // the short sounds of the interface, percent of their recording
                        "sound_volume" => match value.trim_end_matches('%').parse::<u32>() {
                            Ok(p) => s.set_sound_volume(p),
                            Err(_) => s.settings_help(true),
                        },
                        "echo_cancel" | "speaker_check" if switch.is_some() => {
                            let net = if key == "echo_cancel" { &nets.echo } else { &nets.speaker };
                            net.store(on, Ordering::SeqCst);
                            config::set_key(&s.config_file, &key, serde_json::Value::Bool(on));
                            say_log("nets", &format!("{key} {} by the model", if on { "on" } else { "off" }));
                        }
                        "echo_cancel" | "speaker_check" => s.settings_help(true),
                        // the same switch as the row of «Обновления»
                        "silent_update" if switch.is_some() => {
                            if on != s.cfg.silent_update {
                                s.toggle_silent_update();
                            }
                        }
                        "silent_update" => s.settings_help(true),
                        // the book of complaints, at once: its switch and how often it writes (seconds)
                        "complaint_book" if switch.is_some() => {
                            s.cfg.complaint_book = on;
                            config::set_key(&s.config_file, "complaint_book", serde_json::Value::Bool(on));
                        }
                        "complaint_every_s" => match value.trim_end_matches('s').trim().parse::<f64>() {
                            Ok(secs) if (crate::menu::COMPLAINT_EVERY.0 as f64..=crate::menu::COMPLAINT_EVERY.1 as f64).contains(&secs) => {
                                s.cfg.complaint_every_s = secs;
                                s.book.every = Duration::from_secs_f64(secs);
                                config::set_key(&s.config_file, "complaint_every_s", serde_json::json!(secs));
                            }
                            _ => s.settings_help(true),
                        },
                        "complaint_book" => s.settings_help(true),
                        // the end of a phrase: the listener reads both at each tick
                        "smart_turn" if switch.is_some() => {
                            nets.smart_turn.store(on, Ordering::SeqCst);
                            s.cfg.smart_turn = on;
                            config::set_key(&s.config_file, "smart_turn", serde_json::Value::Bool(on));
                            say_log("turn", &format!("Smart Turn {}", if on { "on" } else { "off" }));
                        }
                        // within its range: settings::check above
                        "turn_wait_ms" => if let Ok(ms) = value.parse::<i32>() {
                            nets.turn_wait_ms.store(ms, Ordering::SeqCst);
                            s.cfg.turn_wait_ms = ms;
                            config::set_key(&s.config_file, "turn_wait_ms", ms.into());
                            say_log("turn", &format!("a phrase goes after {ms} ms of silence"));
                        },
                        // the cut-in by voice: the listener reads it at the start
                        "barge_in" if switch.is_some() => {
                            s.cfg.barge_in = on;
                            config::set_key(&s.config_file, "barge_in", serde_json::Value::Bool(on));
                        }
                        "barge_in" => s.settings_help(true),
                        // the tools of the chat (main_window::chat_tool_rows): Remote Control, permissions, the drawing model
                        "remote_control" if switch.is_some() => {
                            s.cfg.remote_control = on;
                            config::set_key(&s.config_file, "remote_control", serde_json::Value::Bool(on));
                        }
                        "permission_mode" if matches!(value.as_str(), "default" | "acceptEdits" | "bypassPermissions") => {
                            s.cfg.permission_mode = value.clone();
                            config::set_key(&s.config_file, "permission_mode", serde_json::Value::String(value.clone()));
                        }
                        "draw_model" => {
                            config::set_key(&s.config_file, "draw_model", serde_json::Value::String(value.clone()));
                        }
                        // Zoey reads every sentence, and where: the rows of «Голос» set both by their own commands
                        // (Command::Phonon, PhononCard), a chat brings each back by its key
                        "phonon" | "phonon_card" if switch.is_some() => {
                            if key == "phonon" { &english_on } else { &phonon_card }.store(on, Ordering::SeqCst);
                            config::set_key(&s.config_file, &key, serde_json::Value::Bool(on));
                            say_log("tts", &format!("{key} {}", if on { "on" } else { "off" }));
                        }
                        // the terms Whisper spells: with its next call
                        "glossary" => {
                            speech_glossary.lock().unwrap().clone_from(&value);
                            config::set_key(&s.config_file, "glossary", serde_json::Value::String(value.clone()));
                            say_log("stt", "the glossary changed, from the next phrase");
                        }
                        // heard from the next sentence of Zoey, not after the next start
                        "phonon_head_db" => match value.trim().trim_end_matches("dB").trim().parse::<i32>() {
                            Ok(db) if db <= 0 => {
                                phonon_head_db.store(db, Ordering::SeqCst);
                                config::set_key(&s.config_file, "phonon_head_db", db.into());
                                say_log("tts", &format!("phonon_head_db = {db} by the model, from the next sentence"));
                            }
                            _ => s.settings_help(true),
                        },
                        // a key outside the components: its value in the kind of its standard value, a group never whole
                        _ if config::has_key(&s.config_file, &key) => {
                            let standard = config::read(&s.config_file).unwrap_or_default();
                            match settings::value_for(&key, &value, &standard, &s.cfg.locale) {
                                Ok(v) => {
                                    let saved = config::set_key(&s.config_file, &key, v);
                                    if saved {
                                        say_log("config", &format!("{key} = {value} by the model, in force after the next start"));
                                    }
                                    // the card below shows it: the journal keeps the line, no second card of a result
                                    crate::journal::result("set", &serde_json::json!({"ok":saved,"detail":key}));
                                }
                                Err(why) => {
                                    say_log("settings", &format!("refused: {key} = {value}"));
                                    s.note(format!("[Setting rejected: {why}]"));
                                }
                            }
                        }
                        _ => s.settings_help(true),
                    }
                    *view.lock().unwrap() = menu_view(&mut s);
                    // the card says what changed, unless the change is already in front of the person (voice/actions.json)
                    if let Some(target) = deferred {
                        if let Some(applied) = settings::find(&key, &menu_view(&mut s)).and_then(|k| k.now) {
                            s.applied_locally(target, key.clone(), applied);
                        }
                    }
                    if crate::rules::rule("set", by).card {
                        ui::show_setting(&key, &asked, before.as_deref(), &menu_view(&mut s), show);
                    }
                }
                },
                Some(note) = drawn_rx.recv() => {
                    if session::interrupts(&note) { s.urgent(note).await } else { s.note(note) }
                },
                Some(done) = tool_rx.recv() => s.tool_done(done),
                Some(result) = later_rx.recv() => s.carry(result),
                _ = live_check.tick() => {
                    // the silent update in a quiet moment: this Daimo ends, the launcher starts the new version
                    let restart = s.update_ready.clone().zip(std::env::current_exe().ok()).and_then(|(tag, exe)| update::restart_into(&exe, &tag, env!("CARGO_PKG_VERSION"), std::process::id()));
                    if let Some(mut restart) = restart {
                        if s.silent_update_due() {
                            match restart.spawn() {
                                Ok(_) => {
                                    say_log("update", "silent: applied in a quiet moment, the new version starts");
                                    break;
                                }
                                Err(e) => say_log("update", &format!("the restart did not start: {e}")),
                            }
                        }
                    }
                    s.watch_live().await;
                    s.refresh_chats(); // the column of the main window moves on with the files of the providers
                    *view.lock().unwrap() = menu_view(&mut s); // the list of chats and the open one move on their own
                    if s.open() {
                        for text in mailbox::take(&mailbox_dir) {
                            say_log("mailbox", &text);
                            s.note(format!("[a message from the project thread, not my speech] {text}"));
                        }
                    }
                    *view.lock().unwrap() = menu_view(&mut s);
                    // the book of complaints, for everyone (2026-12-01), switched in «Отзыв» at once
                    if s.cfg.complaint_book {
                        s.complaints().await;
                    }
                }
                _ = tokio::signal::ctrl_c() => break,
                _ = tokio::time::sleep(Duration::from_millis(tick_ms)) => {}
            }
            if nets.stt_stuck.swap(false, Ordering::SeqCst) {
                s.speaker.say(&crate::locale::strings(&s.cfg.locale).t("say.stt_stuck"), vec![]);
            }
            // a new chat connects at the turn of the queue after it was made: the window shows it started at once
            let connecting = s.connecting();
            s.dispatch().await;
            if connecting {
                *view.lock().unwrap() = menu_view(&mut s);
            }
        }
        say_log("tray", "switched off");
        s.speaker.stop(false);
        s.talk.stop().await;
    });
    std::process::exit(0); // the threads of the keys, the icon and the microphone end with the process
}

/// The root config.json of tutor-mcp: the folders the tutor may read and open.
/// The build this one is not: with the debugging tools (target\debug-tools) or without them (target\release).
fn other_build() -> PathBuf {
    let core = config::voice_dir().unwrap_or_default().join("../core/target");
    if cfg!(feature = "debug") {
        core.join("release/tutor-core.exe")
    } else {
        core.join("debug-tools/release/tutor-core.exe")
    }
}

/// The other build is being built right now (the menu item shows it and waits).
/// Parakeet's folder under voice/: the recogniser of the core and its unit in the scheduler
const PARAKEET: &str = "models/parakeet-tdt-0.6b-v3-int8";

static BUILDING: AtomicBool = AtomicBool::new(false);
/// The other build has just been brought up to date: the restart that follows goes into it.
static BUILT: AtomicBool = AtomicBool::new(false);

/// Brings the other build up to date with cargo before every restart from the menu. True when it is built.
fn build_other(voice_dir: &Path) -> bool {
    let core = voice_dir.join("../core");
    // this is the debugging build: the other one is plain release; this is the plain one: the other has the tools
    let args: &[&str] = if cfg!(feature = "debug") {
        &["build", "--release"]
    } else {
        &["build", "--release", "--features", "debug", "--target-dir", "target/debug-tools"]
    };
    say_log("restart", &format!("building the other build: cargo {}", args.join(" ")));
    let status = spawn::command("cargo").args(args).current_dir(&core).status();
    match status {
        Ok(s) if s.success() && other_build().is_file() => {
            say_log("restart", "the other build is built");
            true
        }
        Ok(s) => {
            say_log("restart", &format!("cargo failed: {s}"));
            false
        }
        Err(e) => {
            say_log("restart", &format!("could not run cargo: {e}"));
            false
        }
    }
}

/// Starts the other build once this one has gone (both listen to F9 and the microphone; at most 10 s), as autostart.ps1 does.
fn restart_other(voice_dir: &Path) {
    let script = voice_dir.join("autostart.ps1");
    let flag = if cfg!(feature = "debug") { "" } else { " -DebugBuild" };
    let line = format!("$t = 0; while ((Get-Process tutor-core -EA 0) -and $t -lt 50) {{ Start-Sleep -Milliseconds 200; $t++ }}; & '{}' -NoDelay{flag}", script.display());
    let started = spawn::command("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-Command", &line])
        .current_dir(voice_dir)
        .spawn();
    match started {
        Ok(_) => say_log("restart", &format!("{} once this one has gone", other_build().display())),
        Err(e) => say_log("restart", &format!("could not start the other build: {e}")),
    }
}

fn root_config(voice_dir: &Path) -> serde_json::Value {
    std::fs::read_to_string(voice_dir.join("../config.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn list(v: &serde_json::Value, key: &str) -> Vec<String> {
    v[key].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// The formula recognizer's config (config.json formula_config), None when the config names none.
/// The safetensors beside an ONNX model (requant's onnx-weights), which candle runs, or the ONNX where there are none.
fn on_candle(onnx: PathBuf) -> PathBuf {
    config::first_there(onnx.with_extension("safetensors"), onnx)
}

/// Silero's speech detector: the shipped one, else the author's venv.
fn vad_model(voice_dir: &Path) -> PathBuf {
    let shipped = on_candle(voice_dir.join("models/silero_vad_v6.onnx"));
    config::first_there(shipped, voice_dir.join(".venv/Lib/site-packages/faster_whisper/assets/silero_vad_v6.onnx"))
}

fn formula_config(root: &serde_json::Value, voice_dir: &Path) -> Option<Result<formula::Config, String>> {
    let card = cfg!(feature = "cuda") && gpu::libraries_present(&cuda_late_libraries());
    Some(formula::Config::load(&voice_dir.join("..").join(root["formula_config"].as_str()?)).map(|c| c.on(card)))
}

/// The formula recognizer, a unit of the scheduler (preload.rs): preloaded onto the video card while a PDF is open in
/// Obsidian (resident.rs), switched off when it closes; a crop holds it while it is recognized.
fn formulas(root: &serde_json::Value, voice_dir: &Path, state_dir: &Path, preload: &Arc<preload::Preload>) -> Option<compose::Formulas> {
    let cfg = match formula_config(root, voice_dir)? {
        Ok(c) => c,
        Err(e) => {
            say_log("formula", &format!("off: {e}"));
            return None;
        }
    };
    let Some(unit) = preload.unit("formula") else {
        say_log("formula", "off: config.json preload.units has no formula");
        return None;
    };
    let every = Duration::from_millis(root["formula_poll_ms"].as_u64()?);
    let slot: Arc<std::sync::Mutex<Option<formula::Worker>>> = Arc::default();
    let (loaded, unloaded) = (slot.clone(), slot.clone());
    let owner = offload::owners::Owner::new(
        move || {
            say_log("formula", "pdf opened, loading onto the card");
            let worker = formula::Worker::spawn(cfg.clone());
            while !worker.is_ready() {
                if let Some(e) = worker.failure() {
                    return Err(e);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            *loaded.lock().unwrap() = Some(worker);
            Ok(())
        },
        move || drop(unloaded.lock().unwrap().take()),
    );
    if let Err(e) = preload.own("formula", owner) {
        say_log("formula", &format!("off: {e}"));
        return None;
    }
    let hints = std::sync::Mutex::new(preload.notifier());
    resident::Flag::new(resident::flag_path(state_dir)).watch(every, move |open| {
        let mut hints = hints.lock().unwrap();
        if open {
            hints.prefetch(unit);
        } else {
            hints.notify(offload::run::Event::Off { unit });
        }
    });
    let (preload, uses, crops) = (preload.clone(), std::sync::Mutex::new(preload.notifier()), std::sync::atomic::AtomicU64::new(0));
    Some(Arc::new(move |image| {
        // a PDF closed, or the recognizer still loading: no formula, as before
        if !preload.resident("formula") {
            return None;
        }
        let _held = uses.lock().ok()?.wait(unit, crops.fetch_add(1, Ordering::SeqCst)).ok()?;
        let guard = slot.lock().ok()?;
        match guard.as_ref()?.recognize(image) {
            Ok(r) => Some(r.latex),
            Err(e) => {
                say_log("formula", &e);
                None
            }
        }
    }))
}

fn composer(cfg: &config::Config, root: &serde_json::Value, voice_dir: &Path, state_dir: &Path, preload: &Arc<preload::Preload>) -> compose::Composer {
    let roots = list(root, "allowed_roots").into_iter().map(PathBuf::from).collect();
    let blocked = [list(root, "blocked_parts"), list(root, "blocked_names")].concat();
    let screen = compose::Screen::new(state_dir.join("active.json"), roots, blocked).with_extract_match(cfg.extract_match);
    let screen = match formulas(root, voice_dir, state_dir, preload) {
        Some(f) => screen
            .with_formulas(f)
            .with_prefetch(Duration::from_millis(root["formula_poll_ms"].as_u64().unwrap_or(500))),
        None => screen,
    };
    let mut c = compose::Composer::new(cfg.modes.clone(), cfg.prompt.clone(), cfg.compact_tokens(), screen);
    c.workspace = cfg.workspace.clone();
    c.words = cfg.prompt_words();
    c.screen.locale = cfg.locale.clone();
    c
}

async fn text_mode(talk: &mut talk::Talk, speaker: &Speaker, tick_ms: u64) {
    if let Err(e) = talk.start().await {
        eprintln!("{e}");
        return;
    }
    let _ = talk.warm_up().await;
    talk.wait_idle().await;
    say_log("ready", "type a message, an empty line or Ctrl+Z to quit");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    while let Some(line) = rx.recv().await {
        let line = line.trim().trim_start_matches('\u{feff}').to_string();
        if line.is_empty() {
            break;
        }
        talk.cancel().await;
        speaker.stop(true);
        say_log("you", &line);
        if let Err(e) = talk.send(&line, false).await {
            say_log("error", &e);
            continue;
        }
        talk.wait_idle().await;
        while speaker.is_speaking() {
            tokio::time::sleep(Duration::from_millis(tick_ms)).await;
        }
    }
    talk.stop().await;
}

/// The keys of config.json: "record": "f9" or ["f9", "f6"], and so on.
fn keys(config_file: &Path) -> Vec<(String, ui::Command)> {
    let cfg: serde_json::Value = config::read(config_file).unwrap_or_default();
    let k = &cfg["keys"];
    let names = |action: &str, default: &str| -> Vec<String> {
        match &k[action] {
            serde_json::Value::String(s) => vec![s.clone()],
            serde_json::Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
            _ => vec![default.to_string()],
        }
    };
    use ui::Command::*;
    let table = [("record", "f9", Toggle), ("mic", "f6", Mic), ("stop", "f10", Stop), ("slower", "f7", Slower)];
    table
        .into_iter()
        .chain([("faster", "f8", Faster), ("cut_in", "lctrl", CutIn)])
        .flat_map(|(a, d, c)| names(a, d).into_iter().map(move |n| (n, c.clone())))
        .collect()
}

fn load_levels(state: &Path, kept: usize) -> Vec<f64> {
    let levels: Vec<f64> = std::fs::read_to_string(state.join("voice-levels.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    levels[levels.len().saturating_sub(kept)..].to_vec()
}

/// Claude Code: on the PATH, or where its own installer puts it (%USERPROFILE%\.local\bin), which a PATH read before
/// an install does not show.
pub(crate) fn find_claude() -> Option<PathBuf> {
    which("claude").or_else(|| {
        let home = PathBuf::from(std::env::var_os("USERPROFILE")?);
        Some(home.join(".local").join("bin").join("claude.exe")).filter(|p| p.is_file())
    })
}

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for ext in ["exe", "cmd", "bat", ""] {
            let p = if ext.is_empty() { dir.join(name) } else { dir.join(format!("{name}.{ext}")) };
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_other_build_is_the_one_this_is_not() {
        let p = super::other_build();
        let want = if cfg!(feature = "debug") {
            "target/release/tutor-core.exe"
        } else {
            "target/debug-tools/release/tutor-core.exe"
        };
        assert!(p.to_string_lossy().replace('\\', "/").ends_with(want), "{}", p.display());
    }
}


/// A window of PowerShell where the person signs in to an assistant or out of it, by the programs' own commands
/// (`claude auth login|logout`, `codex login|logout`). The tutor never signs in or sees the account: it runs the
/// program the person signed in to.
/// The line the PowerShell window of a sign-in runs: the program by its full path, since one installed while Daimo
/// runs is on a PATH only programs started later see («claude is not recognized», Windows Sandbox 2026-11-24).
fn sign_in_line(brain: &str, exe: Option<&std::path::Path>, what: &str) -> Option<String> {
    let exe = exe?.display().to_string().replace('\'', "''");
    Some(match brain {
        "codex" => format!("& '{exe}' {what}"),
        _ => format!("& '{exe}' auth {what}"),
    })
}

#[cfg(test)]
mod sign_in_tests {
    #[test]
    fn the_sign_in_runs_the_program_by_its_full_path() {
        let exe = std::path::Path::new(r"C:\Users\u\.local\bin\claude.exe");
        assert_eq!(super::sign_in_line("claude", Some(exe), "login").unwrap(), r"& 'C:\Users\u\.local\bin\claude.exe' auth login");
        assert_eq!(super::sign_in_line("codex", Some(std::path::Path::new("C:/c/codex.exe")), "logout").unwrap(), "& 'C:/c/codex.exe' logout");
        assert_eq!(super::sign_in_line("claude", None, "login"), None);
    }
}

fn sign_in(brain: &str, codex: Option<&std::path::Path>, what: &str) {
    let claude = find_claude();
    let exe = if brain == "codex" { codex } else { claude.as_deref() };
    let Some(line) = sign_in_line(brain, exe, what) else { return say_log("menu", &format!("{brain} is not found")) };
    let r = spawn::command("cmd").args(["/C", "start", "", "powershell", "-NoExit", "-Command", &line]).spawn();
    if let Err(e) = r {
        say_log("menu", &format!("sign in to {brain}: {e}"));
    }
}

/// The log in Notepad: the file the tutor writes when it has no output (log.rs), else the author's voice/core.log.
fn show_log(voice_dir: &std::path::Path) {
    let own = config::state_dir().join("core.log");
    let file = if own.is_file() { own } else { voice_dir.join("core.log") };
    if let Err(e) = spawn::command("notepad").arg(&file).spawn() {
        say_log("menu", &format!("the log {}: {e}", file.display()));
    }
}

/// «Оставить отзыв перед выходом?»: yes keeps the tutor and starts the interview, no quits.
/// Where Daimo's tools work for Claude and Codex: the folder of notes chosen at install, else the folder Claude Code
/// runs in.
fn daimo_workspace(cfg: &config::Config) -> PathBuf {
    let chosen = PathBuf::from(&cfg.workspace);
    if chosen.is_dir() { chosen } else { config::claude_cwd() }
}

fn ask_feedback_before_quit(locale: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONQUESTION, MB_TOPMOST, MB_YESNO};
    let s = crate::locale::strings(locale);
    let wide = |t: &str| t.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (wide(&s.t("quit.feedback")), wide("Daimo"));
    // SAFETY: two null-ended UTF-16 strings that live through the call
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_YESNO | MB_ICONQUESTION | MB_TOPMOST) == IDYES }
}

/// The CUDA libraries this build links late (build.rs, /DELAYLOAD): each must load before Zoey goes to the card.
/// The voice `id` reads from now on: a server's (config.json models.mouth, engine wyoming), Microsoft's ("microsoft")
/// or a Silero speaker. Kept in config.json tts.
fn choose_voice(id: &str, models: &local_models::Models, server: &std::sync::Mutex<Option<voice::local::ServerVoice>>, local: &Arc<LocalSynth>, config_file: &Path) {
    config::set_key(config_file, "tts", serde_json::Value::String(id.into()));
    let on_server = models.server_voice(id);
    local.set_voice(if on_server.is_some() || id == "microsoft" { "" } else { id });
    *server.lock().unwrap() = on_server;
}

/// Another model of «Глаз», kept for the next start.
fn choose_eye(model: local_models::LocalModel, config_file: &Path, who: &str) {
    let id = model.id.clone();
    match eye::choose(model) {
        Ok(()) => {
            config::set_key(config_file, "eye", serde_json::Value::String(id.clone()));
            say_log("eye", &format!("{id} chosen {who}"));
        }
        Err(e) => say_log("eye", &e),
    }
}

/// The row of config.json models.ear that recognises now; none for Whisper on the processor (whisper_device "cpu"),
/// which has no row of its own.
fn chosen_row(nets: &listen::Nets) -> String {
    if nets.ear.whisper() && nets.whisper_cpu.load(Ordering::SeqCst) { String::new() } else { nets.ear.get().id }
}

pub(crate) fn cuda_late_libraries() -> Vec<&'static str> {
    env!("CUDA_LATE_LIBRARIES").split(';').filter(|n| !n.is_empty()).collect()
}
