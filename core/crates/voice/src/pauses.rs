//! The pauses after marks, in milliseconds at normal speed (config.json `pauses_ms`). The same table makes the pauses
//! inside a piece (the local voice puts silence after a mark) and between pieces (the speaker waits it out, even when
//! the next piece is ready sooner). Until the config sets it, there are no pauses.

use std::collections::HashMap;
use std::sync::RwLock;

static TABLE: RwLock<Option<HashMap<char, u32>>> = RwLock::new(None);

/// The table from config.json: a mark and its pause.
pub fn set(table: impl IntoIterator<Item = (char, u32)>) {
    *TABLE.write().unwrap() = Some(table.into_iter().collect());
}

/// The pause after this mark; 0 for any other character.
pub fn after(mark: char) -> u32 {
    TABLE.read().unwrap().as_ref().and_then(|t| t.get(&mark).copied()).unwrap_or(0)
}

/// The pause a piece of text ends with: that of its last mark, spaces aside.
pub fn after_text(text: &str) -> u32 {
    text.trim_end().chars().last().map_or(0, after)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_ends_with_the_pause_of_its_last_mark() {
        set([(',', 220), ('.', 400)]);
        assert_eq!(after_text("Здесь матрица поворота, "), 220);
        assert_eq!(after_text("Потом форма тензора."), 400);
        assert_eq!(after_text("без знака"), 0);
    }
}
