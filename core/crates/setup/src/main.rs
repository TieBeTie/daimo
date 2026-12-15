//! tutor-setup: installs the tutor for one user, no administrator rights needed. Without arguments it opens the
//! installer window; the arguments run it in the console, for a test or a script.
//!     tutor-setup                 the window: where to install, the folder of notes, the progress
//!     tutor-setup --console       the same without the window, with the questions as dialogs
//!     tutor-setup --from <zip>    the program from a zip at hand (a test in Windows Sandbox), in the window too
//!     tutor-setup --try           a trial: nothing at logon, not in the list of programs, nothing started (window too)
//!     tutor-setup --workspace <d> the folder of notes, without a question
//!     tutor-setup --dir <d>       the folder the program goes into (as Tutor inside it, about 4 GB with the models)
//!     tutor-setup --update <zip>  apply an update Daimo fetched: wait for it to end, unpack, fetch new models, start it
//!                                 (--stay-off: not started again, the update of a Daimo that was quit)
//!     tutor-setup --launch        start the newest complete version (Start and logon run this), remove the older
//!                                 (--chat: the shortcuts, which open the chat of a started or a running Daimo)
//!     tutor-setup --stage <zip> <tag>  unpack a release beside the running version, ready for the next start
//!     tutor-setup --uninstall     remove the program (kept beside it); --purge also its settings and data
#![windows_subsystem = "windows"]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use setup::install::{self, Event, Options};
use setup::ui::{self, Shared};
use setup::wizard::Wizard;

/// The program is a window, so Windows gives it no console: with arguments it takes the one of whoever started it.
fn attach_console() {
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn value(args: &[String], flag: &str) -> Option<PathBuf> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).map(PathBuf::from)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let has = |f: &str| args.iter().any(|a| a == f);
    if args.len() > 1 {
        attach_console();
    }
    // Daimo fetched a new release and asked for it: applied without a window, Daimo starts again by itself
    if let Some(zip) = value(&args, "--update") {
        if let Err(e) = install::update(&zip, !has("--stay-off")) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    // what Start and logon run: the newest complete version of Daimo (versions.rs)
    if has("--launch") {
        // --chat: a click on a shortcut, which opens the chat; logon runs it without
        if let Err(e) = install::launch(has("--chat")) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    // Daimo fetched a release: unpacked beside the running version, ready for the next start
    if let Some(i) = args.iter().position(|a| a == "--stage") {
        let (Some(zip), Some(tag)) = (args.get(i + 1), args.get(i + 2)) else {
            eprintln!("usage: tutor-setup --stage <zip> <tag>");
            std::process::exit(2);
        };
        if let Err(e) = install::stage(std::path::Path::new(zip), tag) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if has("--uninstall") {
        if let Err(e) = uninstall_with_question(has("--purge")) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    // --from and --try keep the window (a trial of the window itself); the folders given as arguments do not need it
    let console = has("--console") || has("--workspace") || has("--dir");
    if console {
        let o = Options { from_zip: value(&args, "--from"), into: value(&args, "--dir"), notes: value(&args, "--workspace"), trial: has("--try"), desktop: !has("--no-desktop"), control: Default::default() };
        match install::install(&o, &|e| match e {
            Event::Status(s) => println!("{s}"),
            Event::Progress { fetched, total, file } => println!("  [{fetched}/{total}] {file}"),
            Event::Stage(st) => println!("== {st:?}"),
            Event::Bytes { .. } => {}
        }) {
            Ok(exe) => println!("\nDaimo is installed: {}", exe.display()),
            Err(e) => {
                eprintln!("\nThe installation stopped: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    window(value(&args, "--from"), has("--try"));
}

/// Asks whether to keep the settings and the data, unless the flag already said.
fn uninstall_with_question(purge: bool) -> Result<(), String> {
    let purge = purge || ask_purge();
    install::uninstall(purge)
}

fn ask_purge() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONQUESTION, MB_YESNO};
    let text: Vec<u16> = "Remove Daimo.\n\nAlso delete its settings, chats and caches?\nYes: delete everything. No: keep them for a later install.".encode_utf16().chain([0]).collect();
    let title: Vec<u16> = "Daimo".encode_utf16().chain([0]).collect();
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_YESNO | MB_ICONQUESTION) == IDYES }
}

/// The window: the user's choices start the installation on a thread, which reports into the shared state.
fn window(from_zip: Option<PathBuf>, trial: bool) {
    let shared = Arc::new(Mutex::new(Shared { wiz: Wizard::default(), status: String::new(), file: String::new(), error: None, stage_started: None, exe: None, control: Default::default(), asking_stop: false }));
    let default_program = install::the_places(None).map(|p| p.program).unwrap_or_default();
    let for_thread = shared.clone();
    let start: ui::Start = Box::new(move |into, notes| {
        let shared = for_thread.clone();
        let from_zip = from_zip.clone();
        std::thread::spawn(move || {
            let (control, desktop) = { let s = shared.lock().unwrap(); (s.control.clone(), s.wiz.desktop) };
            let o = Options { from_zip, into, notes, trial, desktop, control };
            let result = install::install(&o, &|e| {
                let mut s = shared.lock().unwrap();
                match e {
                    Event::Status(t) => s.status = t,
                    Event::Stage(st) => {
                        s.wiz.stage(st);
                        s.stage_started = Some(std::time::Instant::now());
                    }
                    Event::Bytes { done, total } => {
                        s.wiz.bytes_done = done;
                        s.wiz.bytes_total = total;
                    }
                    Event::Progress { fetched, total, file } => {
                        s.wiz.progress(fetched, total);
                        s.file = file;
                    }
                }
            });
            let mut s = shared.lock().unwrap();
            match result {
                Ok(exe) => {
                    s.exe = Some(exe);
                    s.wiz.finish()
                }
                Err(e) => s.error = Some(e),
            }
        });
    });
    // the tutor's own icon and menu by the clock (menu_ui.rs), not a window of its own
    setup::menu_ui::run(shared, start, default_program, install::default_notes(), trial);
}
