//! One path for every event of the journal and every metric (docs/code.md: one behaviour, one path).
//!
//! A producing thread only pushes a [`Record`] into its own wait-free single-producer single-consumer ring
//! ([`rtrb`]): no lock, no file, no allocation of the ring after its first use. One consumer thread drains every
//! ring each `flush_ms`, sorts the batch by time and hands it to its sinks (the journal file, the statistics). A
//! group switched off costs one atomic load at the call and nothing else. A full ring never blocks: the record is
//! counted as dropped.
//!
//! What is measured and what is switched is the config tree `metrics` ([`MetricsCfg`]), checked strictly: an
//! unknown key is an error, not a silent default.

pub mod cfg;
pub mod stats;

pub use cfg::{Core, Groups, MetricsCfg};
pub use stats::{Series, Stats};

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

/// What a record belongs to: the journal (always written, as `share` allows) or one group of metrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    /// the events of the talk: written whatever the metrics say
    Journal,
    /// the stages of a turn, from the end of my voice to the first sound
    Turn,
    /// the recogniser: compute, load, unload, a phrase stuck
    Hearing,
    /// holes in the sound of a sentence
    Sound,
    /// the tokens of memory in a turn
    Memory,
    /// the size of a handoff to another assistant
    Handoff,
    /// the likeness of each piece of voice to mine
    VoiceLikeness,
}

impl Group {
    pub const ALL: [Group; 7] =
        [Group::Journal, Group::Turn, Group::Hearing, Group::Sound, Group::Memory, Group::Handoff, Group::VoiceLikeness];

    fn bit(self) -> usize {
        1 << self as usize
    }
}

/// One event or one measurement. `t` is seconds since the Unix epoch, as the journal writes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub group: Group,
    pub kind: &'static str,
    pub t: f64,
    pub fields: Value,
}

/// The switches of the groups, read at every call without a lock.
#[derive(Debug, Default)]
pub struct Switches(AtomicUsize);

impl Switches {
    /// The switches of a config: the journal is always on; the metrics groups only while `metrics.on`.
    pub fn of(cfg: &MetricsCfg) -> Self {
        let s = Switches::default();
        s.apply(cfg);
        s
    }

    pub fn apply(&self, cfg: &MetricsCfg) {
        let g = &cfg.groups;
        let metrics = [(Group::Turn, g.turn), (Group::Hearing, g.hearing), (Group::Sound, g.sound), (Group::Memory, g.memory),
                       (Group::Handoff, g.handoff), (Group::VoiceLikeness, g.voice_likeness)];
        let bits = metrics.iter().filter(|(_, on)| *on && cfg.on).fold(Group::Journal.bit(), |b, (g, _)| b | g.bit());
        self.0.store(bits, Ordering::Relaxed);
    }

    pub fn on(&self, g: Group) -> bool {
        self.0.load(Ordering::Relaxed) & g.bit() != 0
    }
}

static NEXT_BUS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// this thread's producing end of the ring of each bus it has written to, by the bus's id
    static RINGS: RefCell<Vec<(usize, rtrb::Producer<Record>)>> = const { RefCell::new(Vec::new()) };
}

/// The rings of all producing threads and the switches. Shared by the producers and the one consumer.
pub struct Bus {
    id: usize,
    capacity: usize,
    pub switches: Switches,
    consumers: Mutex<Vec<rtrb::Consumer<Record>>>,
    dropped: AtomicU64,
    stopped: AtomicBool,
}

impl Bus {
    pub fn new(cfg: &MetricsCfg) -> Arc<Self> {
        Arc::new(Bus {
            id: NEXT_BUS.fetch_add(1, Ordering::Relaxed),
            capacity: cfg.queue,
            switches: Switches::of(cfg),
            consumers: Mutex::new(Vec::new()),
            dropped: AtomicU64::new(0),
            stopped: AtomicBool::new(false),
        })
    }

    /// Whether a record of this group would be kept: a caller with costly fields asks first.
    pub fn enabled(&self, g: Group) -> bool {
        self.switches.on(g)
    }

    /// Pushes a record into this thread's ring. False when its group is off or the ring is full (then counted).
    pub fn emit(&self, group: Group, kind: &'static str, t: f64, fields: Value) -> bool {
        if !self.switches.on(group) {
            return false;
        }
        let record = Record { group, kind, t, fields };
        RINGS.with(|rings| {
            let mut rings = rings.borrow_mut();
            // the rings of buses that are gone are let go here, on the thread that owns them
            rings.retain(|(_, p)| !p.is_abandoned());
            let i = match rings.iter().position(|(id, _)| *id == self.id) {
                Some(i) => i,
                None => {
                    // the one lock of a thread: its first record on this bus
                    let (p, c) = rtrb::RingBuffer::new(self.capacity);
                    self.consumers.lock().unwrap().push(c);
                    rings.push((self.id, p));
                    rings.len() - 1
                }
            };
            match rings[i].1.push(record) {
                Ok(()) => true,
                Err(_) => {
                    self.dropped.fetch_add(1, Ordering::Relaxed);
                    false
                }
            }
        })
    }

    /// Everything pushed so far by every thread, oldest first. The rings of threads that ended are dropped once empty.
    pub fn drain(&self) -> Vec<Record> {
        let mut out = Vec::new();
        let mut consumers = self.consumers.lock().unwrap();
        for c in consumers.iter_mut() {
            while let Ok(r) = c.pop() {
                out.push(r);
            }
        }
        consumers.retain(|c| !(c.is_abandoned() && c.is_empty()));
        drop(consumers);
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        out
    }

    /// Records lost to a full ring since the start.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

/// Where a drained batch goes: the journal file, the statistics, a test's list.
pub trait Sink: Send {
    fn take(&mut self, batch: &[Record]);
}

/// The consumer thread: every `flush_ms` it drains the bus into the sinks; [`Consumer::stop`] drains the rest.
pub struct Consumer {
    bus: Arc<Bus>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Consumer {
    /// Starts the consumer, on the core the config names and below the normal priority.
    pub fn spawn(bus: Arc<Bus>, cfg: &MetricsCfg, mut sinks: Vec<Box<dyn Sink>>) -> Self {
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
        let (index, period, b) = (core_index(cfg.core, cores), flush_period(cfg), bus.clone());
        let thread = std::thread::Builder::new()
            .name("bus".into())
            .spawn(move || {
                pin_current(index);
                loop {
                    std::thread::park_timeout(period);
                    // read before the drain: a record pushed before stop() is in this drain or the next
                    let stopping = b.stopped.load(Ordering::SeqCst);
                    let batch = b.drain();
                    if !batch.is_empty() {
                        sinks.iter_mut().for_each(|s| s.take(&batch));
                    }
                    if stopping {
                        break;
                    }
                }
            })
            .expect("the thread of the bus starts");
        Consumer { bus, thread: Some(thread) }
    }

    /// Drains what is left and ends the thread.
    pub fn stop(mut self) {
        self.bus.stopped.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

/// The core the consumer runs on, as an index, for a machine of `cores` logical processors. None: anywhere.
pub fn core_index(core: Core, cores: usize) -> Option<usize> {
    match core {
        Core::Any => None,
        Core::Last => (cores > 1).then(|| cores - 1),
        Core::Index(i) => (i < cores).then_some(i),
    }
}

/// Ties the calling thread to one logical processor and lowers its priority, so the metrics never take a hot thread's place.
fn pin_current(index: Option<usize>) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadAffinityMask, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        if let Some(i) = index.filter(|i| *i < usize::BITS as usize) {
            SetThreadAffinityMask(GetCurrentThread(), 1usize << i);
        }
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
    #[cfg(not(windows))]
    let _ = index;
}

fn flush_period(cfg: &MetricsCfg) -> Duration {
    Duration::from_millis(cfg.flush_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::mpsc;

    fn cfg(json: &str) -> MetricsCfg {
        MetricsCfg::parse(&serde_json::from_str(json).unwrap()).unwrap()
    }

    fn standard() -> MetricsCfg {
        cfg(r#"{"on": true, "core": "last", "queue": 8, "flush_ms": 5, "window": 16,
                "groups": {"turn": true, "hearing": true, "sound": false, "memory": false, "handoff": false, "voice_likeness": false}}"#)
    }

    #[test]
    fn records_of_several_threads_come_out_oldest_first() {
        let bus = Bus::new(&standard());
        let threads: Vec<_> = [3.0, 1.0, 2.0]
            .into_iter()
            .map(|t| {
                let bus = bus.clone();
                std::thread::spawn(move || assert!(bus.emit(Group::Turn, "stage", t, json!({"at": t}))))
            })
            .collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        let ts: Vec<f64> = bus.drain().iter().map(|r| r.t).collect();
        assert_eq!(ts, vec![1.0, 2.0, 3.0]);
        assert!(bus.drain().is_empty(), "a record comes out once");
    }

    #[test]
    fn a_group_switched_off_keeps_nothing_and_says_so() {
        let bus = Bus::new(&standard());
        assert!(!bus.enabled(Group::Sound));
        assert!(!bus.emit(Group::Sound, "gap", 1.0, json!({"s": 0.1})));
        assert!(bus.drain().is_empty());
    }

    #[test]
    fn metrics_off_leaves_the_journal_on() {
        let mut c = standard();
        c.on = false;
        let bus = Bus::new(&c);
        assert!(!bus.emit(Group::Turn, "stage", 1.0, json!({})), "every metrics group is off");
        assert!(bus.emit(Group::Journal, "heard", 2.0, json!({"text": "привет"})), "the journal is not a metric");
        assert_eq!(bus.drain().len(), 1);
    }

    #[test]
    fn a_switch_changed_at_run_time_holds_from_the_next_call() {
        let bus = Bus::new(&standard());
        let mut c = standard();
        c.groups.sound = true;
        bus.switches.apply(&c);
        assert!(bus.emit(Group::Sound, "gap", 1.0, json!({})));
        c.groups.turn = false;
        bus.switches.apply(&c);
        assert!(!bus.emit(Group::Turn, "stage", 2.0, json!({})));
    }

    #[test]
    fn a_full_ring_never_blocks_and_counts_what_it_lost() {
        let bus = Bus::new(&standard()); // queue 8
        let kept = (0..20).filter(|i| bus.emit(Group::Journal, "e", *i as f64, json!({}))).count();
        assert_eq!(kept, 8);
        assert_eq!(bus.dropped(), 12);
        assert_eq!(bus.drain().len(), 8);
        assert!(bus.emit(Group::Journal, "e", 99.0, json!({})), "drained, the ring takes records again");
    }

    #[test]
    fn the_records_of_a_thread_that_ended_are_not_lost() {
        let bus = Bus::new(&standard());
        let b = bus.clone();
        std::thread::spawn(move || b.emit(Group::Journal, "last words", 1.0, json!({}))).join().unwrap();
        assert_eq!(bus.drain().len(), 1);
        assert!(bus.drain().is_empty());
        assert_eq!(bus.consumers.lock().unwrap().len(), 0, "the ring of the ended thread is let go once empty");
    }

    #[test]
    fn two_buses_on_one_thread_keep_their_records_apart() {
        let (a, b) = (Bus::new(&standard()), Bus::new(&standard()));
        a.emit(Group::Journal, "a", 1.0, json!({}));
        b.emit(Group::Journal, "b", 2.0, json!({}));
        assert_eq!(a.drain().iter().map(|r| r.kind).collect::<Vec<_>>(), vec!["a"]);
        assert_eq!(b.drain().iter().map(|r| r.kind).collect::<Vec<_>>(), vec!["b"]);
    }

    struct Into(mpsc::Sender<Vec<Record>>);
    impl Sink for Into {
        fn take(&mut self, batch: &[Record]) {
            let _ = self.0.send(batch.to_vec());
        }
    }

    #[test]
    fn the_consumer_hands_batches_to_its_sinks_and_drains_the_rest_when_stopped() {
        let c = standard();
        let bus = Bus::new(&c);
        let (tx, rx) = mpsc::channel();
        let consumer = Consumer::spawn(bus.clone(), &c, vec![Box::new(Into(tx))]);
        bus.emit(Group::Journal, "first", 1.0, json!({}));
        let got = rx.recv_timeout(Duration::from_secs(2)).expect("a batch within a few flush periods");
        assert_eq!(got[0].kind, "first");
        bus.emit(Group::Journal, "at the end", 2.0, json!({}));
        consumer.stop();
        let rest: Vec<Record> = rx.try_iter().flatten().collect();
        assert!(rest.iter().any(|r| r.kind == "at the end"), "stop drains what is left: {rest:?}");
    }

    #[test]
    fn the_core_of_the_consumer() {
        assert_eq!(core_index(Core::Last, 12), Some(11));
        assert_eq!(core_index(Core::Last, 1), None, "one processor: nothing to keep apart");
        assert_eq!(core_index(Core::Any, 12), None);
        assert_eq!(core_index(Core::Index(3), 12), Some(3));
        assert_eq!(core_index(Core::Index(30), 12), None, "a processor the machine does not have: anywhere");
    }
}
