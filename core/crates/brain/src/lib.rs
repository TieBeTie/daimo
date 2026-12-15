//! The model behind the tutor. [`protocol`] reads what `claude -p --output-format stream-json` prints, [`prompt`]
//! builds the system prompt and keeps the conversation that outlives a restart, [`claude`] runs the process.

pub mod api;
pub mod chats;
pub mod claude;
pub mod codex;
pub mod connector;
pub mod prompt;
pub mod protocol;
