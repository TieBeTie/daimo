//! «Глаз»: the tool `click` (api_tools.rs). The whole desktop at its own resolution (screenshot.rs), the eye model of
//! the catalog finds the element a phrase names on it (click crate: Holo through llama.cpp), and the mouse
//! clicks there. A phrase with a word of tool_harness.click_ask (pay, send, delete…) is clicked only with `yes`, given
//! after the person agreed aloud, the access rule of `run`. The model is a unit of the preload (config.json
//! preload.units `eye`): a click waits for it to be in memory and holds it while the model looks; when it leaves is
//! offload's decision (preload.rs).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};

use crate::local_models::{Engine, LocalModel};

/// The eye model chosen now (config.json `eye`, the window, `[[set: eye = …]]`), the one in memory with its id, and its
/// unit of the preload (None without one: then it loads at the first click and stays).
struct Eye {
    voice: PathBuf,
    chosen: Arc<Mutex<LocalModel>>,
    model: Arc<Mutex<Option<(String, click::Holo)>>>,
    uses: Option<crate::preload::Uses>,
    clicks: AtomicU64,
}

static EYE: OnceLock<Eye> = OnceLock::new();

impl Eye {
    /// The eye of `chosen`, whose files are under `voice`, owned by its unit `eye` of `preload`: the preload loads and
    /// unloads it.
    fn new(voice: &Path, chosen: LocalModel, preload: Option<&crate::preload::Preload>) -> Result<Self, String> {
        let chosen = Arc::new(Mutex::new(chosen));
        let model: Arc<Mutex<Option<(String, click::Holo)>>> = Arc::default();
        let mut eye = Self { voice: voice.into(), chosen: chosen.clone(), model: model.clone(), uses: None, clicks: AtomicU64::new(0) };
        let Some(preload) = preload else { return Ok(eye) };
        let (loaded, unloaded, voice) = (model.clone(), model, eye.voice.clone());
        let owner = offload::owners::Owner::new(
            move || {
                let which = chosen.lock().map_err(|_| "the choice of the eye was poisoned")?.clone();
                let m = load(&voice.join(&which.files), which.engine)?;
                *loaded.lock().map_err(|_| "the eye model was poisoned")? = Some((which.id, m));
                Ok(())
            },
            move || {
                if let Ok(mut m) = unloaded.lock() {
                    m.take();
                }
            },
        );
        preload.own("eye", owner)?;
        eye.uses = Some(preload.uses("eye").ok_or("config.json preload.units has no eye")?);
        Ok(eye)
    }

    fn chosen(&self) -> LocalModel {
        self.chosen.lock().unwrap().clone()
    }

    /// Another model from now on: the one in memory leaves, the next click or screenshot loads the new one. False when
    /// it is the one chosen already.
    fn choose(&self, model: LocalModel) -> bool {
        let before = std::mem::replace(&mut *self.chosen.lock().unwrap(), model.clone());
        let another = before != model;
        if another {
            self.off();
        }
        another
    }
}

/// At start: the eye model chosen in config.json, a unit of the preload; nothing is loaded yet.
pub fn start(voice: &Path, chosen: LocalModel, preload: &crate::preload::Preload) -> Result<(), String> {
    let eye = Eye::new(voice, chosen, Some(preload))?;
    EYE.set(eye).map_err(|_| "the eye was started twice".to_string())
}

/// The id of the model chosen now; empty without an eye.
pub fn chosen() -> String {
    EYE.get().map(|e| e.chosen().id).unwrap_or_default()
}

/// Whether a model of the eye is in memory now. A look under way counts: it holds the model.
pub fn loaded() -> bool {
    EYE.get().is_some_and(|e| e.model.try_lock().map_or(true, |m| m.is_some()))
}

/// Another model of the catalog from now on, without a restart.
pub fn choose(model: LocalModel) -> Result<(), String> {
    EYE.get().ok_or("no eye model is chosen (config.json eye)")?.choose(model);
    Ok(())
}

/// A click is likely soon (the model was given a screenshot): the preload loads the model now, so the click does not
/// wait for it.
pub fn prefetch() {
    if let Some(u) = EYE.get().and_then(|e| e.uses.as_ref()) {
        if let Ok(mut n) = u.notifier.lock() {
            n.prefetch(u.unit);
        }
    }
}

/// The chat keeps the eye in memory (the tool click is on): it loads now and stays whatever the plan, until `let_go`
/// or `off`. On a thread of its own: the load takes seconds.
pub fn keep() {
    std::thread::spawn(|| {
        if let Some(u) = EYE.get().and_then(|e| e.uses.as_ref()) {
            if let Err(e) = u.keep(u64::MAX) {
                crate::say_log("eye", &format!("not kept in memory: {e}"));
            }
        }
    });
}

/// The eye is not kept any more: it stays in memory while the plan finds it worth its place.
pub fn let_go() {
    if let Some(u) = EYE.get().and_then(|e| e.uses.as_ref()) {
        u.release();
    }
}

/// F9 off: the model leaves the memory through the preload, as the voice and the recogniser do.
pub fn off() {
    if let Some(e) = EYE.get() {
        e.off();
    }
}

impl Eye {
    /// Out of memory, kept or not. After another model was chosen the next look loads it, and the next switch-on of
    /// the microphone keeps it again.
    fn off(&self) {
        if let Some(u) = &self.uses {
            u.release();
            if let Ok(mut n) = u.notifier.lock() {
                n.notify(offload::run::Event::Off { unit: u.unit });
            }
        }
    }
}

/// How the mouse presses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Button {
    Left,
    Right,
    Double,
}

impl Button {
    pub fn parse(word: Option<&str>) -> Result<Self, String> {
        match word.unwrap_or("left") {
            "left" => Ok(Button::Left),
            "right" => Ok(Button::Right),
            "double" => Ok(Button::Double),
            other => Err(format!("button \"{other}\": expected left, right or double")),
        }
    }
}

/// Whether the phrase names something that pays, sends, deletes or confirms: a word of `ask` in it, case aside.
pub fn needs_yes(target: &str, ask: &[String]) -> bool {
    let t = target.to_lowercase();
    ask.iter().any(|w| !w.is_empty() && t.contains(&w.to_lowercase()))
}

/// The point the model found, in pixels of the desktop picture, as a point of the virtual screen.
pub fn screen_point(found: (f32, f32), left: i32, top: i32) -> (i32, i32) {
    (left + found.0.round() as i32, top + found.1.round() as i32)
}

fn load(dir: &Path, engine: Engine) -> Result<click::Holo, String> {
    let rt = click::Runtime { provider: "cuda".into(), cuda_device_id: 0, dll_dirs: vec![] };
    match engine {
        Engine::Holo => click::Holo::new(dir, &rt),
        other => Err(format!("the eye cannot run the engine {other:?}")),
    }
}

/// The tool: find `target` on the screen and press `button` there. The answer names the point, so the model can look
/// again before the next step. `stop`: the answer that asked for it was cut.
pub fn click(target: &str, button: Button, yes: bool, ask: &[String], stop: &AtomicBool) -> Result<Value, String> {
    if target.trim().is_empty() {
        return Err("target is empty: name the element as it looks on the screen".into());
    }
    if needs_yes(target, ask) && !yes {
        return Ok(json!({"ok": false, "needs_yes": true, "error": "this click pays, sends, deletes or confirms: ask the person aloud, then call again with yes"}));
    }
    let eye = EYE.get().ok_or("no eye model is chosen (config.json eye)")?;
    press_found(target, button, stop, || look(eye, target), press)
}

/// Looks, then presses there, unless the answer was cut while the eye looked.
fn press_found(target: &str, button: Button, stop: &AtomicBool, look: impl FnOnce() -> Result<Option<(i32, i32, f64)>, String>,
    press: impl FnOnce(i32, i32, Button) -> Result<(), String>) -> Result<Value, String> {
    let found = look()?;
    if stop.load(Ordering::SeqCst) {
        return Err("cancelled".into());
    }
    let Some((x, y, ms)) = found else {
        return Ok(json!({"ok": false, "error": "the eye found no point for this target", "target": target}));
    };
    press(x, y, button)?;
    Ok(json!({"ok": true, "target": target, "x": x, "y": y, "ms": ms.round()}))
}

/// Where on the virtual screen `target` is, and the milliseconds the model took; None when it answered no point.
fn look(eye: &Eye, target: &str) -> Result<Option<(i32, i32, f64)>, String> {
    let desktop = crate::screenshot::capture_rgb()?;
    let img = image::RgbImage::from_raw(desktop.width, desktop.height, desktop.rgb).ok_or("the desktop picture has the wrong size")?;
    // the model stays in memory while this guard lives
    let _held = match &eye.uses {
        Some(u) => Some(u.notifier.lock().map_err(|_| "the eye's notifier was poisoned")?.wait(u.unit, eye.clicks.fetch_add(1, Ordering::SeqCst))?),
        None => None,
    };
    let mut slot = eye.model.lock().map_err(|_| "the eye model was poisoned by an earlier failure")?;
    // none without the preload, or the model chosen before this one: it goes first, so that two never share the card
    let which = eye.chosen();
    if slot.as_ref().is_none_or(|(id, _)| *id != which.id) {
        slot.take();
        *slot = Some((which.id, load(&eye.voice.join(&which.files), which.engine)?));
    }
    let found = slot.as_mut().expect("loaded above").1.find(&img, target)?;
    Ok(found.point.map(|p| {
        let (x, y) = screen_point(p, desktop.left, desktop.top);
        (x, y, found.total_ms)
    }))
}

#[cfg(windows)]
fn press(x: i32, y: i32, button: Button) -> Result<(), String> {
    use windows_sys::Win32::UI::HiDpi::SetThreadDpiAwarenessContext;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEINPUT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos;
    let event = |flags| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
    let (down, up) = match button {
        Button::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        Button::Left | Button::Double => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
    };
    let times = if button == Button::Double { 2 } else { 1 };
    let inputs: Vec<INPUT> = (0..times).flat_map(|_| [event(down), event(up)]).collect();
    // SAFETY: plain Win32 calls; the point is in the pixels of the per-monitor DPI-aware desktop picture.
    unsafe {
        let dpi = SetThreadDpiAwarenessContext(-4isize as _);
        let moved = SetCursorPos(x, y);
        let sent = if moved != 0 { SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) } else { 0 };
        if !dpi.is_null() {
            SetThreadDpiAwarenessContext(dpi);
        }
        if moved == 0 {
            return Err("Windows did not move the mouse".into());
        }
        if sent as usize != inputs.len() {
            return Err("Windows did not take the click (another program may block input)".into());
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn press(_: i32, _: i32, _: Button) -> Result<(), String> {
    Err("the mouse is moved only on Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|w| w.to_string()).collect()
    }

    /// A model of the eye whose files are in the folder `id` beside the voice.
    fn model(id: &str, engine: Engine) -> LocalModel {
        LocalModel { id: id.into(), label: id.into(), engine, files: id.into(), ..crate::local_models::standard().eye[0].clone() }
    }

    #[test]
    fn a_target_with_a_word_of_click_ask_needs_the_persons_yes() {
        let ask = words(&["pay", "оплат", "delete"]);
        assert!(needs_yes("Pay now button", &ask));
        assert!(needs_yes("кнопка «Оплатить»", &ask), "case aside, Cyrillic too");
        assert!(needs_yes("DELETE file", &ask));
        assert!(!needs_yes("Search field", &ask));
        assert!(!needs_yes("anything", &words(&[""])), "an empty word asks for nothing");
    }

    #[test]
    fn a_click_that_needs_yes_is_not_done_without_it() {
        let v = click("Pay now", Button::Left, false, &words(&["pay"]), &AtomicBool::new(false)).unwrap();
        assert_eq!((v["ok"].as_bool(), v["needs_yes"].as_bool()), (Some(false), Some(true)));
    }

    #[test]
    fn an_empty_target_is_an_error() {
        assert!(click("  ", Button::Left, true, &[], &AtomicBool::new(false)).is_err());
    }

    /// 2026-12-12, LinkedIn: a click of an answer the person had cut still pressed, and the invitation was taken back.
    /// The answer may be cut while the eye looks, so it is asked right before the mouse too.
    #[test]
    fn a_click_of_an_answer_that_was_cut_is_not_pressed() {
        let pressed = std::cell::Cell::new(false);
        let press = |_, _, _| { pressed.set(true); Ok(()) };
        let stop = AtomicBool::new(false);
        let seen = || { stop.store(true, Ordering::SeqCst); Ok(Some((3, 4, 1.0))) };
        assert_eq!(press_found("Connect", Button::Left, &stop, seen, press).unwrap_err(), "cancelled");
        assert!(!pressed.get());
        stop.store(false, Ordering::SeqCst);
        assert_eq!(press_found("Connect", Button::Left, &stop, || Ok(Some((3, 4, 1.0))), press).unwrap()["ok"], true);
        assert!(pressed.get());
    }

    #[test]
    fn the_point_of_the_picture_moves_by_the_corner_of_the_virtual_screen() {
        assert_eq!(screen_point((10.4, 20.6), 0, 0), (10, 21));
        assert_eq!(screen_point((100.0, 50.0), -1920, -200), (-1820, -150), "a monitor left of and above the main one");
    }

    /// The eye on the real screen, without pressing: the model of D:/Experiments/clicks (cargo test -- --ignored).
    #[test]
    #[ignore]
    fn the_eye_finds_the_start_button_on_this_screen() {
        let eye = Eye::new(Path::new("D:/Experiments/clicks/holo"), model("Holo-3.1-0.8B", Engine::Holo), None).unwrap();
        let (x, y, ms) = look(&eye, "Windows Start button in the taskbar").unwrap().expect("a point");
        eprintln!("start button at {x},{y} in {ms:.0} ms");
        let again = look(&eye, "Windows Start button in the taskbar").unwrap().unwrap();
        eprintln!("again in {:.0} ms", again.2);
    }

    /// The eye is the unit `eye` of the preload: a click loads the model through it, and a model that does not load is
    /// an error of the click, not a wait without end.
    #[test]
    fn the_eye_loads_through_its_unit_of_the_preload() {
        let preload = crate::preload::Preload::start(&crate::config::Config::default().preload, |_| 1000, || isize::MAX / 4).unwrap();
        let eye = Eye::new(Path::new("no such voice"), model("h", Engine::Holo), Some(&preload)).unwrap();
        assert!(eye.uses.is_some());
        let err = look(&eye, "anything").unwrap_err();
        assert!(err.contains("holo.json"), "the owner's load ran and failed: {err}");
        assert!(Eye::new(Path::new("x"), model("h", Engine::Holo), Some(&preload)).is_err(), "one owner for the unit");
    }

    /// Another model chosen while Daimo runs (the window, `[[set: eye = …]]`): the next click loads it, the one before
    /// leaves the memory, and the same one again changes nothing.
    #[test]
    fn a_chosen_model_is_the_one_the_next_click_loads() {
        let preload = crate::preload::Preload::start(&crate::config::Config::default().preload, |_| 1000, || isize::MAX / 4).unwrap();
        let eye = Eye::new(Path::new("no such voice"), model("h", Engine::Holo), Some(&preload)).unwrap();
        assert!(look(&eye, "anything").unwrap_err().contains("holo.json"));
        assert!(eye.choose(model("another", Engine::Holo)));
        assert_eq!(eye.chosen().id, "another");
        let err = look(&eye, "anything").unwrap_err();
        assert!(err.contains("another"), "the files of the new model were read: {err}");
        assert!(!eye.choose(model("another", Engine::Holo)), "the same model again");
    }

    /// F9 off takes the model out of the card; a screenshot to the model brings it back before the click. Needs the
    /// model of D:/Experiments/clicks (cargo test -- --ignored).
    #[test]
    #[ignore]
    fn off_unloads_the_eye_and_a_prefetch_loads_it() {
        let preload = crate::preload::Preload::start(&crate::config::Config::default().preload, |_| 1000, || isize::MAX / 4).unwrap();
        let eye = Eye::new(Path::new("D:/Experiments/clicks/holo"), model("Holo-3.1-0.8B", Engine::Holo), Some(&preload)).unwrap();
        let until = |want: bool| {
            let t = std::time::Instant::now();
            while preload.resident("eye") != want && t.elapsed().as_secs() < 30 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            preload.resident("eye") == want
        };
        let u = eye.uses.as_ref().unwrap();
        u.notifier.lock().unwrap().prefetch(u.unit);
        assert!(until(true), "prefetched");
        assert!(eye.model.lock().unwrap().is_some());
        eye.off();
        assert!(until(false), "F9 off: out of memory");
        assert!(eye.model.lock().unwrap().is_none(), "the owner dropped the model");
    }

    #[test]
    fn the_button_is_left_unless_named() {
        assert_eq!(Button::parse(None), Ok(Button::Left));
        assert_eq!(Button::parse(Some("double")), Ok(Button::Double));
        assert_eq!(Button::parse(Some("right")), Ok(Button::Right));
        assert!(Button::parse(Some("middle")).is_err());
    }
}
