//! A click on Daimo's shortcut opens its chat (the person, 2026-12-06): the launcher starts Daimo with `--chat`, or,
//! when it runs already, asks it through the event of trayui::open_chat. Logon starts it without a window.

/// Whether this start came from a shortcut, which opens the chat at once.
pub fn chat_at_start(args: &[String]) -> bool {
    args.iter().any(|a| a == "--chat")
}

/// The running Daimo opens its chat on each click of a shortcut. False when Windows gave no event.
pub fn listen() -> bool {
    trayui::open_chat::listen(trayui::open_chat::EVENT, crate::ui::open_main)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_from_a_shortcut_opens_the_chat_and_one_at_logon_does_not() {
        assert!(chat_at_start(&["--chat".to_string()]), "a shortcut");
        assert!(!chat_at_start(&[]), "logon");
        assert!(!chat_at_start(&["--silent".to_string()]));
    }
}
