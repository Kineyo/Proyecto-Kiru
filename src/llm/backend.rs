use serde::{Deserialize, Serialize};
use std::future::Future;
use std::pin::Pin;
use tokio_util::sync::CancellationToken;

use crate::core::protocol::LlmStatus;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, Copy)]
pub struct SamplingOptions {
    pub temperature: f32,
    pub top_p: f32,
    pub top_k: u32,
    pub repeat_penalty: f32,
}

impl Default for SamplingOptions {
    fn default() -> Self {
        Self {
            temperature: 0.2,
            top_p: 0.9,
            top_k: 40,
            repeat_penalty: 1.1,
        }
    }
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Abstracción del motor de inferencia (actualmente `LlamaClient` sobre `llama-server`;
/// preparada para un backend embebido `llama-cpp-2` en el futuro).
pub trait LlmBackend: Send + Sync {
    fn health(&self) -> BoxFuture<'_, LlmStatus>;

    fn stream_chat<'a>(
        &'a self,
        messages: Vec<ChatMessage>,
        opts: SamplingOptions,
        cancel: CancellationToken,
        on_token: Box<dyn FnMut(&str) + Send + 'a>,
    ) -> BoxFuture<'a, Result<String, String>>;
}
