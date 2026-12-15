//! The sound devices of this computer, to pick the microphone and the speakers by name (config.json mic_device,
//! speaker_device; null: the default of Windows).

use cpal::traits::{DeviceTrait, HostTrait};

/// The names of the microphones.
pub fn inputs() -> Vec<String> {
    cpal::default_host().input_devices().map(|ds| ds.filter_map(|d| d.name().ok()).collect()).unwrap_or_default()
}

/// The names of the speakers and headphones.
pub fn outputs() -> Vec<String> {
    cpal::default_host().output_devices().map(|ds| ds.filter_map(|d| d.name().ok()).collect()).unwrap_or_default()
}

/// Which of `names` is the one wanted: its position, or None for the default (nothing wanted, or a device that is
/// gone, unplugged headphones).
pub fn pick(names: &[String], wanted: Option<&str>) -> Option<usize> {
    wanted.and_then(|w| names.iter().position(|n| n == w))
}

/// The microphone wanted, or the default one.
pub fn input(wanted: Option<&str>) -> Option<cpal::Device> {
    let host = cpal::default_host();
    let all: Vec<cpal::Device> = host.input_devices().map(|d| d.collect()).unwrap_or_default();
    let names: Vec<String> = all.iter().map(|d| d.name().unwrap_or_default()).collect();
    match pick(&names, wanted) {
        Some(i) => all.into_iter().nth(i),
        None => host.default_input_device(),
    }
}

/// The speakers wanted, or the default ones.
pub fn output(wanted: Option<&str>) -> Option<cpal::Device> {
    let host = cpal::default_host();
    let all: Vec<cpal::Device> = host.output_devices().map(|d| d.collect()).unwrap_or_default();
    let names: Vec<String> = all.iter().map(|d| d.name().unwrap_or_default()).collect();
    match pick(&names, wanted) {
        Some(i) => all.into_iter().nth(i),
        None => host.default_output_device(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_is_picked_by_its_name_and_a_gone_one_falls_back_to_the_default() {
        let names = vec!["Speakers (Realtek)".to_string(), "Headphones (USB)".to_string()];
        assert_eq!(pick(&names, Some("Headphones (USB)")), Some(1));
        assert_eq!(pick(&names, Some("Bluetooth (gone)")), None, "unplugged: the default of Windows");
        assert_eq!(pick(&names, None), None, "nothing chosen: the default");
    }

    #[test]
    fn this_computer_lists_its_devices() {
        eprintln!("inputs {:?}\noutputs {:?}", inputs(), outputs());
    }
}

/// The lists of devices, asked of Windows once at the start in a thread of their own: asking takes seconds here
/// (6.6 s on 2026-11-22, five microphones and four speakers), so the menu reads the lists and never waits. A device
/// plugged in later shows after the next start; the default of Windows is always there and needs no list.
#[derive(Clone)]
pub struct Watch {
    lists: std::sync::Arc<std::sync::Mutex<(Vec<String>, Vec<String>)>>,
}

impl Watch {
    /// Lists the devices once, in its thread.
    pub fn spawn() -> Self {
        let lists = std::sync::Arc::new(std::sync::Mutex::new((Vec::new(), Vec::new())));
        let filled = lists.clone();
        let _ = std::thread::Builder::new().name("sound devices".into()).spawn(move || {
            let found = (inputs(), outputs());
            *filled.lock().unwrap() = found;
        });
        Self { lists }
    }

    /// The microphones and the speakers: empty until the listing is done.
    pub fn lists(&self) -> (Vec<String>, Vec<String>) {
        self.lists.lock().unwrap().clone()
    }
}

#[cfg(test)]
mod watch_tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn the_lists_are_read_without_waiting_for_windows_and_fill_in_their_thread() {
        let w = Watch::spawn();
        let t = Instant::now();
        let _ = w.lists();
        assert!(t.elapsed() < Duration::from_millis(50), "the menu must not wait for the listing");
        let deadline = Instant::now() + Duration::from_secs(30);
        while w.lists().0.is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(w.lists().0, inputs(), "the thread lists what Windows has");
    }
}
