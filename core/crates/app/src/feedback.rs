//! The tester's opinion, asked by voice: a short interview the model leads (the first question about how the tutor
//! feels overall, then a few built from the answers and from today's journal), written to memory/feedback and sent
//! to the author with the journals (upload.rs). Begun from the menu («Оставить отзыв»), at any time.

/// The note that starts the interview: the model speaks first and writes the answers when it ends.
pub fn message(dir: &str, today: &str) -> String {
    format!(
        "[Feedback interview for the author of the tutor: I chose «leave feedback». You speak first. Ask how the tutor \
         feels to me overall, then three to five short questions built from my answers and from what went wrong today \
         (cut replies, misheard phrases, slow answers). One question per turn. I may say «закончим» or «всё» at any time: \
         then stop asking. When it ends, write our talk into {dir}/feedback-{today}.md with Write, each of your \
         questions and my answer word for word (append if the file is there), thank me in one sentence and say it goes \
         to the author.]"
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_interview_asks_first_one_question_a_turn_stops_when_told_and_writes_the_file() {
        let m = super::message("C:/T/memory/feedback", "2026-11-24");
        assert!(m.contains("You speak first"));
        assert!(m.contains("One question per turn"));
        assert!(m.contains("закончим"), "not «хватит»: that word stops the voice before the model hears it");
        assert!(m.contains("C:/T/memory/feedback/feedback-2026-11-24.md"));
    }
}
