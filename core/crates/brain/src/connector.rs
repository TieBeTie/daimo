//! Common lifecycle for conversation providers.
use crate::{api::Api, claude::Claude, codex::Codex};
pub enum Connector {
    Claude(Claude),
    Codex(Codex),
    Api(Api),
}
impl Connector {
    pub fn alive(&mut self) -> bool {
        match self {
            Self::Claude(c) => c.alive(),
            Self::Codex(c) => c.alive(),
            Self::Api(c) => c.alive(),
        }
    }
    pub async fn send(&self, text: &str) -> Result<(), String> {
        match self {
            Self::Claude(c) => c.send(text).await.map_err(|e| e.to_string()),
            Self::Codex(c) => c.send(text).await,
            Self::Api(c) => c.send(text).await,
        }
    }
    pub async fn send_image(&self, text: &str, png_base64: &str) -> Result<(), String> {
        match self {
            Self::Claude(c) => c.send_image(text, png_base64).await.map_err(|e| e.to_string()),
            Self::Codex(c) => c.send_image(text, png_base64).await,
            Self::Api(c) => c.send_image(text, png_base64).await,
        }
    }

    pub async fn interrupt(&self) -> Result<(), String> {
        match self {
            Self::Claude(c) => c.interrupt().await.map_err(|e| e.to_string()),
            Self::Codex(c) => c.interrupt().await,
            Self::Api(c) => c.interrupt().await,
        }
    }
    pub async fn kill(self) {
        match self {
            Self::Claude(c) => c.kill().await,
            Self::Codex(c) => c.kill().await,
            Self::Api(c) => c.kill().await,
        }
    }
}
