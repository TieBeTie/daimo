//! The behaviour of Listener in voice_loop.py, as scenarios: ticks of 0.2 s with what the voice detector heard.

use turn::{is_echo, voice_level, Bar, Barge, BargeCfg, EchoMatch, Endpointer, Event, FloorCfg, Pauses, Silence, VoiceFloor};

// ------------------------------------------------------------------ end of the phrase
//
// The person, 2026-12-06: no rules of words and no pauses of the code. The voice detector says the voice stopped,
// the end-of-turn net (Smart Turn) says at once whether the phrase is finished: finished goes as soon as its text is
// there, unfinished after turn_wait_ms of silence.

const TICK: f64 = 0.2;

fn pauses() -> Pauses {
    Pauses { wait: 1.0 }
}

/// Runs the endpointer over ticks: `true` is a tick with voice. Each transcription is answered at once with `text`,
/// each question to the net with `finished`. Returns the events with the time they came.
fn run(e: &mut Endpointer, ticks: &[bool], text: &str, finished: bool) -> Vec<(f64, Event)> {
    let mut out = Vec::new();
    for (i, &voiced) in ticks.iter().enumerate() {
        let now = (i + 1) as f64 * TICK;
        let mut evs = e.tick(now, voiced);
        while let Some(ev) = evs.pop() {
            match ev {
                Event::Transcribe { id, .. } => evs.extend(e.transcribed(now, id, text.to_string())),
                Event::Judge { id, .. } => evs.extend(e.judged(now, id, finished)),
                _ => {}
            }
            out.push((now, ev));
        }
    }
    out
}

fn sent(evs: &[(f64, Event)]) -> Vec<(f64, String)> {
    evs.iter()
        .filter_map(|(t, e)| if let Event::Send { text, .. } = e { Some((*t, text.clone())) } else { None })
        .collect()
}

fn speech_then_silence(voice: usize, silence: usize) -> Vec<bool> {
    [vec![true; voice], vec![false; silence]].concat()
}

/// The ask of the net and of the recogniser at the first silent tick after the voice.
fn first_silence(e: &mut Endpointer) -> Vec<Event> {
    e.tick(0.2, true);
    e.tick(0.4, false)
}

#[test]
fn the_text_and_the_net_are_asked_at_once_when_the_voice_stops() {
    let mut e = Endpointer::new(pauses());
    let evs = first_silence(&mut e);
    assert!(evs.iter().any(|e| matches!(e, Event::Transcribe { .. })), "{evs:?}");
    assert!(evs.iter().any(|e| matches!(e, Event::Judge { from, to, .. } if *to == 0.4 && *from <= 0.2)), "the net hears the phrase up to now: {evs:?}");
    assert!(e.tick(0.6, false).is_empty(), "and only once a pause");
}

#[test]
fn a_phrase_the_net_calls_finished_goes_at_the_first_silence() {
    let mut e = Endpointer::new(pauses());
    let s = sent(&run(&mut e, &speech_then_silence(10, 10), "Это нормализация.", true));
    assert_eq!(s.len(), 1);
    let after = s[0].0 - 10.0 * TICK;
    assert!(after <= TICK + 1e-9, "sent {after:.1} s after the voice, not after a pause of the code");
}

/// The net off, the net not there and the net that calls the phrase unfinished are one case: the pause decides
/// (the person, 2026-12-12: the switch of Smart Turn adds no second way to end a phrase).
#[test]
fn without_a_finished_from_the_net_the_same_pause_ends_the_phrase() {
    let ticks = speech_then_silence(10, 20);
    let unfinished = sent(&run(&mut Endpointer::new(pauses()), &ticks, "и потом", false));
    // no answer at all: the thread of the net is gone or late
    let mut e = Endpointer::new(pauses());
    let mut silent = Vec::new();
    for (i, &voiced) in ticks.iter().enumerate() {
        let now = (i + 1) as f64 * TICK;
        for ev in e.tick(now, voiced) {
            if let Event::Transcribe { id, .. } = ev {
                silent.extend(e.transcribed(now, id, "и потом".into()).into_iter().map(|ev| (now, ev)));
            } else {
                silent.push((now, ev));
            }
        }
    }
    assert_eq!(unfinished, sent(&silent));
    assert!((unfinished[0].0 - 10.0 * TICK - 1.0).abs() <= TICK + 1e-9, "after the pause: {unfinished:?}");
}

/// The pause is moved in the settings while a phrase is being said: that phrase already ends by it.
#[test]
fn a_pause_chosen_now_holds_for_the_phrase_being_said() {
    let mut e = Endpointer::new(pauses());
    run(&mut e, &speech_then_silence(10, 2), "и потом", false);
    assert!(e.holding());
    e.set_pauses(Pauses { wait: 0.5 });
    let now = 13.0 * TICK;
    assert!(e.tick(now, false).iter().any(|ev| matches!(ev, Event::Send { .. })), "0.6 s of silence is past 0.5");
}

#[test]
fn the_words_do_not_decide_the_net_does() {
    let mut e = Endpointer::new(pauses());
    let s = sent(&run(&mut e, &speech_then_silence(10, 10), "Я думаю, что", true));
    assert_eq!(s.len(), 1, "an open last word does not hold a phrase the net calls finished");
    assert!(s[0].0 - 10.0 * TICK <= TICK + 1e-9);
    let mut e = Endpointer::new(pauses());
    let s = sent(&run(&mut e, &speech_then_silence(10, 10), "Это нормализация.", false));
    assert!(s[0].0 - 10.0 * TICK >= 1.0 - 1e-9, "a full stop does not send a phrase the net calls unfinished");
}

#[test]
fn a_phrase_the_net_calls_unfinished_goes_after_the_wait() {
    let mut e = Endpointer::new(pauses());
    let evs = run(&mut e, &speech_then_silence(10, 10), "и потом", false);
    assert!(evs.iter().any(|(_, e)| matches!(e, Event::Held { .. })), "the tray shows it waits");
    let s = sent(&evs);
    assert_eq!(s.len(), 1);
    let after = s[0].0 - 10.0 * TICK;
    assert!((1.0 - 1e-9..1.0 + TICK).contains(&after), "sent {after:.1} s after the voice");
}

#[test]
fn the_net_answering_before_the_text_sends_when_the_text_comes() {
    let mut e = Endpointer::new(pauses());
    let evs = first_silence(&mut e);
    let tid = evs.iter().find_map(|e| if let Event::Transcribe { id, .. } = e { Some(*id) } else { None }).unwrap();
    let jid = evs.iter().find_map(|e| if let Event::Judge { id, .. } = e { Some(*id) } else { None }).expect("the net is asked");
    assert!(e.judged(0.45, jid, true).is_empty(), "no text yet");
    let out = e.transcribed(0.5, tid, "готово".into());
    assert!(matches!(out.as_slice(), [Event::Send { text, .. }] if text == "готово"), "{out:?}");
}

#[test]
fn going_on_after_a_breath_makes_one_phrase() {
    let mut e = Endpointer::new(pauses());
    let ticks = [vec![true; 8], vec![false; 3], vec![true; 8], vec![false; 12]].concat();
    assert_eq!(sent(&run(&mut e, &ticks, "Я думаю, что", false)).len(), 1);
}

#[test]
fn an_old_answer_of_the_net_is_dropped_when_i_go_on() {
    let mut e = Endpointer::new(pauses());
    let evs = first_silence(&mut e);
    let tid = evs.iter().find_map(|e| if let Event::Transcribe { id, .. } = e { Some(*id) } else { None }).unwrap();
    let jid = evs.iter().find_map(|e| if let Event::Judge { id, .. } = e { Some(*id) } else { None }).expect("the net is asked");
    e.tick(0.6, true); // I speak again before the answers
    assert!(e.judged(0.65, jid, true).is_empty());
    assert!(e.transcribed(0.7, tid, "старое".into()).is_empty(), "the stale text is not sent");
    let evs = e.tick(0.8, false);
    let tid = evs.iter().find_map(|e| if let Event::Transcribe { id, .. } = e { Some(*id) } else { None }).unwrap();
    assert!(e.transcribed(0.85, tid, "новое".into()).iter().all(|e| !matches!(e, Event::Send { .. })), "the old «finished» does not send the new pause");
}

/// The person, 2026-12-06: a long monologue is not cut by a limit of the code (max_phrase_s removed).
#[test]
fn a_long_monologue_is_never_cut() {
    let mut e = Endpointer::new(pauses());
    let evs = run(&mut e, &vec![true; 600], "длинно", true); // two minutes of voice
    assert!(evs.is_empty(), "{:?}", evs.first());
    assert!(e.in_phrase());
}

#[test]
fn a_spec_transcription_of_old_audio_is_dropped_when_i_go_on() {
    let mut e = Endpointer::new(pauses());
    let evs = first_silence(&mut e);
    let Some(Event::Transcribe { id, .. }) = evs.into_iter().find(|e| matches!(e, Event::Transcribe { .. })) else {
        panic!("no transcription")
    };
    e.tick(0.6, true); // I speak again before its answer
    assert!(e.transcribed(0.7, id, "старое".into()).is_empty(), "the stale answer is not sent");
}

#[test]
fn reopening_the_microphone_cannot_accept_an_old_transcription() {
    let id = |evs: Vec<Event>| evs.into_iter().find_map(|e| if let Event::Transcribe { id, .. } = e { Some(id) } else { None }).unwrap();
    let mut old = Endpointer::new(pauses());
    let old_id = id(first_silence(&mut old));
    let mut current = Endpointer::new(pauses());
    let new_id = id(first_silence(&mut current));
    assert_ne!(old_id, new_id);
    assert!(current.transcribed(1.3, old_id, "устаревшее".into()).is_empty());
}

#[test]
fn nothing_recognised_starts_over() {
    let mut e = Endpointer::new(pauses());
    let evs = run(&mut e, &speech_then_silence(5, 10), "", false);
    assert!(sent(&evs).is_empty());
    assert!(evs.iter().any(|(_, e)| matches!(e, Event::Dropped)));
}

#[test]
fn silence_alone_sends_nothing() {
    let mut e = Endpointer::new(pauses());
    assert!(run(&mut e, &[false; 30], "Спасибо.", true).iter().all(|(_, e)| !matches!(e, Event::Transcribe { .. } | Event::Judge { .. })));
}

#[test]
fn the_audio_span_covers_the_phrase_with_its_preroll() {
    let mut e = Endpointer::new(pauses());
    let evs = run(&mut e, &[vec![false; 10], speech_then_silence(10, 10)].concat(), "Это нормализация.", false);
    let (_, Event::Send { from, to, .. }) = evs.iter().find(|(_, e)| matches!(e, Event::Send { .. })).unwrap() else {
        unreachable!()
    };
    // 2.0 s of silence first, 0.6 s of it kept before the voice
    assert!((*from - 1.4).abs() < 0.21, "from {from}");
    assert!(*to > 4.0);
}

// ------------------------------------------------------------------ cutting in over the tutor

/// The settings the tests were written for: the standard config of 2026-11-13.
fn barge_cfg(tick_ms: u64) -> BargeCfg {
    BargeCfg {
        ratio: 1.8,
        min_rms: 0.042,
        false_alarm: 0.023,
        bar: Bar::Quantile,
        voice_min: 0.4,
        tick_ms,
        over_ticks: 2,
        held_ratio: 1.25,
        held_s: 0.8,
        echo_s: 3.0,
        ring_s: 0.4,
        gap_ratio: 0.5,
    }
}

fn barge() -> Barge {
    Barge::new(barge_cfg(200))
}

/// The echo bar is a quantile of the echo heard, not its mean plus spreads: an echo with a heavy tail (a loud
/// syllable now and then) is not taken for a voice, whatever its shape (CFAR of radar, at the share `false_alarm`).
#[test]
fn the_echo_bar_is_the_quantile_of_the_echo_at_the_share_of_false_alarms() {
    let mut b = Barge::new(barge_cfg(200));
    for i in 0..45 {
        // one tick in eleven is a loud syllable of the tutor's own: the window of 3 s (15 ticks) holds one, 7 %, more
        // than the 2.3 % of false alarms
        let rms = if i % 11 == 5 { 0.3 } else { 0.05 };
        b.tick(true, rms, false, false);
    }
    assert!(b.tick(true, 0.45, true, false).is_none());
    assert!(
        b.tick(true, 0.45, true, false).is_none(),
        "0.45 is over the mean plus two spreads times 1.8 (0.34) but under the quantile times 1.8 (0.54)"
    );
    let mut b = Barge::new(barge_cfg(200));
    for i in 0..45 {
        b.tick(true, if i % 11 == 5 { 0.3 } else { 0.05 }, false, false);
    }
    b.tick(true, 0.6, true, false);
    assert_eq!(b.tick(true, 0.6, true, false), Some("over"), "over the quantile: a voice");
}

/// The bar of before, kept to compare by the metrics: the mean of the echo plus `sigma` spreads lets the same voice
/// in that the quantile keeps out.
#[test]
fn the_echo_bar_of_before_is_its_mean_plus_sigma_spreads() {
    let mut b = Barge::new(BargeCfg { bar: Bar::MeanSigma { sigma: 2.0 }, ..barge_cfg(200) });
    for i in 0..45 {
        b.tick(true, if i % 11 == 5 { 0.3 } else { 0.05 }, false, false);
    }
    b.tick(true, 0.45, true, false);
    assert_eq!(b.tick(true, 0.45, true, false), Some("over"), "over 1.8 times the mean plus two spreads (0.34)");
}

#[test]
fn the_times_of_a_cut_in_are_seconds_of_the_config() {
    let mut b = Barge::new(BargeCfg { held_s: 0.4, ..barge_cfg(200) });
    for _ in 0..30 {
        b.tick(true, 0.05, true, false);
    }
    assert!(b.tick(true, 0.07, true, false).is_none(), "0.2 s of a held voice");
    assert_eq!(b.tick(true, 0.07, true, false), Some("held"), "0.4 s: held long enough");
    let mut b = Barge::new(BargeCfg { held_ratio: 1.5, ..barge_cfg(200) });
    for _ in 0..30 {
        b.tick(true, 0.05, true, false);
    }
    for _ in 0..10 {
        assert!(b.tick(true, 0.07, true, false).is_none(), "1.4 times the echo is under a held ratio of 1.5");
    }
}

#[test]
fn a_shorter_tick_cuts_in_three_times_sooner_and_keeps_the_seconds_of_the_rest() {
    let mut b = Barge::new(barge_cfg(67));
    for _ in 0..30 {
        assert!(b.tick(true, 0.05, true, false).is_none(), "the tutor's own echo");
    }
    assert!(b.tick(true, 0.2, true, false).is_none(), "one tick is a knock");
    assert_eq!(b.tick(true, 0.2, true, false), Some("over"), "two ticks of 67 ms: about 130 ms");
    let mut b = Barge::new(barge_cfg(67));
    for _ in 0..30 {
        b.tick(true, 0.05, true, false);
    }
    for _ in 0..11 {
        assert!(b.tick(true, 0.07, true, false).is_none(), "a held voice still needs most of a second");
    }
    assert_eq!(b.tick(true, 0.07, true, false), Some("held"));
}

#[test]
fn a_loud_voice_that_is_not_mine_does_not_cut_in_and_is_taken_for_noise() {
    let mut b = barge();
    for _ in 0..10 {
        b.tick(true, 0.05, true, false);
    }
    b.tick(true, 0.2, true, false);
    assert_eq!(b.tick(true, 0.2, true, false), Some("over"), "loud enough: a candidate");
    assert!(!b.confirm(Some(0.1)), "a film, a voice in the room: not mine");
    assert!(!b.cut(), "the tutor goes on");
    assert!(b.tick(true, 0.2, true, false).is_none(), "the count starts again, the net is not asked each tick");
    assert_eq!(b.tick(true, 0.2, true, false), Some("over"));
}

#[test]
fn a_loud_voice_that_is_mine_cuts_in() {
    let mut b = barge();
    assert_eq!(b.tick(true, 0.0, true, true), Some("early"));
    assert!(b.confirm(Some(0.6)));
    assert!(b.cut());
}

#[test]
fn without_a_verdict_of_the_net_every_loud_voice_is_mine() {
    // the check is off in the menu, or the phrase is too short to print
    let mut b = barge();
    assert_eq!(b.tick(true, 0.0, true, true), Some("early"));
    assert!(b.confirm(None));
    assert!(b.cut());
}

#[test]
fn the_echo_teaches_the_threshold_and_my_voice_over_it_cuts_in() {
    let mut b = barge();
    for _ in 0..10 {
        assert!(b.tick(true, 0.05, true, false).is_none(), "the tutor's own echo");
    }
    assert!(b.tick(true, 0.2, true, false).is_none(), "one tick is not enough: a knock");
    assert_eq!(b.tick(true, 0.2, true, false), Some("over"));
}

#[test]
fn a_clear_voice_can_cut_in_before_the_first_reply_has_a_full_echo_history() {
    let cfg = BargeCfg {
        bar: Bar::MeanSigma { sigma: 2.0 },
        min_rms: 0.01,
        ratio: 1.05,
        ..barge_cfg(67)
    };
    let mut b = Barge::new(cfg);
    let quiet_echo = 0.005;
    let clear_voice = 0.066;
    for _ in 0..cfg.over_ticks {
        assert_eq!(b.tick(true, quiet_echo, false, false), None);
    }
    for _ in 1..cfg.over_ticks {
        assert_eq!(b.tick(true, clear_voice, true, false), None);
    }
    assert_eq!(
        b.tick(true, clear_voice, true, false),
        Some("over"),
        "a clear voice should cut in before the echo history fills"
    );
}

#[test]
fn early_echo_and_a_single_knock_do_not_cut_in_on_a_noisy_microphone() {
    let mut b = Barge::new(barge_cfg(32));
    b.set_floor(0.08);
    for (rms, voiced) in [(0.02, false), (0.06, true), (0.06, true), (0.2, true), (0.02, false)] {
        assert_eq!(b.tick(true, rms, voiced, false), None);
    }
    assert!(!b.cut());
}

#[test]
fn not_louder_than_the_echo_is_not_me() {
    let mut b = barge();
    for _ in 0..10 {
        b.tick(true, 0.05, true, false);
    }
    for _ in 0..8 {
        assert!(b.tick(true, 0.06, true, false).is_none());
    }
}

#[test]
fn a_voice_a_little_louder_than_the_echo_held_for_most_of_a_second_cuts_in() {
    // the reply is fully made and its sentences play back to back: no gap to cut in at
    let mut b = barge();
    for _ in 0..10 {
        b.tick(true, 0.05, true, false);
    }
    for _ in 0..3 {
        assert!(b.tick(true, 0.07, true, false).is_none(), "a short loud bit is not enough");
    }
    assert_eq!(b.tick(true, 0.07, true, false), Some("held"));
}

#[test]
fn already_talking_when_it_began_gives_way_at_once() {
    let mut b = barge();
    assert_eq!(b.tick(true, 0.0, true, true), Some("early"));
}

#[test]
fn between_sentences_any_voice_is_mine() {
    let mut b = barge();
    for _ in 0..10 {
        b.tick(true, 0.05, true, false);
    }
    for _ in 0..3 {
        assert!(b.tick(false, 0.0, false, false).is_none(), "the room still rings for a moment");
    }
    b.tick(false, 0.06, true, false);
    assert_eq!(b.tick(false, 0.06, true, false), Some("gap"));
}

#[test]
fn once_cut_in_it_stays_cut_until_the_tutor_is_silent() {
    let mut b = barge();
    assert!(b.tick(true, 0.0, true, true).is_some());
    assert!(b.tick(true, 0.0, true, true).is_none());
    b.silent();
    assert!(b.tick(true, 0.0, true, true).is_some());
}

// ------------------------------------------------------------------ is the phrase mine

/// The settings the tests were written for: the standard config of 2026-11-21.
fn floor_cfg() -> FloorCfg {
    FloorCfg { rel: 0.3, window: 10, min_phrases: 5, kept: 50 }
}

const ECHO: EchoMatch = EchoMatch { min_words: 3, share: 0.6 };

#[test]
fn everything_passes_until_five_phrases_are_known() {
    let f = VoiceFloor::new(floor_cfg(), vec![0.1; 4]);
    assert_eq!(f.floor(), 0.0);
    let f = VoiceFloor::new(FloorCfg { min_phrases: 3, ..floor_cfg() }, vec![0.1; 4]);
    assert!(f.floor() > 0.0, "three known phrases are enough when the config says three");
}

#[test]
fn a_film_much_quieter_than_me_is_cut_and_the_floor_follows_me_down() {
    let mut f = VoiceFloor::new(floor_cfg(), vec![0.1; 10]);
    assert!((f.floor() - 0.03).abs() < 1e-9);
    for _ in 0..10 {
        f.remember(0.02);
    }
    assert!(f.floor() < 0.01);
    let mut f = VoiceFloor::new(FloorCfg { kept: 20, ..floor_cfg() }, vec![]);
    for _ in 0..30 {
        f.remember(0.1);
    }
    assert_eq!(f.levels().len(), 20, "only the last `kept` levels are kept");
}

#[test]
fn the_level_is_the_second_loudest_tenth() {
    let mut audio = vec![0.0f32; 16000];
    audio[..1600].fill(0.9); // a knock
    audio[3200..4800].fill(0.2);
    audio[8000..9600].fill(0.1);
    assert!((voice_level(&audio, 0.1) - 0.2).abs() < 1e-6);
    assert_eq!(voice_level(&[0.5; 1000], 0.1), 0.0, "too short to tell");
}

#[test]
fn a_phrase_made_of_what_the_tutor_just_said_is_its_echo() {
    let said = ["Здесь берётся корень из среднего квадрата."];
    assert!(is_echo("берётся корень из среднего", &said, &ECHO));
    assert!(!is_echo("почему корень, а не среднее?", &said, &ECHO));
    assert!(!is_echo("корень квадрата", &said, &ECHO), "too short to judge");
    assert!(is_echo("среднего квадрата", &said, &EchoMatch { min_words: 2, ..ECHO }), "two words are enough when the config says two");
}

/// Closing the microphone ends the phrase: what was said goes out, even with no pause after it (2026-11-19: the
/// phrase was thrown away, and in a noisy room, where the detector never hears a pause, nothing was ever sent).
#[test]
fn closing_the_microphone_mid_phrase_sends_what_was_said() {
    let mut e = Endpointer::new(pauses());
    e.tick(0.2, true);
    e.tick(1.0, true); // still speaking, or noise taken for voice: no pause at all
    let (id, from, to) = match e.finish(1.0).as_slice() {
        [Event::Transcribe { id, from, to }] => (*id, *from, *to),
        other => panic!("expected one recognition request, got {other:?}"),
    };
    assert!(from < 0.2 && to == 1.0, "the whole phrase with its preroll: {from}..{to}");
    let out = e.transcribed(1.3, id, "открой заметку".into());
    assert!(matches!(out.as_slice(), [Event::Send { text, to, .. }] if text == "открой заметку" && *to == 1.0), "{out:?}");
    assert!(!e.in_phrase());
}

#[test]
fn closing_the_microphone_sends_a_held_phrase_at_once() {
    let mut e = Endpointer::new(pauses());
    let evs = run(&mut e, &speech_then_silence(5, 3), "и потом", false); // unfinished: held, waiting for turn_wait_ms
    assert!(sent(&evs).is_empty() && e.holding());
    let out = e.finish(2.0);
    assert!(matches!(out.as_slice(), [Event::Send { text, .. }] if text == "и потом"), "{out:?}");
}

#[test]
fn closing_the_microphone_in_silence_sends_nothing() {
    let mut e = Endpointer::new(pauses());
    e.tick(0.2, false);
    assert!(e.finish(0.4).is_empty());
}

// ------------------------------------------------------------------ the silence of this microphone

/// The level of silence is measured on this microphone, not chosen on the author's: the (1 - false_alarm) quantile
/// of the ticks heard while nobody speaks, over the last `window` of them.
#[test]
fn the_floor_of_silence_is_the_quantile_of_the_quiet_ticks_of_this_microphone() {
    let mut s = Silence::new(0.023, 20);
    assert_eq!(s.floor(), None, "nothing heard yet: no floor");
    for i in 0..20 {
        s.heard(if i == 7 { 0.02 } else { 0.004 });
    }
    assert_eq!(s.floor(), Some(0.02), "a window of 20 cannot tell a tail of 2.3 %: its loudest tick");
    for _ in 0..20 {
        s.heard(0.03); // a louder room: the window follows it
    }
    assert_eq!(s.floor(), Some(0.03));
}

#[test]
fn a_cut_in_must_rise_over_the_silence_measured_not_over_a_fixed_level() {
    let mut b = Barge::new(BargeCfg { min_rms: 0.0, ..barge_cfg(200) });
    b.set_floor(0.1); // a noisy room
    for _ in 0..30 {
        b.tick(true, 0.01, false, false); // a quiet echo
    }
    b.tick(true, 0.08, true, false);
    assert!(b.tick(true, 0.08, true, false).is_none(), "over the echo but under the noise of the room");
    b.tick(true, 0.15, true, false);
    assert_eq!(b.tick(true, 0.15, true, false), Some("over"));
}
