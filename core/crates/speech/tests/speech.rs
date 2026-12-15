//! The behaviour of brains/base.py (_filter, _marker, _speak_pieces) and common.Chunker, as scenarios.

use speech::{Action, Chunker, Cut, Marker, MarkerFilter, Out, Piece, Reply};

#[test]
fn demo_does_not_repeat_the_same_commentary_as_a_final_answer() {
    let mut r = Reply::synchronised();
    let mut out = r.feed("[[goto: a.py:54-55]] Here, RoPE rotates Q and K before attention. ", false);
    out.extend(r.finish());
    out.extend(r.feed("[[goto: a.py:54-55]] Here, RoPE rotates Q and K before attention. ", true));
    out.extend(r.finish());
    assert_eq!(out.iter().filter(|o| matches!(o, Out::Say { .. })).count(), 1);
}

#[test]
fn synchronised_reply_waits_for_speech_even_for_its_first_marker() {
    let mut r = Reply::synchronised();
    let mut out = r.feed("[[goto: a.py:54-55]]\nHere, Q and K rotate. ", false);
    out.extend(r.finish());
    assert!(acts(&out).is_empty());
    let spoken: Vec<_> =
        out.iter().filter_map(|o| if let Out::Say { text, cues } = o { Some((text, cues)) } else { None }).collect();
    assert!(spoken
        .iter()
        .any(|(text, cues)| text.contains("Here") && cues.contains(&Action::Goto("a.py:54-55".into()))));
    assert!(!spoken.iter().any(|(text, cues)| text.trim().is_empty() && !cues.is_empty()));
}

#[test]
fn synchronised_reply_keeps_one_sentence_in_one_tts_request() {
    let mut r = Reply::synchronised();
    assert!(r.feed("These coordinates, which identify the token position", false).is_empty());
    let mut out = r.feed(", determine the rotation. ", false);
    out.extend(r.finish());
    assert_eq!(out.iter().filter(|o| matches!(o, Out::Say { .. })).count(), 1);
}

#[test]
fn synchronised_demo_does_not_queue_an_unbounded_lecture() {
    let mut r = Reply::synchronised();
    let mut out =
        r.feed("First short sentence. Second short sentence. Third short sentence. Fourth unwanted sentence. ", false);
    out.extend(r.finish());
    assert_eq!(out.iter().filter(|o| matches!(o, Out::Say { .. })).count(), 3);
}

fn texts(pieces: &[Piece]) -> String {
    pieces.iter().filter_map(|p| if let Piece::Text(t) = p { Some(t.as_str()) } else { None }).collect()
}

// ------------------------------------------------------------------ chunker

#[test]
fn a_sentence_goes_once_the_next_one_begins() {
    let mut c = Chunker::new();
    assert_eq!(c.feed("Это первое предложение. Второе"), vec!["Это первое предложение. "]);
    assert_eq!(c.flush(), vec!["Второе"]);
}

#[test]
fn an_end_at_the_very_end_waits_it_may_be_a_number() {
    let mut c = Chunker::new();
    assert!(c.feed("Возьми версию номер 3.").is_empty());
    assert_eq!(c.feed("5 и запусти. "), vec!["Возьми версию номер 3.5 и запусти. "]);
}

#[test]
fn a_short_sentence_is_glued_to_the_next() {
    let mut c = Chunker::new();
    assert_eq!(c.feed("Да. Это правильный ответ. Дальше"), vec!["Да. Это правильный ответ. "]);
}

#[test]
fn a_longer_minimum_glues_more_sentences_into_one_piece() {
    let text = "Это первое предложение. Второе предложение здесь. Третье";
    assert_eq!(Chunker::new().feed(text), vec!["Это первое предложение. ", "Второе предложение здесь. "]);
    let mut c = Chunker::with_min_len(40);
    assert_eq!(c.feed(text), vec!["Это первое предложение. Второе предложение здесь. "]);
    assert_eq!(c.flush(), vec!["Третье"]);
}

#[test]
fn a_reply_takes_its_minimum_from_the_caller() {
    let mut r = Reply::new().min_len(40);
    let mut out = r.feed("Это первое предложение. Второе предложение здесь. Третье. ", true);
    out.extend(r.finish());
    let says: Vec<_> = out.iter().filter(|o| matches!(o, Out::Say { .. })).collect();
    assert_eq!(says.len(), 2, "{says:?}");
}

#[test]
fn a_new_line_cuts_even_a_short_piece() {
    let mut c = Chunker::new();
    assert_eq!(c.feed("Да\nНет"), vec!["Да\n"]);
}

#[test]
fn the_first_piece_goes_at_its_first_comma() {
    let mut c = Chunker::new();
    assert_eq!(c.feed("Здесь матрица поворота, а потом проверь"), vec!["Здесь матрица поворота, "]);
    // only the first piece: later commas wait for the end of the sentence
    assert!(c.feed(" размерность, и ещё раз форму тензора").is_empty());
}

#[test]
fn the_first_piece_can_go_after_its_first_words() {
    let mut c = Chunker::new();
    c.set_first_words(3);
    // the third word is complete only once the space after it has come
    assert!(c.feed("Давай посмотрим на").is_empty());
    assert_eq!(c.feed(" эту формулу"), vec!["Давай посмотрим на "]);
    // only the first piece: the rest waits for its sentence end
    assert!(c.feed(" ещё раз и потом дальше").is_empty());
}

#[test]
fn the_first_comma_can_cut_a_one_word_opening() {
    let mut c = Chunker::new();
    c.set_first_comma_min(1);
    assert!(c.feed("Да,").is_empty(), "the comma is complete only with the space after it");
    assert_eq!(c.feed(" это верно, потому что"), vec!["Да, "]);
    // only the first piece: later commas wait
    assert!(c.feed(" всё сходится, да").is_empty());
}

#[test]
fn a_sentence_end_before_the_first_words_cuts_as_before() {
    let mut c = Chunker::new();
    c.set_first_words(8);
    assert_eq!(c.feed("Да, это верно. Теперь"), vec!["Да, это верно. "]);
}

#[test]
fn no_first_words_means_the_comma_rule_as_before() {
    let mut c = Chunker::new();
    c.set_first_words(0);
    assert!(c.feed("Давай посмотрим на эту формулу").is_empty());
}

#[test]
fn a_comma_too_early_does_not_cut() {
    let mut c = Chunker::new();
    assert!(c.feed("Хорошо, давай посмотрим на эту формулу ещё раз").is_empty());
}

#[test]
fn closing_quotes_stay_with_their_sentence() {
    let mut c = Chunker::new();
    assert_eq!(c.feed("Он сказал «это ядро». Потом"), vec!["Он сказал «это ядро». "]);
}

#[test]
fn flush_starts_the_next_reply_fresh() {
    let mut c = Chunker::new();
    c.feed("Первый ответ, короткий");
    c.flush();
    assert_eq!(c.feed("Здесь матрица поворота, а потом проверь"), vec!["Здесь матрица поворота, "]);
    assert!(c.flush().len() == 1 && c.flush().is_empty());
}

// ------------------------------------------------------------------ markers

#[test]
fn a_marker_is_an_action_not_speech() {
    let mut f = MarkerFilter::new();
    let out = f.feed("Смотри [[open: Skills/RoPE.md#Definition]] сюда.");
    assert_eq!(texts(&out), "Смотри  сюда.");
    assert!(out.contains(&Piece::Marker(Marker::Action(Action::Open("Skills/RoPE.md#Definition".into())))));
}

#[test]
fn opening_the_next_tab_waits_for_its_own_explanation_in_everyday_mode() {
    let mut reply = Reply::new();
    let out = reply.feed("[[open: https://example.com/next]]", true);
    assert!(acts(&out).is_empty(), "do not replace the place still being explained");
    let mut out = reply.feed("Теперь следующая вкладка. ", true);
    out.extend(reply.finish());
    assert!(out.iter().any(|o| matches!(o, Out::Say { text, cues }
        if text.contains("следующая") && cues == &[Action::Open("https://example.com/next".into())])));
}

#[test]
fn a_marker_cut_by_the_deltas_is_put_together() {
    let mut f = MarkerFilter::new();
    let mut out = Vec::new();
    for d in ["Смотри [", "[go", "to: block.py:", "42]", "] здесь."] {
        out.extend(f.feed(d));
    }
    out.extend(f.flush());
    assert_eq!(texts(&out), "Смотри  здесь.");
    assert!(out.contains(&Piece::Marker(Marker::Action(Action::Goto("block.py:42".into())))));
}

#[test]
fn a_single_bracket_is_kept_back_then_spoken() {
    let mut f = MarkerFilter::new();
    assert_eq!(texts(&f.feed("массив [")), "массив ");
    assert_eq!(texts(&f.feed("0] первый")), "[0] первый");
}

#[test]
fn live_markers_with_their_cut() {
    let mut f = MarkerFilter::new();
    let out = f.feed("[[live: a fox walks]][[live new: winter forest]][[LIVE  Scene : a new shot]]");
    let acts: Vec<_> =
        out.into_iter().filter_map(|p| if let Piece::Marker(Marker::Action(a)) = p { Some(a) } else { None }).collect();
    assert_eq!(
        acts,
        vec![
            Action::Live { cut: Cut::Same, prompt: "a fox walks".into() },
            Action::Live { cut: Cut::New, prompt: "winter forest".into() },
            Action::Live { cut: Cut::Scene, prompt: "a new shot".into() },
        ]
    );
}

#[test]
fn connect_disconnect_and_complaints() {
    let mut f = MarkerFilter::new();
    let out = f.feed("[[connect: gmail]][[disconnect: premiere]][[complaint: noise]][[ cut off ]]");
    let marks: Vec<_> = out.into_iter().filter_map(|p| if let Piece::Marker(m) = p { Some(m) } else { None }).collect();
    assert_eq!(
        marks,
        vec![
            Marker::Connect { pack: "gmail".into(), on: true },
            Marker::Connect { pack: "premiere".into(), on: false },
            Marker::Complaint("noise".into()),
            Marker::Complaint("cut off".into()),
        ]
    );
}

#[test]
fn unsupported_commands_and_empty_targets_are_errors_not_silent_complaints() {
    for body in ["browser: https://example.com", "open:", "goto:   "] {
        let marker = Marker::parse(body).unwrap();
        assert!(matches!(marker, Marker::Action(_)), "{body}: {marker:?}");
        assert!(!matches!(marker, Marker::Action(Action::Open(_)) | Marker::Action(Action::Goto(_))),
            "an incomplete command must not reach navigation: {marker:?}");
    }
}

#[test]
fn an_unclosed_marker_is_refused_instead_of_executed_or_spoken() {
    let mut f = MarkerFilter::new();
    assert_eq!(texts(&f.feed("Отправляю [[live: a cup of te")), "Отправляю ");
    let rest = f.flush();
    assert!(matches!(&rest[..], [Piece::Marker(Marker::Action(Action::Invalid(why)))] if why.contains("unclosed")));
}

#[test]
fn an_empty_marker_is_nothing() {
    let mut f = MarkerFilter::new();
    assert_eq!(f.feed("a[[ ]]b"), vec![Piece::Text("a".into()), Piece::Text("b".into())]);
}

// ------------------------------------------------------------------ the reply as a whole

fn acts(out: &[Out]) -> Vec<Action> {
    out.iter().filter_map(|o| if let Out::Act(a) = o { Some(a.clone()) } else { None }).collect()
}

#[test]
fn the_action_goes_out_the_moment_its_brackets_close() {
    let mut r = Reply::new();
    let out = r.feed("[[live new: a red fox walks through the snow]]", false);
    assert_eq!(acts(&out), vec![Action::Live { cut: Cut::New, prompt: "a red fox walks through the snow".into() }]);
    // the speech after it does not hold it back, and it is not repeated
    let out = r.feed("Отправлено: лиса идёт по снегу. Лиса уже в кадре?", false);
    assert!(acts(&out).is_empty());
}

#[test]
fn live_goes_at_once_even_while_speaking() {
    let mut r = Reply::new();
    let out = r.feed("Сейчас отправлю. [[live: a cup]]", true);
    assert_eq!(acts(&out).len(), 1);
}

#[test]
fn a_goto_in_the_middle_waits_for_the_sentence_after_it() {
    let mut r = Reply::new();
    let mut out = r.feed("Сначала посмотри на нормализацию. [[goto: block.py:40]]", true);
    out.extend(r.feed("Здесь берётся корень из среднего квадрата. ", true));
    assert!(acts(&out).is_empty(), "shown with its sentence, not before");
    let said: Vec<_> = out
        .iter()
        .filter_map(|o| if let Out::Say { text, cues } = o { Some((text.clone(), cues.clone())) } else { None })
        .collect();
    assert_eq!(said.len(), 2);
    assert!(said[0].1.is_empty());
    assert_eq!(said[1].1, vec![Action::Goto("block.py:40".into())]);
    assert!(!said.iter().any(|(t, _)| t.contains('\u{e000}')), "the cue's number is not spoken");
}

#[test]
fn a_goto_first_in_a_quiet_reply_goes_at_once() {
    let mut r = Reply::new();
    let mut out = r.feed("[[goto: block.py:40]]Вот здесь. ", false);
    out.extend(r.finish());
    assert!(acts(&out).is_empty(), "navigation waits for its explanation's playback gate");
    assert!(out.iter().any(|o| matches!(o,Out::Say{cues,..} if cues==&[Action::Goto("block.py:40".into())])));
}

#[test]
fn a_goto_after_unspoken_words_of_the_same_delta_waits() {
    let mut r = Reply::new();
    let mut out = r.feed("Смотри [[goto: a.py:1]]", false);
    assert!(acts(&out).is_empty());
    out.extend(r.finish());
    let cues: Vec<_> =
        out.iter().filter_map(|o| if let Out::Say { cues, .. } = o { Some(cues.len()) } else { None }).collect();
    assert_eq!(cues.iter().sum::<usize>(), 1, "the waiting goto rides on the last piece");
}

#[test]
fn finish_speaks_the_rest_and_resets() {
    let mut r = Reply::new();
    let mut out = r.feed("Короткий хвост", false);
    out.extend(r.finish());
    assert!(matches!(out.last(), Some(Out::Say { text, .. }) if text == "Короткий хвост"));
    assert!(r.finish().is_empty());
}

#[test]
fn the_rest_of_a_reply_goes_whole_after_the_first_piece() {
    let mut c = Chunker::new();
    c.set_whole(true);
    assert_eq!(c.feed("Здесь матрица поворота, а потом проверь"), vec!["Здесь матрица поворота, "]);
    // sentences after the first piece are held: one request for the rest
    assert!(c.feed(" размерность. Потом ещё раз форму тензора. И третье предложение.").is_empty());
    assert_eq!(c.flush(), vec!["а потом проверь размерность. Потом ещё раз форму тензора. И третье предложение."]);
}

#[test]
fn a_very_long_rest_is_cut_at_a_sentence_end() {
    let mut c = Chunker::new();
    c.set_whole(true);
    assert_eq!(c.feed("Здесь матрица поворота, а потом проверь"), vec!["Здесь матрица поворота, "]);
    let sentence = "Это довольно длинное предложение про то, как устроена проверка формы тензора. ";
    let mut got = Vec::new();
    for _ in 0..8 {
        got.extend(c.feed(sentence));
    }
    assert!(!got.is_empty(), "a long rest is not held until the end");
    assert!(got.iter().all(|p| p.trim_end().ends_with('.')), "cut at a sentence end: {got:?}");
}

#[test]
fn the_default_still_speaks_sentence_by_sentence() {
    let mut c = Chunker::new();
    let mut got = c.feed("Здесь матрица поворота, а потом проверь размерность тензора. Потом ещё раз форму тензора и все оси. ");
    got.extend(c.flush());
    assert!(got.len() >= 2, "pieces: {got:?}");
}

#[test]
fn a_reply_speaks_its_first_piece_then_the_rest_whole() {
    let mut r = Reply::new().rest_whole(true);
    let mut out = r.feed("Здесь матрица поворота, а потом проверь ", false);
    out.extend(r.feed("размерность. Потом ещё раз форму тензора. ", false));
    out.extend(r.finish());
    let said: Vec<_> = out.iter().filter_map(|o| if let Out::Say { text, .. } = o { Some(text.as_str()) } else { None }).collect();
    assert_eq!(said, vec!["Здесь матрица поворота, ", "а потом проверь размерность. Потом ещё раз форму тензора. "]);
}

#[test]
fn the_rest_gathers_while_the_speaker_talks_and_goes_out_when_it_runs_dry() {
    let mut r = Reply::new().rest_whole(true);
    let mut out = r.feed("Здесь матрица поворота, а потом проверь ", false);
    // the speaker is busy: two sentences gather
    out.extend(r.feed("размерность. Потом ещё раз форму тензора. ", true));
    let said = |out: &[Out]| -> Vec<String> { out.iter().filter_map(|o| if let Out::Say { text, .. } = o { Some(text.clone()) } else { None }).collect() };
    assert_eq!(said(&out), vec!["Здесь матрица поворота, "]);
    // it ran dry: the gathered text goes out whole, the unfinished tail stays
    let mut out = r.feed("Ещё одно предложение. А это ещё не", false);
    assert_eq!(said(&out), vec!["а потом проверь размерность. Потом ещё раз форму тензора. Ещё одно предложение. "]);
    out = r.finish();
    assert_eq!(said(&out), vec!["А это ещё не"]);
}

#[test]
fn a_window_command_carries_its_title_and_place() {
    let marker = Marker::parse("window: Obsidian | 960,0 960x1040").unwrap();
    assert_eq!(marker, Marker::Action(Action::Window("Obsidian | 960,0 960x1040".into())));
    assert!(matches!(Marker::parse("window:").unwrap(), Marker::Action(Action::Invalid(_))));
}

#[test]
fn settings_help_handles_both_spellings_and_malformed_settings() {
    let help = Marker::Set { key: "help".into(), value: String::new(), show: None };
    assert_eq!(Marker::parse("set: help"), Some(help.clone()));
    assert_eq!(Marker::parse("set help"), Some(help));
    assert_eq!(Marker::parse("set:"), Some(Marker::Set { key: "help".into(), value: "invalid".into(), show: None }));
    assert_eq!(Marker::parse("set: a b"), Some(Marker::Set { key: "help".into(), value: "invalid".into(), show: None }));
}

/// `[[set: COMPONENT]]` without a value asks for that component: its keys, values now and allowed values come back.
#[test]
fn a_setting_without_a_value_asks_for_its_component() {
    assert_eq!(Marker::parse("set: mouth"), Some(Marker::Set { key: "mouth".into(), value: String::new(), show: None }));
    assert_eq!(Marker::parse("set: Assistant "), Some(Marker::Set { key: "assistant".into(), value: String::new(), show: None }));
    assert_eq!(Marker::parse("set: volume_percent"), Some(Marker::Set { key: "volume_percent".into(), value: String::new(), show: None }));
}

#[test]
fn a_setting_keeps_its_last_letters_and_takes_spaces_around_the_word() {
    // the pattern had lost its backslashes: «s*» cut every trailing s of the value («numbers» became «number»)
    assert_eq!(Marker::parse("set: share = numbers"), Some(Marker::Set { key: "share".into(), value: "numbers".into(), show: None }));
    assert_eq!(Marker::parse("  set : check = cursor | fixed | windows"), Some(Marker::Set { key: "check".into(), value: "cursor | fixed | windows".into(), show: None }));
    assert_eq!(Marker::parse("mode: assistants"), Some(Marker::Set { key: "mode".into(), value: "assistants".into(), show: None }));
}

/// The tool grammar (2026-11-27, replaced exec): `[[NAME: ARGS]]` names a tool of Daimo's one tool list, the core
/// checks the name and the arguments against the same schema the API gets.
#[test]
fn a_tool_marker_names_its_tool_and_keeps_its_arguments() {
    let tool = |name: &str, arg: &str| Some(Marker::Action(Action::Tool { name: name.into(), arg: arg.into(), show: None }));
    assert_eq!(Marker::parse("run: Get-ChildItem D:/Notes | Select -First 3"), tool("run", "Get-ChildItem D:/Notes | Select -First 3"));
    assert_eq!(Marker::parse("read: src/a.rs | 10 | 5"), tool("read", "src/a.rs | 10 | 5"));
    assert_eq!(Marker::parse("exec: Get-Date"), tool("exec", "Get-Date"), "exec is no command of its own any more: the core refuses the name");
    assert_eq!(Marker::parse("run:"), Some(Marker::Action(Action::Invalid("run: missing argument".into()))));
}

#[test]
fn a_bare_wait_is_silence_not_a_complaint() {
    // the answer to a phrase not meant for Daimo (2026-11-26): nothing spoken, no pause after
    for t in ["wait", " WAIT ", "Wait"] {
        assert_eq!(Marker::parse(t), Some(Marker::Action(Action::Wait("0".into()))), "{t:?}");
    }
    assert_eq!(Marker::parse("wait: 1.5"), Some(Marker::Action(Action::Wait("1.5".into()))), "the timed pause stays");
}


#[test]
fn hint_accepts_a_shared_frame_an_optional_duration_markdown_and_buttons() {
    use speech::{Action, Marker};
    let parse = |text| Marker::parse(text);
    assert!(matches!(parse("hint @ bottom 2.5 s: **Проверка** | Дальше | К ассистенту"),
        Some(Marker::Action(Action::Hint(h))) if h.frame.as_deref() == Some("bottom")
            && h.duration == Some(std::time::Duration::from_millis(2500))
            && h.text == "**Проверка**" && h.buttons == ["Дальше", "К ассистенту"]));
    assert!(matches!(parse("hint 2s: Готово | ОК"),
        Some(Marker::Action(Action::Hint(h))) if h.frame.is_none() && h.duration.is_some()));
    assert!(matches!(parse("hint @ 0,0 300x200: Здесь | ОК"),
        Some(Marker::Action(Action::Hint(h))) if h.frame.as_deref() == Some("0,0 300x200") && h.duration.is_none()));
    assert!(matches!(parse("hint: Как тебя зовут?"),
        Some(Marker::Action(Action::Hint(h))) if h.buttons.is_empty() && h.text == "Как тебя зовут?"));
    assert!(matches!(parse("hint: Готово |"), Some(Marker::Action(Action::Invalid(_)))));
    assert!(matches!(parse("hint -2s: Готово | ОК"), Some(Marker::Action(Action::Invalid(_)))));
}

#[test]
fn look_is_a_silent_action_with_no_arguments() {
    use speech::{Action, Marker};
    assert_eq!(Marker::parse(" LOOK "), Some(Marker::Action(Action::Look)));
    assert!(matches!(Marker::parse("look: image"), Some(Marker::Action(Action::Invalid(_)))));
}


#[test]
fn timed_wait_gates_the_following_speech_but_bare_wait_stays_silent() {
    use speech::{Action, Out, Reply};
    let mut reply = Reply::default();
    let mut out = reply.feed("[[wait: 1.5]] Waited.", false);
    out.extend(reply.finish());
    assert!(matches!(out.as_slice(), [Out::Say { text, cues }]
        if text.trim() == "Waited." && cues == &[Action::Wait("1.5".into())]));
}

/// A hint comes in its place among the speech: after the goto before it is ready, never before the window it explains.
#[test]
fn a_hint_waits_its_turn_after_the_goto_before_it() {
    let mut r = Reply::new();
    let mut out = r.feed("[[goto: obsidian | V | n.md:3]][[hint: Суть | Далее]] Смотри сюда.", false);
    out.extend(r.finish());
    let cues: Vec<_> = out.iter().filter_map(|o| if let Out::Say { cues, .. } = o { Some(cues.clone()) } else { None }).flatten().collect();
    assert!(matches!(cues.as_slice(), [Action::Goto(_), Action::Hint(_)]), "{out:?}");
    assert!(!out.iter().any(|o| matches!(o, Out::Act(Action::Hint(_)))), "{out:?}");
}

/// `[[step: LABEL]]` (docs/command-grammar.md STEP): what follows it, up to the next step, is the step of the button
/// LABEL of the nearest hint above that has it; it is kept for that button, never played now.
#[test]
fn a_step_is_kept_for_the_button_of_the_nearest_hint_above() {
    let text = "[[goto: obsidian | V | n.md:15]][[hint: Первый | Дальше | Почему?]] Смотри.
        [[step: Дальше]][[goto: obsidian | V | n.md:63]][[hint: Второй | Дальше]] Группы.
        [[step: Дальше]][[hint: Третий | Понял]]
        [[step: Почему?]][[hint: Потому что поворот | Понял]]";
    let mut r = Reply::new();
    let mut out = r.feed(text, false);
    out.extend(r.finish());
    let said: String = out.iter().filter_map(|o| if let Out::Say { text, .. } = o { Some(text.as_str()) } else { None }).collect();
    assert_eq!(said.trim(), "Смотри.", "only the first step is played now: {out:?}");
    let first = out.iter().find_map(|o| match o {
        Out::Say { cues, .. } => cues.iter().find_map(|c| if let Action::Hint(h) = c { Some(h.id) } else { None }),
        _ => None,
    }).expect("the first hint is shown");
    let steps: Vec<_> = out.iter().filter_map(|o| if let Out::Step { hint, label, body, hints } = o { Some((*hint, label.as_str(), body.as_str(), hints.clone())) } else { None }).collect();
    assert_eq!(steps.len(), 3, "{out:?}");
    assert_eq!((steps[0].0, steps[0].1), (first, "Дальше"));
    assert!(steps[0].2.contains("[[goto: obsidian | V | n.md:63]]") && steps[0].2.contains("Группы."), "{:?}", steps[0]);
    assert_eq!(steps[1].0, steps[0].3[0], "the second Дальше belongs to the hint inside the first step");
    assert_eq!((steps[2].0, steps[2].1), (first, "Почему?"), "Почему? belongs to the first hint, the only one that has it");
}

/// A step that no hint above names is refused, and its words are not spoken.
#[test]
fn a_step_without_its_button_is_refused() {
    let mut r = Reply::new();
    let mut out = r.feed("Привет. [[step: Дальше]] лишнее", false);
    out.extend(r.finish());
    assert!(out.iter().any(|o| matches!(o, Out::Act(Action::Invalid(_)))), "{out:?}");
    assert!(!out.iter().any(|o| matches!(o, Out::Say { text, .. } if text.contains("лишнее"))), "{out:?}");
}

/// A kept step played later gives its hints the numbers they were kept under, so its own steps still find them.
#[test]
fn a_replayed_step_keeps_the_numbers_of_its_hints() {
    let mut r = Reply::replaying(vec![41]);
    let mut out = r.feed("[[hint: Второй | Дальше]] Группы.", false);
    out.extend(r.finish());
    assert!(out.iter().any(|o| matches!(o, Out::Say { cues, .. } if cues.iter().any(|c| matches!(c, Action::Hint(h) if h.id == 41)))), "{out:?}");
}

/// The author (2026-12-03): no time of a card is a constant of Daimo, the model writes it, as for a hint. A setting
/// and a tool take `N s` after their name: `[[set 4s: speed = +55]]`, `[[remember 4s: …]]`. No time, no card.
#[test]
fn a_setting_and_a_tool_take_the_time_of_their_card_as_a_hint_does() {
    use std::time::Duration;
    let four = Some(Duration::from_secs(4));
    assert_eq!(Marker::parse("set 4s: speed = +55"), Some(Marker::Set { key: "speed".into(), value: "+55".into(), show: four }));
    assert_eq!(Marker::parse("set 2.5 s: share = numbers"), Some(Marker::Set { key: "share".into(), value: "numbers".into(), show: Some(Duration::from_millis(2500)) }));
    assert_eq!(Marker::parse("set: speed = +55"), Some(Marker::Set { key: "speed".into(), value: "+55".into(), show: None }), "no time, no card");
    assert_eq!(Marker::parse("remember 4s: memory/habits.md | | - tea at nine | asked"),
        Some(Marker::Action(Action::Tool { name: "remember".into(), arg: "memory/habits.md | | - tea at nine | asked".into(), show: four })));
    assert_eq!(Marker::parse("remember: memory/habits.md | | - tea | asked"),
        Some(Marker::Action(Action::Tool { name: "remember".into(), arg: "memory/habits.md | | - tea | asked".into(), show: None })));
    assert_eq!(Marker::parse("set 0s: speed = +55"), Some(Marker::Set { key: "speed".into(), value: "+55".into(), show: None }), "zero: no card");
}
