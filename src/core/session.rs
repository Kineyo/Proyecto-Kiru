use tokio_util::sync::CancellationToken;

use crate::core::protocol::Mode;
use crate::llm::ChatMessage;

pub struct Session {
    pub history: Vec<ChatMessage>,
    pub mode: Mode,
    pub active_cancel: Option<CancellationToken>,
}

impl Session {
    pub fn new(initial_mode: Mode) -> Self {
        Self {
            history: Vec::new(),
            mode: initial_mode,
            active_cancel: None,
        }
    }

    pub fn clear(&mut self) {
        self.cancel_active();
        self.history.clear();
    }

    pub fn cancel_active(&mut self) {
        if let Some(tok) = self.active_cancel.take() {
            tok.cancel();
        }
    }

    pub fn start_generation(&mut self) -> CancellationToken {
        self.cancel_active();
        let tok = CancellationToken::new();
        self.active_cancel = Some(tok.clone());
        tok
    }

    pub fn finish_generation(&mut self) {
        self.active_cancel = None;
    }

    /// Devuelve un historial recortado por presupuesto aproximado de tokens (`chars / 4`),
    /// conservando siempre el último mensaje si está presente.
    pub fn build_prompt_messages(
        &self,
        system_prompt: String,
        current_user_content: String,
        ctx_size: usize,
        max_history: usize,
    ) -> Vec<ChatMessage> {
        let budget_tokens = ctx_size.saturating_sub(1536).max(512);
        let mut used_tokens = estimate_tokens(&system_prompt) + estimate_tokens(&current_user_content);

        let mut kept: Vec<ChatMessage> = Vec::new();
        for msg in self.history.iter().rev().take(max_history) {
            let cost = estimate_tokens(&msg.content) + 4;
            if used_tokens + cost > budget_tokens {
                break;
            }
            used_tokens += cost;
            kept.push(msg.clone());
        }
        kept.reverse();

        let mut out = Vec::with_capacity(kept.len() + 2);
        out.push(ChatMessage {
            role: "system".to_string(),
            content: system_prompt,
        });
        out.extend(kept);
        out.push(ChatMessage {
            role: "user".to_string(),
            content: current_user_content,
        });
        out
    }
}

fn estimate_tokens(text: &str) -> usize {
    (text.chars().count() / 4).max(1)
}
