//! Whisper on the video card: whisper.cpp (CUDA, flash attention) as `whisper-server.exe`, spoken to over HTTP on
//! localhost. The phrase goes from memory as a wav (nothing touches the disk), the answer is JSON.
//! Every setting comes from config.json: whisper_server (the exe), whisper_model (the ggml file), whisper_port,
//! whisper_device ("cpu" turns the card off), whisper_beam_size, language, glossary (the prompt that spells my
//! terms), whisper_process_priority and whisper_gpu_priority (speech first: the server's process and its work on the
//! card in a high class, "off" leaves Windows' own). A missing key is an error, there are no defaults in code.

use std::io::Read;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

/// The file of whisper.cpp's CUDA backend (built with GGML_CUDA) beside the server: it holds every kernel of the
/// card, PTX for the architectures without SASS (the shipped build: SASS for sm_86 and sm_89 only).
pub const CUDA_KERNELS: &str = "ggml-cuda.dll";

/// Silence of `secs` at 16 kHz: the warm-up clip sent before the first phrase after a start.
pub fn silence(secs: f64) -> Vec<f32> {
    vec![0.0; (secs.max(0.0) * 16_000.0).round() as usize]
}

#[derive(Clone)]
pub struct WhisperCfg {
    pub server: PathBuf,
    pub model: PathBuf,
    pub port: u16,
    pub device: String,
    /// what every call asks for, "auto" or a code of Whisper (language): chosen in the settings while the server runs
    pub language: Arc<Mutex<String>>,
    pub beam: u64,
    /// the encoder window in 20 ms steps (whisper_audio_ctx); 0 leaves the whole thirty seconds
    pub audio_ctx: u64,
    /// the terms every call spells for Whisper (glossary): a chat's own, so they change while the server runs
    pub glossary: Arc<Mutex<String>>,
    pub load_timeout: Duration,
    pub request_timeout: Duration,
    /// the silence sent as the first call after a start (whisper_warmup_s), s
    pub warmup_s: f64,
    /// where the CUDA driver keeps the kernels it compiles for this card (CUDA_CACHE_PATH); None: its own shared folder
    pub cuda_cache: Option<PathBuf>,
    /// the class of the server's process ("normal", "above_normal", "high") and of its work on the GPU ("normal",
    /// "above_normal", "high", "realtime"), "off" for Windows' own
    pub process_priority: String,
    pub gpu_priority: String,
}

impl WhisperCfg {
    /// From voice/config.json.
    pub fn from_config(voice: &Path, cfg: &Value) -> Result<Self, String> {
        let text = |k: &str| cfg[k].as_str().map(String::from).ok_or(format!("config.json: \"{k}\" is missing"));
        let num = |k: &str| cfg[k].as_u64().ok_or(format!("config.json: \"{k}\" is missing"));
        Ok(Self {
            server: voice.join(text("whisper_server")?),
            model: voice.join(text("whisper_model")?),
            port: u16::try_from(num("whisper_port")?).map_err(|_| "config.json: \"whisper_port\" is not a port")?,
            device: text("whisper_device")?,
            language: Arc::new(Mutex::new(text("language")?)),
            beam: num("whisper_beam_size")?,
            audio_ctx: num("whisper_audio_ctx")?,
            glossary: Arc::new(Mutex::new(cfg["glossary"].as_str().unwrap_or_default().to_string())),
            load_timeout: Duration::from_secs(num("whisper_load_timeout_s")?),
            request_timeout: Duration::from_secs(num("whisper_request_timeout_s")?),
            warmup_s: cfg["whisper_warmup_s"].as_f64().ok_or("config.json: \"whisper_warmup_s\" is missing")?,
            cuda_cache: None,
            process_priority: text("whisper_process_priority")?,
            gpu_priority: text("whisper_gpu_priority")?,
        })
    }
}

/// The phrase as a wav of 16-bit mono 16 kHz, built in memory. Full scale is clipped, not wrapped.
pub fn wav_bytes(audio: &[f32]) -> Vec<u8> {
    const RATE: u32 = 16_000;
    let data = 2 * audio.len() as u32;
    let mut w = Vec::with_capacity(44 + data as usize);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes()); // PCM
    w.extend_from_slice(&1u16.to_le_bytes()); // mono
    w.extend_from_slice(&RATE.to_le_bytes());
    w.extend_from_slice(&(RATE * 2).to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data.to_le_bytes());
    for x in audio {
        w.extend_from_slice(&((x * 32768.0).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes());
    }
    w
}

/// A multipart/form-data body: the text fields, then the wav as `file`.
pub fn multipart(boundary: &str, fields: &[(&str, &str)], wav: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(wav.len() + 512);
    for (name, value) in fields {
        b.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes(),
        );
    }
    b.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"phrase.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
        )
        .as_bytes(),
    );
    b.extend_from_slice(wav);
    b.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    b
}

/// The text of one answer, or the server's own error.
pub fn parse_reply(body: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(body).map_err(|e| format!("whisper server: not json ({e}): {body:?}"))?;
    if let Some(e) = v["error"].as_str() {
        return Err(format!("whisper server: {e}"));
    }
    v["text"].as_str().map(|t| t.trim().to_string()).ok_or_else(|| format!("whisper server: no text in {body:?}"))
}

/// What was done to put speech first: the class of the process and of its GPU work, each Ok or the reason it was not.
#[derive(Debug, Clone, PartialEq)]
pub struct Raised {
    pub process: Result<(), String>,
    pub gpu: Result<(), String>,
}

/// The priority class of a process by its name in the config.
#[cfg(windows)]
pub fn process_class(name: &str) -> Option<u32> {
    use windows_sys::Win32::System::Threading::{ABOVE_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS};
    match name {
        "normal" => Some(NORMAL_PRIORITY_CLASS),
        "above_normal" => Some(ABOVE_NORMAL_PRIORITY_CLASS),
        "high" => Some(HIGH_PRIORITY_CLASS),
        _ => None,
    }
}

/// D3DKMT_SCHEDULINGPRIORITYCLASS by its name in the config: the class Windows schedules the GPU work of a process in.
pub fn gpu_class(name: &str) -> Option<i32> {
    match name {
        "normal" => Some(2),
        "above_normal" => Some(3),
        "high" => Some(4),
        "realtime" => Some(5),
        _ => None,
    }
}

/// The server first on the processor and on the card, as the config asks. The GPU class goes through
/// D3DKMTSetProcessSchedulingPriorityClass of gdi32, looked up at run time: where it is missing, that is said.
#[cfg(windows)]
pub fn raise(child: &Child, process: &str, gpu: &str) -> Raised {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows_sys::Win32::System::Threading::SetPriorityClass;
    let handle = child.as_raw_handle();
    let process = match (process, process_class(process)) {
        ("off", _) => Err("off in config".to_string()),
        (_, None) => Err(format!("unknown process priority {process:?}")),
        (_, Some(class)) => match unsafe { SetPriorityClass(handle, class) } {
            0 => Err(format!("SetPriorityClass: {}", std::io::Error::last_os_error())),
            _ => Ok(()),
        },
    };
    let gpu = match (gpu, gpu_class(gpu)) {
        ("off", _) => Err("off in config".to_string()),
        (_, None) => Err(format!("unknown gpu priority {gpu:?}")),
        (_, Some(class)) => {
            let name: Vec<u16> = "gdi32.dll".encode_utf16().chain(std::iter::once(0)).collect();
            let lib = unsafe { LoadLibraryW(name.as_ptr()) };
            let set = (!lib.is_null()).then(|| unsafe { GetProcAddress(lib, c"D3DKMTSetProcessSchedulingPriorityClass".as_ptr().cast()) }).flatten();
            match set {
                None => Err("D3DKMTSetProcessSchedulingPriorityClass is not available".to_string()),
                Some(f) => {
                    // SAFETY: the documented signature, NTSTATUS (HANDLE, D3DKMT_SCHEDULINGPRIORITYCLASS)
                    let f: unsafe extern "system" fn(*mut std::ffi::c_void, i32) -> i32 = unsafe { std::mem::transmute(f) };
                    match unsafe { f(handle, class) } {
                        0 => Ok(()),
                        status => Err(format!("D3DKMTSetProcessSchedulingPriorityClass: status {:#010x}", status as u32)),
                    }
                }
            }
        }
    };
    Raised { process, gpu }
}

#[cfg(not(windows))]
pub fn raise(_child: &Child, _process: &str, _gpu: &str) -> Raised {
    Raised { process: Err("not available".into()), gpu: Err("not available".into()) }
}

pub struct Whisper {
    child: Child,
    /// what was done to put the server first (journal: stt_device)
    pub raised: Raised,
    #[cfg(windows)]
    _job: std::os::windows::io::OwnedHandle,
    agent: ureq::Agent,
    url: String,
    /// the fields of a call are made of it at each call
    cfg: WhisperCfg,
    /// whisper_load_timeout_s: the warm-up and the calls of a warming server are a part of the start
    pub load_timeout: Duration,
}

/// The command of the server with every argument of the config, not started yet.
fn command(cfg: &WhisperCfg) -> Command {
    let mut cmd = spawn::command(&cfg.server);
    cmd.current_dir(cfg.server.parent().unwrap_or(Path::new(".")))
        .arg("-m")
        .arg(&cfg.model)
        .args(["--host", "127.0.0.1", "--port", &cfg.port.to_string()])
        .args(["-bs", &cfg.beam.to_string(), "-nt"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if cfg.device == "cpu" {
        cmd.arg("-ng");
    }
    if cfg.audio_ctx > 0 {
        cmd.args(["-ac", &cfg.audio_ctx.to_string()]);
    }
    // the kernels compiled for this card stay in the folder of Whisper's row, measured and deleted with it, in a
    // cache as large as the DLL that holds them (the driver's own size may be smaller, then the next start compiles
    // again what was evicted)
    if let Some(cache) = &cfg.cuda_cache {
        let kernels = cfg.server.parent().map(|dir| dir.join(CUDA_KERNELS)).into_iter().collect::<Vec<_>>();
        spawn::jit_cache(&mut cmd, cache, &kernels);
    }
    cmd
}

/// The fields of every call. The glossary is one of them and not an argument of the server: its command line is read
/// in the code page of Windows, where Cyrillic turns into question marks.
fn fields(cfg: &WhisperCfg) -> Vec<(String, String)> {
    let mut fields = vec![
        ("response_format".into(), "json".into()),
        ("temperature".into(), "0.0".into()),
        ("language".into(), cfg.language.lock().unwrap().clone()),
    ];
    let glossary = cfg.glossary.lock().unwrap().clone();
    if !glossary.is_empty() {
        fields.push(("prompt".into(), glossary));
    }
    fields
}

impl Whisper {
    /// Starts the server and waits until its port answers, that is, until the model is on the card.
    pub fn spawn(cfg: &WhisperCfg) -> Result<Self, String> {
        let mut cmd = command(cfg);
        let spawn_error = |e| format!("whisper server: {}: {e}", cfg.server.display());
        #[cfg(windows)]
        let (mut child, job) = spawn_in_job(&mut cmd).map_err(spawn_error)?;
        #[cfg(not(windows))]
        let mut child = cmd.spawn().map_err(spawn_error)?;
        let addr = SocketAddr::from(([127, 0, 0, 1], cfg.port));
        let t0 = Instant::now();
        while TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_err() {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(format!("whisper server: ended while loading ({status})"));
            }
            if t0.elapsed() > cfg.load_timeout {
                let _ = child.kill();
                let _ = child.wait();
                return Err("whisper server: did not come up in time".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // raised once the model is on the card: before it opens the card Windows has no GPU work of it to class
        // (a process without it answers STATUS_INVALID_PARAMETER, 0xc000000d)
        let raised = raise(&child, &cfg.process_priority, &cfg.gpu_priority);
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(cfg.request_timeout))
            .http_status_as_error(false)
            .build()
            .into();
        Ok(Self {
            child,
            raised,
            #[cfg(windows)]
            _job: job,
            agent,
            url: format!("http://127.0.0.1:{}/inference", cfg.port),
            cfg: cfg.clone(),
            load_timeout: cfg.load_timeout,
        })
    }

    /// The first call after a start, on `secs` of silence: on a card without SASS of its own the driver compiles the
    /// kernels now (seconds of the processor), not at the person's first phrase. It may take the whole start's time.
    pub fn warm_up(&mut self, secs: f64) -> Result<(), String> {
        self.recognize_within(&silence(secs), Some(self.load_timeout)).map(|_| ())
    }

    /// The id of the server's process, for the watchdog of recognition.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn recognize(&mut self, audio: &[f32]) -> Result<String, String> {
        self.recognize_within(audio, None)
    }

    /// One call that may take `timeout` instead of whisper_request_timeout_s (None).
    pub fn recognize_within(&mut self, audio: &[f32], timeout: Option<Duration>) -> Result<String, String> {
        let boundary = "tutorcoreboundary7f3a";
        let fields = fields(&self.cfg);
        let fields: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let body = multipart(boundary, &fields, &wav_bytes(audio));
        let mut request = self.agent.post(&self.url);
        if let Some(t) = timeout {
            request = request.config().timeout_global(Some(t)).build();
        }
        let mut resp = request
            .header("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
            .send(&body[..])
            .map_err(|e| format!("whisper server: {e}"))?;
        let mut text = String::new();
        resp.body_mut().as_reader().read_to_string(&mut text).map_err(|e| format!("whisper server: {e}"))?;
        parse_reply(&text)
    }
}

#[cfg(windows)]
fn spawn_in_job(cmd: &mut Command) -> std::io::Result<(Child, std::os::windows::io::OwnedHandle)> {
    use std::io::Error;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr::null;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    // Windows closes this non-inheritable handle even when the tutor exits without running Drop.
    let handle = unsafe { CreateJobObjectW(null(), null()) };
    if handle.is_null() {
        return Err(Error::last_os_error());
    }
    let job = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let configured = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&limits) as u32,
        )
    };
    if configured == 0 {
        return Err(Error::last_os_error());
    }
    let mut child = cmd.spawn()?;
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } == 0 {
        let error = Error::last_os_error();
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    Ok((child, job))
}

impl Drop for Whisper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    use windows_sys::Win32::System::Threading::WaitForSingleObject;

    /// 2026-12-12: 101 of 373 pieces of an evening came back with «??????». The server reads its command line in the
    /// code page of Windows, so the Cyrillic terms of the glossary became question marks, and Whisper repeated them.
    /// The glossary goes with each call instead, in UTF-8.
    #[test]
    fn the_glossary_reaches_whisper_in_utf8_not_through_the_command_line() {
        let cfg = |glossary: &str| WhisperCfg::from_config(Path::new("voice"), &serde_json::json!({
            "whisper_server": "s.exe", "whisper_model": "m.bin", "whisper_port": 1, "whisper_device": "auto",
            "language": "ru", "whisper_beam_size": 1, "whisper_audio_ctx": 0, "whisper_load_timeout_s": 1,
            "whisper_request_timeout_s": 1, "whisper_process_priority": "high", "whisper_gpu_priority": "high", "whisper_warmup_s": 1.0,
            "glossary": glossary,
        })).unwrap();
        let with = cfg("RoPE, тьютор");
        assert!(command(&with).get_args().all(|a| a != "--prompt" && a.to_string_lossy().is_ascii()), "{:?}", command(&with));
        assert!(fields(&with).contains(&("prompt".into(), "RoPE, тьютор".into())), "{:?}", fields(&with));
        assert!(!fields(&cfg("")).iter().any(|(k, _)| k == "prompt"), "no glossary, no field");
        // 2026-12-14: the glossary is a chat's own, so it changes while the server runs: the next call takes it
        *with.glossary.lock().unwrap() = "Wan, DiT".into();
        assert!(fields(&with).contains(&("prompt".into(), "Wan, DiT".into())), "{:?}", fields(&with));
    }

    /// The language is chosen in the settings while Daimo runs: the next call takes it, the server is not started again.
    #[test]
    fn a_language_chosen_now_goes_with_the_next_call() {
        let cfg = WhisperCfg::from_config(Path::new("voice"), &serde_json::json!({
            "whisper_server": "s.exe", "whisper_model": "m.bin", "whisper_port": 1, "whisper_device": "auto",
            "language": "auto", "whisper_beam_size": 1, "whisper_audio_ctx": 0, "whisper_load_timeout_s": 1,
            "whisper_request_timeout_s": 1, "whisper_process_priority": "high", "whisper_gpu_priority": "high", "whisper_warmup_s": 1.0,
        })).unwrap();
        let running = cfg.clone();
        assert!(fields(&running).contains(&("language".into(), "auto".into())));
        *cfg.language.lock().unwrap() = "en".into();
        assert!(fields(&running).contains(&("language".into(), "en".into())));
    }

    #[test]
    fn whisper_keeps_what_the_card_compiles_in_a_folder_of_its_own() {
        let cfg = WhisperCfg::from_config(Path::new("voice"), &serde_json::json!({
            "whisper_server": "s.exe", "whisper_model": "m.bin", "whisper_port": 1, "whisper_device": "auto",
            "language": "ru", "whisper_beam_size": 1, "whisper_audio_ctx": 0, "whisper_load_timeout_s": 1,
            "whisper_request_timeout_s": 1, "whisper_process_priority": "high", "whisper_gpu_priority": "high", "whisper_warmup_s": 1.0,
        })).unwrap();
        assert_eq!((cfg.process_priority.as_str(), cfg.gpu_priority.as_str()), ("high", "high"));
        assert!(!command(&cfg).get_envs().any(|(key, _)| key == "CUDA_CACHE_PATH"), "not set: the driver's own");
        let cache = std::env::temp_dir().join(format!("whisper-row-{}", std::process::id())).join("cuda-cache/whisper");
        let cfg = WhisperCfg { cuda_cache: Some(cache.clone()), ..cfg };
        let envs: Vec<_> = command(&cfg).get_envs().map(|(k, v)| (k.to_owned(), v.map(|v| v.to_owned()))).collect();
        assert!(envs.contains(&("CUDA_CACHE_PATH".into(), Some(cache.clone().into_os_string()))),
            "the cache of its row is the cache it uses: deleting it takes no other program's kernels");
        assert!(cache.is_dir(), "made before the start: the driver does not make its parents");
        let _ = std::fs::remove_dir_all(cache.parent().and_then(Path::parent).unwrap());
    }

    /// A card without SASS in ggml-cuda.dll (sm_75 of an RTX 2060) compiles the PTX at its first calls. The cache is
    /// as large as the DLL that holds the kernels, so that all of them stay for the next start.
    #[test]
    fn the_jit_cache_holds_every_kernel_of_the_cuda_dll() {
        let dir = std::env::temp_dir().join(format!("whisper-jit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(CUDA_KERNELS), [0u8; 4321]).unwrap();
        let cfg = WhisperCfg::from_config(&dir, &serde_json::json!({
            "whisper_server": "whisper-server.exe", "whisper_model": "m.bin", "whisper_port": 1, "whisper_device": "auto",
            "language": "ru", "whisper_beam_size": 1, "whisper_audio_ctx": 0, "whisper_load_timeout_s": 30,
            "whisper_request_timeout_s": 10, "whisper_process_priority": "high", "whisper_gpu_priority": "high", "whisper_warmup_s": 1.0,
        })).unwrap();
        let cfg = WhisperCfg { cuda_cache: Some(dir.join("cache")), ..cfg };
        let envs: Vec<_> = command(&cfg).get_envs().map(|(k, v)| (k.to_owned(), v.map(|v| v.to_owned()))).collect();
        assert!(envs.contains(&("CUDA_CACHE_MAXSIZE".into(), Some("4321".into()))), "{envs:?}");
        assert_eq!(silence(1.5).len(), 24_000, "the warm-up clip: silence at 16 kHz");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn closing_the_job_handle_stops_whisper_without_its_rust_destructor() {
        let mut command = spawn::command("ping.exe");
        command.args(["-t", "127.0.0.1"]).stdout(Stdio::null()).stderr(Stdio::null());
        let (mut child, job) = spawn_in_job(&mut command).unwrap();
        assert!(child.try_wait().unwrap().is_none());
        drop(job);
        assert_eq!(unsafe { WaitForSingleObject(child.as_raw_handle(), 5_000) }, WAIT_OBJECT_0);
        let _ = child.wait().unwrap();
    }

    /// Speech first on the card: the server's process runs at a high priority, and Windows schedules its work on the
    /// GPU in a high class where the API exists (D3DKMTSetProcessSchedulingPriorityClass of gdi32); what was done and
    /// what was not is said in words for the journal.
    #[test]
    fn the_server_is_raised_first_on_the_processor_and_on_the_card() {
        use windows_sys::Win32::System::Threading::{GetPriorityClass, HIGH_PRIORITY_CLASS};
        assert_eq!(process_class("high"), Some(HIGH_PRIORITY_CLASS));
        assert_eq!((gpu_class("normal"), gpu_class("high"), gpu_class("realtime")), (Some(2), Some(4), Some(5)));
        assert_eq!((process_class("loud"), gpu_class("loud")), (None, None));
        let mut command = spawn::command("ping.exe");
        command.args(["-t", "127.0.0.1"]).stdout(Stdio::null()).stderr(Stdio::null());
        let (mut child, job) = spawn_in_job(&mut command).unwrap();
        let raised = raise(&child, "high", "high");
        eprintln!("raised on ping.exe: {raised:?}");
        assert_eq!(raised.process, Ok(()), "{raised:?}");
        assert_eq!(unsafe { GetPriorityClass(child.as_raw_handle()) }, HIGH_PRIORITY_CLASS);
        if let Err(why) = &raised.gpu {
            assert!(why.contains("status") || why.contains("not available"), "the reason is named: {why}");
        }
        let none = raise(&child, "normal", "off");
        assert_eq!(none.gpu, Err("off in config".into()));
        drop(job);
        let _ = child.wait();
    }
}
