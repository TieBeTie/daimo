//! Why the model did not answer, told aloud instead of left in the log: the error of a model that would not start
//! or would not answer, read as one of a few troubles a person can fix from the menu (docs/scenario-graph.md).

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// the program of the model (claude, codex) is not on this computer
    NotInstalled(&'static str),
    /// the program is there, the person has not signed in to it
    NotSignedIn(&'static str),
    /// the plan of the model is used up for now: nothing to install, only to wait or to pick another model
    Limit(&'static str),
    /// no connection: the model's servers cannot be reached (said by the local voice, which needs none)
    Offline(&'static str),
    /// one's own model by API has no address, model or key
    ApiNotSet,
}

/// What the tutor offers to do when the person says «да» to the sentence of a trouble: the key of the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    Install(&'static str),
    SignIn(&'static str),
    /// the other model, ready, in place of one whose limit is used up
    Switch(&'static str),
    /// a newer Daimo, fetched: update and restart
    Update,
}

fn key(name: &str) -> &'static str {
    if name == "Codex" { "codex" } else { "claude" }
}

fn other(name: &str) -> &'static str {
    if name == "Codex" { "claude" } else { "codex" }
}

/// The offer behind a trouble the person can fix by voice; None where only the menu or waiting helps.
/// `other_ready`: the other of Claude and Codex is installed and signed in.
pub fn offer(t: &Trouble, other_ready: bool) -> Option<Offer> {
    match t {
        Trouble::NotInstalled(n) => Some(Offer::Install(key(n))),
        Trouble::NotSignedIn(n) => Some(Offer::SignIn(key(n))),
        Trouble::Limit(n) if other_ready => Some(Offer::Switch(other(n))),
        _ => None,
    }
}

/// What the hint offers at once after a turn that failed (docs/scenario-graph.md, «Смена провайдера»).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Continuation {
    /// the limit is used up: the choice of the chat in the other model, ready
    Switch(&'static str),
    /// the request did not go through: send it again, or go on in the other model when it is ready
    Retry(Option<&'static str>),
}

/// The continuation of a failed turn by its trouble (None: an error no trouble names); `other_ready` is the other of
/// Claude and Codex when it is installed and signed in. What the menu fixes, and a limit with nowhere to go, get none.
pub fn continuation(t: Option<&Trouble>, other_ready: Option<&'static str>) -> Option<Continuation> {
    match t {
        Some(Trouble::Limit(_)) => other_ready.map(Continuation::Switch),
        None | Some(Trouble::Offline(_)) => Some(Continuation::Retry(other_ready)),
        Some(_) => None,
    }
}

/// The model of a brain whose limit is used up, if a limit: the other is asked whether it is ready.
pub fn other_brain(t: &Trouble) -> Option<&'static str> {
    match t {
        Trouble::Limit(n) => Some(other(n)),
        _ => None,
    }
}

/// Signed in to "claude" or "codex": the file each keeps its sign-in in, read without starting it.
pub fn signed_in(brain: &str, home: &std::path::Path) -> bool {
    match brain {
        "codex" => home.join(".codex/auth.json").is_file(),
        _ => home.join(".claude/.credentials.json").is_file(),
    }
}

/// The model to answer with at the start, from (installed, signed in) of Claude and of Codex: the chosen one when it is
/// ready, else the other when that one is ready (the first tester had Codex and the chosen Claude missing, 2026-11-25),
/// else the other when only it is installed. None: nothing to change (the chosen one then asks to install or sign in).
pub fn brain_to_use(chosen: &str, claude: (bool, bool), codex: (bool, bool)) -> Option<&'static str> {
    let ready = |b: (bool, bool)| b.0 && b.1;
    let (mine, other, other_name) = match chosen {
        "claude" => (claude, codex, "codex"),
        "codex" => (codex, claude, "claude"),
        _ => return None,
    };
    if ready(mine) {
        None
    } else if ready(other) || (!mine.0 && other.0) {
        Some(other_name)
    } else {
        None
    }
}

/// Whether the chosen model can think now: its program installed and signed in to, or one's own model set up.
pub fn model_ready(chosen: &str, claude: (bool, bool), codex: (bool, bool), own: bool) -> bool {
    match chosen {
        "claude" => claude.0 && claude.1,
        "codex" => codex.0 && codex.1,
        _ => own,
    }
}

/// Neither Claude nor Codex is here and no model of one's own is set: Daimo has nothing to think with.
pub fn no_brain(claude: bool, codex: bool, own_model: bool) -> bool {
    !claude && !codex && !own_model
}

/// What [[set: model = ID]] or [[set: model = back]] changes, the model choosing for itself: an ID of its brain's list
/// (`known`) is put and the person's model kept in `kept` (once: a second switch keeps the first); «back» returns to
/// what was kept. None: nothing to change (the same model, an unknown one, nothing kept).
pub fn model_switch(value: &str, now: &str, kept: &mut Option<String>, known: &[String]) -> Option<String> {
    if value == "back" {
        return kept.take().filter(|k| k != now);
    }
    if value == now || !known.iter().any(|k| k == value) {
        return None;
    }
    kept.get_or_insert_with(|| now.to_string());
    Some(value.to_string())
}

/// Whether the menu opens by the clock with the sentence of a trouble: what the menu fixes (install, sign in, one's
/// own model) is then in front of the person.
pub fn opens_menu(t: &Trouble) -> bool {
    matches!(t, Trouble::NotInstalled(_) | Trouble::NotSignedIn(_) | Trouble::ApiNotSet)
}

/// Whether a trouble is said aloud now: the first time, another trouble, or the same one after `again_s` seconds;
/// `last` is the trouble said last and how long ago.
pub fn should_say(last: Option<(&Trouble, f64)>, now: &Trouble, again_s: f64) -> bool {
    match last {
        Some((t, ago)) if t == now => ago >= again_s,
        _ => true,
    }
}

/// The sentence of a trouble with the offer made with it.
pub fn sentence_for(t: &Trouble, o: Option<Offer>) -> (&'static str, Vec<&'static str>) {
    match (t, o) {
        (Trouble::Limit(n), Some(Offer::Switch(to))) => ("say.brain.limit_switch", vec![*n, name(to)]),
        _ => {
            let (k, n) = sentence(t);
            (k, if n.is_empty() { vec![] } else { vec![n] })
        }
    }
}

/// The name of the model as the person knows it.
fn name(brain: &str) -> &'static str {
    match brain {
        "codex" => "Codex",
        _ => "Claude",
    }
}

/// The trouble behind an error of the model, None for anything else (a cut connection, a failed tool), which stays
/// in the log only.
pub fn of(brain: &str, error: &str) -> Option<Trouble> {
    let e = error.to_lowercase();
    if brain == "api" {
        return (e.contains("openai.model is missing") || e.contains("no key") || e.contains("api key")).then_some(Trouble::ApiNotSet);
    }
    // Windows says "program not found" when the exe is missing; Codex is looked up by the tutor itself
    if e.contains("program not found") || e.contains("executable not found") || e.contains("os error 2") {
        return Some(Trouble::NotInstalled(name(brain)));
    }
    // what Claude Code and Codex print when the plan is used up for now (and the 429 of the API under them)
    const LIMIT: [&str; 7] = ["usage limit", "rate limit", "rate_limit", "limit reached", "hit your", "429", "quota"];
    if LIMIT.iter().any(|s| e.contains(s)) {
        return Some(Trouble::Limit(name(brain)));
    }
    // the servers cannot be reached: no network, no DNS (11001: host not known, 10051: network unreachable)
    const OFFLINE: [&str; 7] = ["dns error", "could not resolve", "os error 11001", "os error 10051", "network is unreachable", "getaddrinfo", "enotfound"];
    if OFFLINE.iter().any(|s| e.contains(s)) {
        return Some(Trouble::Offline(name(brain)));
    }
    // what the CLIs print when nobody is signed in (not all of them seen live yet: docs/scenario-graph.md)
    const SIGN_IN: [&str; 6] = ["/login", "not logged in", "invalid api key", "codex login", "please log in", "unauthorized"];
    if SIGN_IN.iter().any(|s| e.contains(s)) {
        return Some(Trouble::NotSignedIn(name(brain)));
    }
    None
}

/// The locale key of the sentence said aloud, and what goes into it.
pub fn sentence(t: &Trouble) -> (&'static str, &'static str) {
    match t {
        Trouble::NotInstalled(n) => ("say.brain.missing", n),
        Trouble::NotSignedIn(n) => ("say.brain.sign_in", n),
        Trouble::Limit(n) => ("say.brain.limit", n),
        Trouble::Offline(n) => ("say.brain.offline", n),
        Trouble::ApiNotSet => ("say.brain.api", ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoey_is_the_voice_only_of_an_english_interface_until_the_person_chooses() {
        assert!(!english_voice_by_default("ru"), "a Russian tester hears Baya (Windows Sandbox chose Zoey, 2026-11-24)");
        assert!(english_voice_by_default("en"));
    }

    #[test]
    fn an_nvidia_card_without_its_driver_is_told_apart_from_no_card() {
        let nvidia = vec![r"PCI\VEN_10DE&DEV_2684&SUBSYS_16F31043".to_string()];
        let basic = vec![r"ROOT\BASICDISPLAY\0000".to_string()];
        assert_eq!(card_of(&nvidia, true), Card::Ready);
        assert_eq!(card_of(&nvidia, false), Card::NoDriver, "the card is there, the driver page opens");
        assert_eq!(card_of(&basic, false), Card::Missing, "Windows Sandbox without vGPU");
    }

    #[test]
    fn a_chosen_model_not_ready_gives_way_to_the_one_that_is() {
        // (installed, signed in) of Claude and of Codex
        let (none, there, ready) = ((false, false), (true, false), (true, true));
        assert_eq!(brain_to_use("claude", none, ready), Some("codex"), "the first tester: Codex there, Claude chosen and missing");
        assert_eq!(brain_to_use("claude", there, ready), Some("codex"), "Claude there but not signed in, Codex ready");
        assert_eq!(brain_to_use("codex", ready, none), Some("claude"));
        assert_eq!(brain_to_use("claude", none, there), Some("codex"), "neither signed in: the one that is installed");
        assert_eq!(brain_to_use("claude", there, there), None, "both there, none signed in: the chosen one asks to sign in");
        assert_eq!(brain_to_use("claude", ready, ready), None, "the chosen one is ready");
        assert_eq!(brain_to_use("claude", none, none), None, "nothing to give way to");
        assert_eq!(brain_to_use("api", none, ready), None, "one's own model is never replaced");
        assert!(no_brain(false, false, false));
        assert!(!no_brain(false, true, false) && !no_brain(false, false, true));
    }

    #[test]
    fn the_model_picks_another_model_of_its_list_and_goes_back_to_the_chosen_one() {
        let known: Vec<String> = ["claude-sonnet-5-5", "claude-opus-5-5", "claude-haiku-5-5"].map(String::from).to_vec();
        let mut kept = None;
        assert_eq!(model_switch("claude-opus-5-5", "claude-sonnet-5-5", &mut kept, &known).as_deref(), Some("claude-opus-5-5"));
        assert_eq!(model_switch("claude-opus-5-5", "claude-opus-5-5", &mut kept, &known), None, "already there");
        assert_eq!(model_switch("gpt-9", "claude-opus-5-5", &mut kept, &known), None, "not of its list: refused");
        assert_eq!(model_switch("claude-haiku-5-5", "claude-opus-5-5", &mut kept, &known).as_deref(), Some("claude-haiku-5-5"));
        assert_eq!(kept.as_deref(), Some("claude-sonnet-5-5"), "the person's choice is kept, not a model it switched to");
        assert_eq!(model_switch("back", "claude-haiku-5-5", &mut kept, &known).as_deref(), Some("claude-sonnet-5-5"));
        assert_eq!(model_switch("back", "claude-sonnet-5-5", &mut kept, &known), None, "nothing kept");
    }

    #[test]
    fn the_same_trouble_is_said_once_and_again_only_after_a_while() {
        let t = Trouble::NotSignedIn("Claude");
        assert!(should_say(None, &t, 60.0), "the first time");
        assert!(!should_say(Some((&t, 5.0)), &t, 60.0), "every phrase got «нужно войти» in the trial (2026-11-26): not again at once");
        assert!(should_say(Some((&t, 61.0)), &t, 60.0), "again after a while");
        assert!(should_say(Some((&Trouble::Limit("Claude"), 5.0)), &t, 60.0), "another trouble is said at once");
    }

    #[test]
    fn a_newcomer_hears_claude_and_codex_named_as_the_model_daimo_thinks_with() {
        let ru = crate::locale::strings("ru");
        for key in ["say.brain.missing", "say.brain.sign_in", "say.no_brain", "say.no_brain_heard"] {
            assert!(ru.t(key).contains("модел") && ru.t(key).contains("дума"), "{key}: one who never heard of Claude or Codex still understands");
            assert!(!ru.t(key).contains("мозг"), "{key}: «мозг» sounded too casual to the author (2026-11-26)");
        }
    }

    #[test]
    fn a_trouble_the_menu_fixes_opens_the_menu_with_its_sentence() {
        assert!(opens_menu(&Trouble::NotInstalled("Claude")), "the install sign is in the menu");
        assert!(opens_menu(&Trouble::NotSignedIn("Codex")), "the sign-in sign is in the menu");
        assert!(opens_menu(&Trouble::ApiNotSet));
        assert!(!opens_menu(&Trouble::Offline("Claude")), "nothing in the menu helps without a network");
        assert!(!opens_menu(&Trouble::Limit("Claude")));
    }

    #[test]
    fn there_is_a_model_to_think_with_only_when_one_is_installed_and_signed_in() {
        let (none, there, ready) = ((false, false), (true, false), (true, true));
        assert!(!model_ready("claude", there, none, false), "Claude installed but not signed in: no model yet (the trial said «я думаю через Claude», 2026-11-26)");
        assert!(model_ready("claude", ready, none, false));
        assert!(model_ready("codex", there, ready, false));
        assert!(!model_ready("codex", ready, there, false), "the chosen one counts, not another");
        assert!(model_ready("api", none, none, true), "one's own model by API");
    }

    #[test]
    fn a_missing_program_is_told_as_not_installed() {
        assert_eq!(of("claude", "claude: program not found"), Some(Trouble::NotInstalled("Claude")));
        assert_eq!(of("codex", "Codex executable not found"), Some(Trouble::NotInstalled("Codex")));
    }

    #[test]
    fn a_request_to_sign_in_is_told_as_such() {
        assert_eq!(of("claude", "Invalid API key · Please run /login"), Some(Trouble::NotSignedIn("Claude")));
        assert_eq!(of("codex", "error: not logged in, run `codex login`"), Some(Trouble::NotSignedIn("Codex")));
    }

    #[test]
    fn a_used_up_limit_is_told_as_such() {
        assert_eq!(of("claude", "Claude AI usage limit reached|1732551600"), Some(Trouble::Limit("Claude")));
        assert_eq!(of("codex", "You've hit your usage limit. Upgrade to Pro"), Some(Trouble::Limit("Codex")));
        assert_eq!(of("claude", "API Error: 429 rate_limit_error"), Some(Trouble::Limit("Claude")));
    }

    #[test]
    fn a_missing_program_and_a_sign_in_are_offered_by_voice() {
        assert_eq!(offer(&Trouble::NotInstalled("Codex"), false), Some(Offer::Install("codex")));
        assert_eq!(offer(&Trouble::NotSignedIn("Claude"), false), Some(Offer::SignIn("claude")));
        assert_eq!(offer(&Trouble::ApiNotSet, true), None);
    }

    #[test]
    fn a_used_up_limit_offers_the_other_model_only_when_it_is_ready() {
        assert_eq!(offer(&Trouble::Limit("Claude"), true), Some(Offer::Switch("codex")));
        assert_eq!(offer(&Trouble::Limit("Codex"), true), Some(Offer::Switch("claude")));
        assert_eq!(offer(&Trouble::Limit("Claude"), false), None, "nothing to switch to: only waiting");
        assert_eq!(sentence_for(&Trouble::Limit("Claude"), Some(Offer::Switch("codex"))), ("say.brain.limit_switch", vec!["Claude", "Codex"]));
        assert_eq!(sentence_for(&Trouble::Limit("Claude"), None), ("say.brain.limit", vec!["Claude"]));
    }

    #[test]
    fn each_failed_turn_gets_the_continuation_that_can_work() {
        let limit = Trouble::Limit("Claude");
        assert_eq!(continuation(Some(&limit), Some("codex")), Some(Continuation::Switch("codex")), "the other model, at once");
        assert_eq!(continuation(Some(&limit), None), None, "nothing to switch to: only the spoken wait");
        assert_eq!(continuation(None, Some("codex")), Some(Continuation::Retry(Some("codex"))), "a failed request: again, or elsewhere");
        assert_eq!(continuation(Some(&Trouble::Offline("Codex")), None), Some(Continuation::Retry(None)));
        for t in [Trouble::NotInstalled("Claude"), Trouble::NotSignedIn("Codex"), Trouble::ApiNotSet] {
            assert_eq!(continuation(Some(&t), Some("codex")), None, "{t:?}: the menu fixes it");
        }
    }

    #[test]
    fn no_connection_is_told_and_a_cut_answer_is_not() {
        assert_eq!(of("claude", "error sending request: dns error: No such host is known. (os error 11001)"), Some(Trouble::Offline("Claude")));
        assert_eq!(of("codex", "stream error: could not resolve host api.openai.com"), Some(Trouble::Offline("Codex")));
        assert_eq!(of("claude", "connection reset by peer"), None, "a cut in the middle of an answer stays in the log");
    }

    #[test]
    fn ones_own_model_without_its_settings_is_told_to_be_set() {
        assert_eq!(of("api", "config.json: openai.model is missing"), Some(Trouble::ApiNotSet));
    }

    #[test]
    fn other_errors_stay_in_the_log() {
        assert_eq!(of("claude", "Codex process ended"), None);
        assert_eq!(of("claude", "connection reset by peer"), None);
    }

    #[test]
    fn every_trouble_has_its_sentence_in_both_languages() {
        for t in [Trouble::NotInstalled("Claude"), Trouble::NotSignedIn("Codex"), Trouble::Limit("Claude"), Trouble::Offline("Claude"), Trouble::ApiNotSet] {
            for o in [None, offer(&t, true)] {
                let (key, _) = sentence_for(&t, o);
                for lang in ["ru", "en"] {
                    assert_ne!(crate::locale::strings(lang).t(key), key, "{key} is missing in {lang}");
                }
            }
        }
    }
}

/// Whether this computer has an NVIDIA card: its driver puts nvidia-smi.exe into System32. Without it Whisper runs on
/// the processor, 21-24 s a phrase against the 10 s limit (bench/results/whisper-cpu.md), so the person is told.
/// The card for Whisper on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Card {
    Ready,
    /// an NVIDIA card Windows sees, without its driver (no nvidia-smi): the driver page is opened
    NoDriver,
    /// no NVIDIA card at all (Windows Sandbox without vGPU shows only «Microsoft Basic Display Adapter»)
    Missing,
}

/// The page where NVIDIA gives its drivers.
pub const NVIDIA_DRIVERS: &str = "https://www.nvidia.com/Download/index.aspx";

/// From the Plug and Play ids of the display adapters (VEN_10DE is NVIDIA's) and whether the driver is there.
pub fn card_of(ids: &[String], driver: bool) -> Card {
    if driver {
        Card::Ready
    } else if ids.iter().any(|i| i.to_uppercase().contains("VEN_10DE")) {
        Card::NoDriver
    } else {
        Card::Missing
    }
}

/// The Plug and Play ids of the display adapters, asked of Windows in a hidden PowerShell (about a second: asked only
/// when the driver is missing).
pub fn display_ids() -> Vec<String> {
    let mut cmd = spawn::command("powershell");
    cmd.args(["-NoProfile", "-Command", "Get-CimInstance Win32_VideoController | ForEach-Object { $_.PNPDeviceID }"]);
    cmd.output().map(|o| String::from_utf8_lossy(&o.stdout).lines().map(str::to_string).collect()).unwrap_or_default()
}

pub fn nvidia_present() -> bool {
    let root = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\Windows".into());
    root.join("System32").join("nvidia-smi.exe").is_file()
}

/// Whether Zoey (Phonon, English) is the voice before the person chooses one: only for an English interface. A
/// Russian one starts with Silero's Baya, who also reads an English word passably.
pub fn english_voice_by_default(locale: &str) -> bool {
    locale == "en"
}

#[cfg(test)]
mod install_tests {
    #[test]
    fn the_assistants_install_by_their_makers_own_scripts() {
        assert_eq!(super::install_script("claude"), Some("https://claude.ai/install.ps1"));
        assert_eq!(super::install_script("codex"), Some("https://chatgpt.com/codex/install.ps1"));
        assert_eq!(super::install_script("api"), None);
    }
}

/// The script the makers publish to install their program on Windows, per user, without administrator rights
/// (Claude Code: code.claude.com/docs/en/setup; Codex: the script served by chatgpt.com, checked 2026-11-24).
pub fn install_script(brain: &str) -> Option<&'static str> {
    match brain {
        "claude" => Some("https://claude.ai/install.ps1"),
        "codex" => Some("https://chatgpt.com/codex/install.ps1"),
        _ => None,
    }
}

/// Runs the install script hidden and waits for it; whether it ended well.
pub fn install(brain: &str) -> Result<(), String> {
    let url = install_script(brain).ok_or("nothing to install")?;
    let mut cmd = spawn::command("powershell");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &format!("irm {url} | iex")])
        .env("CODEX_NON_INTERACTIVE", "1");
    let out = cmd.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("the install script failed").to_string())
    }
}
