//! Where recognition runs, as facts for the journal of the testers: the card by its name (NVML of the NVIDIA driver,
//! nvml.dll, looked up at run time), its free memory at the call, and the other processes that compute on it, with
//! whether one of them is a known owner of the card (config.json gpu_owners, Live by default).
use serde_json::{json, Value};

/// The other processes on the card that config.json gpu_owners names (by the name of their file, any case).
pub fn held_by(processes: &[String], owners: &[String]) -> Vec<String> {
    processes
        .iter()
        .filter(|p| {
            let file = p.rsplit(['/', '\\']).next().unwrap_or(p);
            owners.iter().any(|o| o.eq_ignore_ascii_case(file))
        })
        .cloned()
        .collect()
}

/// The fields of a recognition in the journal: the device, the milliseconds of the call, and on the card its free
/// memory and the processes that held it besides Daimo's.
pub fn recognition_fields(device: &str, compute_ms: f64, card: Option<&Look>, owners: &[String]) -> Value {
    let mut fields = json!({"device": device, "compute_ms": (compute_ms * 10.0).round() / 10.0});
    if let Some(look) = card {
        let held = held_by(&look.others, owners);
        fields["free_vram_mb"] = json!(look.free_mb);
        fields["gpu_others"] = json!(look.others.len());
        fields["gpu_held"] = json!(!held.is_empty());
        fields["gpu_held_by"] = json!(held);
    }
    fields
}

/// What the card says at one moment.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Look {
    pub name: String,
    pub free_mb: Option<u64>,
    pub used_mb: Option<u64>,
    /// the share of the last moment the card computed, percent
    pub util_percent: Option<u32>,
    /// the files of the processes computing on it, Daimo's own (`own` of [`Card::look`]) left out
    pub others: Vec<String>,
}

/// The first NVIDIA card through NVML. None without the driver's nvml.dll or without a card.
pub struct Card {
    device: *mut std::ffi::c_void,
    name_of: unsafe extern "C" fn(*mut std::ffi::c_void, *mut u8, u32) -> i32,
    memory_of: unsafe extern "C" fn(*mut std::ffi::c_void, *mut [u64; 3]) -> i32,
    processes_of: Option<unsafe extern "C" fn(*mut std::ffi::c_void, *mut u32, *mut [u32; 6]) -> i32>,
    util_of: Option<unsafe extern "C" fn(*mut std::ffi::c_void, *mut [u32; 2]) -> i32>,
}

// SAFETY: NVML is thread safe; the handle of the device stays valid while the library is loaded (never unloaded)
unsafe impl Send for Card {}

impl Card {
    #[cfg(windows)]
    pub fn open() -> Option<Self> {
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        let name: Vec<u16> = "nvml.dll".encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: plain loader calls; each symbol is cast to its documented NVML signature
        unsafe {
            let lib = LoadLibraryW(name.as_ptr());
            if lib.is_null() {
                return None;
            }
            let sym = |n: &std::ffi::CStr| GetProcAddress(lib, n.as_ptr().cast());
            let init: unsafe extern "C" fn() -> i32 = std::mem::transmute(sym(c"nvmlInit_v2")?);
            let by_index: unsafe extern "C" fn(u32, *mut *mut std::ffi::c_void) -> i32 = std::mem::transmute(sym(c"nvmlDeviceGetHandleByIndex_v2")?);
            if init() != 0 {
                return None;
            }
            let mut device = std::ptr::null_mut();
            if by_index(0, &mut device) != 0 {
                return None;
            }
            Some(Self {
                device,
                name_of: std::mem::transmute(sym(c"nvmlDeviceGetName")?),
                memory_of: std::mem::transmute(sym(c"nvmlDeviceGetMemoryInfo")?),
                processes_of: sym(c"nvmlDeviceGetComputeRunningProcesses_v3").map(|f| std::mem::transmute(f)),
                util_of: sym(c"nvmlDeviceGetUtilizationRates").map(|f| std::mem::transmute(f)),
            })
        }
    }

    #[cfg(not(windows))]
    pub fn open() -> Option<Self> {
        None
    }

    pub fn name(&self) -> String {
        let mut buf = [0u8; 96];
        // SAFETY: the buffer and its length as NVML takes them
        if unsafe { (self.name_of)(self.device, buf.as_mut_ptr(), buf.len() as u32) } != 0 {
            return "NVIDIA".into();
        }
        String::from_utf8_lossy(&buf[..buf.iter().position(|&b| b == 0).unwrap_or(buf.len())]).into_owned()
    }

    /// Its free memory and the other processes on it now, the processes of `own` left out.
    pub fn look(&self, own: &[u32]) -> Look {
        let mut memory = [0u64; 3];
        // SAFETY: nvmlMemory_t is total, free and used, three u64
        let read = unsafe { (self.memory_of)(self.device, &mut memory) } == 0;
        let (free_mb, used_mb) = (read.then(|| memory[1] / (1024 * 1024)), read.then(|| memory[2] / (1024 * 1024)));
        let mut rates = [0u32; 2];
        // SAFETY: nvmlUtilization_t is the gpu and memory percents, two u32
        let util_percent = self.util_of.filter(|f| unsafe { f(self.device, &mut rates) } == 0).map(|_| rates[0]);
        let mut others = Vec::new();
        if let Some(list) = self.processes_of {
            // nvmlProcessInfo_t (v2/v3): pid u32, then u64 memory and two u32, 24 bytes
            let mut infos = [[0u32; 6]; 32];
            let mut count = infos.len() as u32;
            // SAFETY: room for `count` entries, NVML writes at most that many
            if unsafe { list(self.device, &mut count, infos.as_mut_ptr()) } == 0 {
                for info in infos.iter().take(count as usize) {
                    let pid = info[0];
                    if pid != 0 && !own.contains(&pid) {
                        others.push(process_file(pid).unwrap_or_else(|| format!("pid {pid}")));
                    }
                }
            }
        }
        Look { name: self.name(), free_mb, used_mb, util_percent, others }
    }
}

/// The numbers of the watchdog about a stuck call (hearing/watch.rs): the server alive and its processor time, the
/// card's free and used memory, its load, the other processes on it and whether a known owner is among them.
pub fn stuck_facts(server: Option<u32>, card: Option<&Look>, owners: &[String]) -> Value {
    let mut f = json!({});
    if let Some(pid) = server {
        let (alive, cpu_ms) = process_facts(pid);
        f["server_alive"] = json!(alive);
        f["server_cpu_ms"] = json!(cpu_ms);
    }
    if let Some(look) = card {
        f["free_vram_mb"] = json!(look.free_mb);
        f["used_vram_mb"] = json!(look.used_mb);
        f["gpu_util_percent"] = json!(look.util_percent);
        f["gpu_others"] = json!(look.others.len());
        f["gpu_held"] = json!(!held_by(&look.others, owners).is_empty());
    }
    f
}

/// The memory this process holds in RAM now (its working set), megabytes.
#[cfg(windows)]
pub fn own_ram_mb() -> Option<u64> {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: the counters are this process's own, the size is the struct's
    unsafe {
        let mut c: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        (K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) != 0).then(|| (c.WorkingSetSize >> 20) as u64)
    }
}

#[cfg(not(windows))]
pub fn own_ram_mb() -> Option<u64> {
    None
}

/// The memory the processes started by this one hold in RAM now, megabytes together: a model that runs as a
/// process of its own (whisper-server) is not in `own_ram_mb`.
#[cfg(windows)]
pub fn children_ram_mb() -> u64 {
    (children().iter().map(|(_, bytes)| bytes).sum::<usize>() >> 20) as u64
}

/// The processes started by this one, each with the bytes it holds in RAM now.
#[cfg(windows)]
fn children() -> Vec<(u32, usize)> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let me = std::process::id();
    let mut found = Vec::new();
    // SAFETY: the snapshot is read entry by entry into a struct of the size it states, each handle is closed again
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == INVALID_HANDLE_VALUE {
            return found;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok {
            if e.th32ParentProcessID == me {
                let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, e.th32ProcessID);
                if !h.is_null() {
                    let mut c: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
                    c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
                    if K32GetProcessMemoryInfo(h, &mut c, c.cb) != 0 {
                        found.push((e.th32ProcessID, c.WorkingSetSize));
                    }
                    CloseHandle(h);
                }
            }
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    found
}

#[cfg(not(windows))]
pub fn children_ram_mb() -> u64 {
    0
}

/// The memory beside a line of the scheduler's journal (kind "preload"): what this process and the processes it
/// started hold in RAM, the RAM free on the machine, and the card's free and used memory, megabytes.
pub fn memory_fields(card: Option<&Look>) -> Value {
    let mut f = serde_json::Map::new();
    if let Some(mb) = own_ram_mb() {
        f.insert("own_ram_mb".into(), mb.into());
    }
    f.insert("children_ram_mb".into(), children_ram_mb().into());
    if let Some((_, free)) = offload::budget::physical_ram() {
        f.insert("free_ram_mb".into(), ((free >> 20) as u64).into());
    }
    if let Some(look) = card {
        if let (Some(free), Some(used)) = (look.free_mb, look.used_mb) {
            f.insert("free_vram_mb".into(), free.into());
            f.insert("used_vram_mb".into(), used.into());
        }
    }
    Value::Object(f)
}

#[cfg(all(test, windows))]
mod memory_tests {
    /// The scheduler's journal lines carry the memory of the moment: this process in RAM and the RAM free.
    #[test]
    fn the_memory_of_the_moment_has_this_process_and_the_free_ram() {
        let f = super::memory_fields(None);
        assert!(f["own_ram_mb"].as_u64().unwrap() > 1 && f["free_ram_mb"].as_u64().unwrap() > 1, "{f}");
        assert!(f.get("free_vram_mb").is_none(), "no card was looked at");
        // a model that runs as a process of its own (whisper-server) is counted apart
        // (the sum of all children moves while other tests start and end theirs: this child is looked for by its id)
        assert!(f["children_ram_mb"].is_u64(), "{f}");
        let mut child = std::process::Command::new("cmd").args(["/c", "ping -n 4 127.0.0.1 >nul"]).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let counted = super::children().into_iter().find(|(id, _)| *id == child.id());
        let _ = child.kill();
        let _ = child.wait();
        assert!(counted.is_some_and(|(_, bytes)| bytes > 0), "the child is counted with its memory: {counted:?}");
        let look = super::Look { free_mb: Some(5000), used_mb: Some(3000), ..Default::default() };
        let f = super::memory_fields(Some(&look));
        assert_eq!((f["free_vram_mb"].as_u64(), f["used_vram_mb"].as_u64()), (Some(5000), Some(3000)));
    }
}

/// Whether a process still runs, and the processor time it used, ms.
#[cfg(windows)]
pub fn process_facts(pid: u32) -> (bool, Option<u64>) {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: a handle closed again, plain out-parameters
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return (false, None);
        }
        let mut code = 0u32;
        let alive = GetExitCodeProcess(h, &mut code) != 0 && code == STILL_ACTIVE as u32;
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut a, mut b, mut kernel, mut user) = (zero, zero, zero, zero);
        let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        let cpu = (GetProcessTimes(h, &mut a, &mut b, &mut kernel, &mut user) != 0).then(|| (ticks(kernel) + ticks(user)) / 10_000);
        CloseHandle(h);
        (alive, cpu)
    }
}

#[cfg(not(windows))]
pub fn process_facts(_pid: u32) -> (bool, Option<u64>) {
    (false, None)
}

/// The file of a process by its id, as far as Windows lets this user see it.
#[cfg(windows)]
fn process_file(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: a handle that is closed again, a buffer with its length
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(h);
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]).rsplit('\\').next().unwrap_or_default().to_string())
    }
}

#[cfg(not(windows))]
fn process_file(_pid: u32) -> Option<String> {
    None
}

/// Whether a model may take the card now: no process that owns the card (config.json gpu_owners) computes on it,
/// and its free memory is above the reserve left to the others (`reserve_fraction` of all of it, the share
/// preload.reserve_fraction.card leaves to the system, offload's budget).
pub fn card_free(look: &Look, owners: &[String], reserve_fraction: f64) -> bool {
    let (Some(free), Some(used)) = (look.free_mb, look.used_mb) else { return false };
    held_by(&look.others, owners).is_empty()
        && offload::budget::headroom((free + used) as usize, free as usize, reserve_fraction) > 0
}

/// The card's room for Daimo's models in its scheduler (preload), bytes: while an owner of the card runs, below zero by
/// what ours hold there (`ours`: all of it leaves at once) and zero when they hold nothing (nothing loads there); else
/// its free memory above the reserve; zero when the card's memory cannot be read.
pub fn card_headroom(look: &Look, owners: &[String], reserve_fraction: f64, ours: u64) -> isize {
    if !held_by(&look.others, owners).is_empty() {
        return -(ours as isize);
    }
    let (Some(free), Some(used)) = (look.free_mb, look.used_mb) else { return 0 };
    (offload::budget::headroom((free + used) as usize, free as usize, reserve_fraction) << 20) as isize
}

/// What the scheduler and the recogniser tell each other of the card.
#[derive(Default)]
pub struct CardShare {
    /// the bytes of Parakeet's blocks on it
    pub blocks: std::sync::atomic::AtomicU64,
    /// an owner of the card runs: no block goes there
    pub taken: std::sync::atomic::AtomicBool,
}

impl CardShare {
    /// The card's room (card_headroom) with the blocks and `others` bytes of our other models on it.
    pub fn room(&self, look: &Look, owners: &[String], reserve_fraction: f64, others: u64) -> isize {
        use std::sync::atomic::Ordering::SeqCst;
        self.taken.store(!held_by(&look.others, owners).is_empty(), SeqCst);
        card_headroom(look, owners, reserve_fraction, self.blocks.load(SeqCst) + others)
    }
}

/// Whether every library in `names` loads in this process: the CUDA libraries the program links late (build.rs,
/// /DELAYLOAD), which must be there before the first call into them, else that call ends the program.
#[cfg(windows)]
pub fn libraries_present(names: &[&str]) -> bool {
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
    names.iter().all(|n| {
        let wide: Vec<u16> = n.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: a plain loader call with a NUL-terminated name; a loaded library stays for the late links to use
        !unsafe { LoadLibraryW(wide.as_ptr()) }.is_null()
    })
}

#[cfg(not(windows))]
pub fn libraries_present(names: &[&str]) -> bool {
    names.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(free_mb: u64, used_mb: u64, others: &[&str]) -> Look {
        Look { name: "card".into(), free_mb: Some(free_mb), used_mb: Some(used_mb), util_percent: Some(0), others: others.iter().map(|s| s.to_string()).collect() }
    }

    /// The card is free for Zoey when no owner runs on it and its free memory is above the reserve.
    #[test]
    fn the_card_is_free_without_its_owner_and_with_memory_above_the_reserve() {
        let owners = vec!["live.exe".to_string(), "wan.exe".to_string()];
        assert!(card_free(&look(7000, 1000, &["C:/x/brave.exe"]), &owners, 0.125), "a browser on the card is no owner");
        assert!(!card_free(&look(7000, 1000, &["C:/lab/bin/WAN.EXE"]), &owners, 0.125), "the video holds the card");
        assert!(!card_free(&look(900, 7100, &[]), &owners, 0.125), "free memory under the reserve of 1/8");
        assert!(card_free(&look(1100, 6900, &[]), &owners, 0.125), "free memory above the reserve");
    }

    /// The card's room for Daimo's models in the scheduler (preload): while an owner of the card runs, a model of ours on
    /// it must leave (below zero) and nothing loads there (zero); else its free memory above the reserve; an unknown
    /// card has no room.
    #[test]
    fn the_cards_room_is_below_zero_while_its_owner_runs_and_a_model_of_ours_is_on_it() {
        let owners = vec!["wan.exe".to_string()];
        let video = look(7000, 1000, &["C:/lab/bin/wan.exe"]);
        assert_eq!(card_headroom(&video, &owners, 0.125, 24 << 20), -(24 << 20), "what ours hold leaves at once while the video runs");
        assert_eq!(card_headroom(&video, &owners, 0.125, 0), 0, "nothing of ours there: nothing loads and nothing leaves");
        assert_eq!(card_headroom(&look(1100, 6900, &[]), &owners, 0.125, 1), 100 << 20, "free 1100 MB less 1/8 of 8000 MB");
        assert_eq!(card_headroom(&look(900, 7100, &[]), &owners, 0.125, 0), 0, "under the reserve");
        let unknown = Look { name: "card".into(), free_mb: None, used_mb: None, util_percent: None, others: vec![] };
        assert_eq!(card_headroom(&unknown, &owners, 0.125, 0), 0);
    }

    /// Not knowing the card's memory is no reason to take it.
    #[test]
    fn a_card_whose_memory_cannot_be_read_is_not_free() {
        let unknown = Look { name: "card".into(), free_mb: None, used_mb: None, util_percent: None, others: vec![] };
        assert!(!card_free(&unknown, &[], 0.125));
    }

    #[test]
    fn libraries_present_says_whether_each_one_loads() {
        assert!(libraries_present(&["kernel32.dll"]));
        assert!(!libraries_present(&["kernel32.dll", "no-such-library-zoey.dll"]), "one missing is enough");
        assert!(libraries_present(&[]), "nothing to load");
    }

    /// A process that holds the card is one config.json gpu_owners names, by its file in any case.
    #[test]
    fn a_known_owner_on_the_card_is_named() {
        let owners = vec!["live.exe".to_string()];
        let on_card = vec!["Live.EXE".to_string(), "chrome.exe".to_string()];
        assert_eq!(held_by(&on_card, &owners), ["Live.EXE"]);
        assert!(held_by(&["chrome.exe".to_string()], &owners).is_empty());
    }

    /// Each recognition in the journal: the device and the milliseconds; on the card also its free memory and who
    /// else held it. The numbers survive the share «numbers».
    #[test]
    fn a_recognition_names_its_device_its_time_and_the_card() {
        let owners = vec!["live.exe".to_string()];
        let look = Look { name: "RTX".into(), free_mb: Some(4096), used_mb: Some(4000), util_percent: Some(90), others: vec!["live.exe".into()] };
        let f = recognition_fields("NVIDIA RTX", 123.44, Some(&look), &owners);
        assert_eq!((f["device"].as_str(), f["compute_ms"].as_f64(), f["free_vram_mb"].as_u64()), (Some("NVIDIA RTX"), Some(123.4), Some(4096)));
        assert_eq!((f["gpu_others"].as_u64(), f["gpu_held"].as_bool()), (Some(1), Some(true)));
        let cpu = recognition_fields("CPU", 900.0, None, &owners);
        assert!(cpu.get("free_vram_mb").is_none() && cpu["device"] == "CPU");
        let kept = crate::journal::kept(crate::journal::Share::Numbers, f).unwrap();
        assert!(kept["free_vram_mb"].is_u64() && kept["gpu_held"].is_boolean() && kept.get("device").is_none());
    }

    /// The card opens without the driver's help or not at all: never a crash. Not a model test, NVML only.
    #[test]
    fn the_card_is_looked_at_or_is_none() {
        if let Some(card) = Card::open() {
            let look = card.look(&[std::process::id()]);
            eprintln!("the card now: {look:?}");
            assert!(!look.name.is_empty());
        }
    }
}
