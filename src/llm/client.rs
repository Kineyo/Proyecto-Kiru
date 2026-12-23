use futures_util::StreamExt;
use reqwest::Client;
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

use crate::core::protocol::{LlmState, LlmStatus};
use crate::llm::backend::{BoxFuture, ChatMessage, LlmBackend, SamplingOptions};

#[derive(Debug, Deserialize)]
struct SseChatChunk {
    #[serde(default)]
    choices: Vec<SseChoice>,
}

#[derive(Debug, Deserialize)]
struct SseChoice {
    #[serde(default)]
    delta: SseDelta,
}

#[derive(Debug, Default, Deserialize)]
struct SseDelta {
    #[serde(default)]
    content: Option<String>,
}

/// Busca el delimitador de fin de evento SSE (`\n\n` o `\r\n\r\n`).
/// Devuelve `(indice_inicio, longitud_delimitador)`.
pub fn find_sse_boundary(buf: &[u8]) -> Option<(usize, usize)> {
    let mut i = 0;
    while i + 1 < buf.len() {
        if buf[i] == b'\n' && buf[i + 1] == b'\n' {
            return Some((i, 2));
        }
        if i + 3 < buf.len()
            && buf[i] == b'\r'
            && buf[i + 1] == b'\n'
            && buf[i + 2] == b'\r'
            && buf[i + 3] == b'\n'
        {
            return Some((i, 4));
        }
        i += 1;
    }
    None
}

/// Procesa un único evento SSE completo en bytes.
/// Devuelve:
/// - `Ok(Some(token))` si contiene texto
/// - `Ok(None)` si es keep-alive / chunk sin delta de texto
/// - `Err(true)` si llegó `[DONE]`
fn parse_sse_event(event: &[u8]) -> Result<Option<String>, bool> {
    let mut out = String::new();
    for raw_line in event.split(|b| *b == b'\n') {
        let line = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
        if line.is_empty() || line.starts_with(b":") {
            continue;
        }
        let data = if let Some(d) = line.strip_prefix(b"data: ") {
            d
        } else if let Some(d) = line.strip_prefix(b"data:") {
            d
        } else {
            continue;
        };
        let data = data.trim_ascii();
        if data == b"[DONE]" {
            return Err(true);
        }
        if let Ok(chunk) = serde_json::from_slice::<SseChatChunk>(data) {
            if let Some(tok) = chunk
                .choices
                .first()
                .and_then(|c| c.delta.content.as_deref())
            {
                if !tok.is_empty() {
                    out.push_str(tok);
                }
            }
        }
    }
    if out.is_empty() {
        Ok(None)
    } else {
        Ok(Some(out))
    }
}

/// Parser SSE incremental sobre bytes para no corromper caracteres UTF-8 multibyte.
pub struct SseParser {
    buf: Vec<u8>,
}

impl Default for SseParser {
    fn default() -> Self {
        Self::new()
    }
}

impl SseParser {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    /// Añade bytes crudos y devuelve `(tokens, llego_done)`.
    pub fn push(&mut self, chunk: &[u8]) -> (Vec<String>, bool) {
        self.buf.extend_from_slice(chunk);
        let mut tokens = Vec::new();
        while let Some((idx, delim_len)) = find_sse_boundary(&self.buf) {
            let event: Vec<u8> = self.buf.drain(..idx + delim_len).collect();
            let payload = &event[..idx];
            match parse_sse_event(payload) {
                Ok(Some(tok)) => tokens.push(tok),
                Ok(None) => {}
                Err(true) => return (tokens, true),
                Err(false) => {}
            }
        }
        (tokens, false)
    }

    /// Procesa cualquier remanente si el servidor cerró la conexión sin doble salto de línea.
    pub fn finish(&mut self) -> (Vec<String>, bool) {
        if self.buf.is_empty() {
            return (Vec::new(), false);
        }
        let rest = std::mem::take(&mut self.buf);
        match parse_sse_event(&rest) {
            Ok(Some(tok)) => (vec![tok], false),
            Err(true) => (Vec::new(), true),
            _ => (Vec::new(), false),
        }
    }
}

#[derive(Clone)]
pub struct LlamaClient {
    base_url: String,
    http: Client,
    health_http: Client,
}

impl LlamaClient {
    pub fn new(base_url: impl Into<String>) -> Self {
        let base_url = base_url.into().trim().trim_end_matches('/').to_string();
        // Sin timeout global en el cliente de streaming para no cortar respuestas largas.
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_default();
        let health_http = Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_default();
        Self {
            base_url,
            http,
            health_http,
        }
    }

    pub async fn check_health_raw(&self) -> (LlmState, String) {
        let url = format!("{}/health", self.base_url);
        match self.health_http.get(&url).send().await {
            Ok(resp) => match resp.status().as_u16() {
                200 => (LlmState::Ready, "llama-server listo".to_string()),
                503 => (LlmState::Loading, "Cargando modelo en llama-server...".to_string()),
                code => (
                    LlmState::Error,
                    format!("llama-server respondió HTTP {}", code),
                ),
            },
            Err(e) => {
                if e.is_connect() || e.is_timeout() {
                    (
                        LlmState::Stopped,
                        format!("Sin conexión con llama-server en {}", self.base_url),
                    )
                } else {
                    (
                        LlmState::Error,
                        format!("Error verificando llama-server: {}", e),
                    )
                }
            }
        }
    }
}

impl LlmBackend for LlamaClient {
    fn health(&self) -> BoxFuture<'_, LlmStatus> {
        Box::pin(async move {
            let (state, message) = self.check_health_raw().await;
            LlmStatus {
                state,
                message,
                active_model: None,
                external_url: None,
                llama_bin_found: false,
                base_url: self.base_url.clone(),
            }
        })
    }

    fn stream_chat<'a>(
        &'a self,
        messages: Vec<ChatMessage>,
        opts: SamplingOptions,
        cancel: CancellationToken,
        mut on_token: Box<dyn FnMut(&str) + Send + 'a>,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let url = format!("{}/v1/chat/completions", self.base_url);
            let body = json!({
                "messages": messages,
                "stream": true,
                "temperature": opts.temperature,
                "top_p": opts.top_p,
                "top_k": opts.top_k,
                "repeat_penalty": opts.repeat_penalty
            });

            let resp = tokio::select! {
                _ = cancel.cancelled() => return Ok(String::new()),
                res = self.http.post(&url).json(&body).send() => res,
            }
            .map_err(|e| format!("Error conectando con llama-server ({}): {}", self.base_url, e))?;

            if !resp.status().is_success() {
                let status = resp.status();
                let err_body = resp.text().await.unwrap_or_default();
                return Err(format!(
                    "llama-server devolvió HTTP {}: {}",
                    status,
                    err_body.chars().take(400).collect::<String>()
                ));
            }

            let mut full = String::new();
            let mut parser = SseParser::new();
            let mut stream = resp.bytes_stream();

            loop {
                tokio::select! {
                    _ = cancel.cancelled() => {
                        break;
                    }
                    maybe_chunk = stream.next() => {
                        match maybe_chunk {
                            Some(Ok(bytes)) => {
                                let (tokens, done) = parser.push(&bytes);
                                for tok in tokens {
                                    on_token(&tok);
                                    full.push_str(&tok);
                                }
                                if done {
                                    return Ok(full);
                                }
                            }
                            Some(Err(e)) => {
                                return Err(format!("Error en stream SSE: {}", e));
                            }
                            None => {
                                let (tokens, _) = parser.finish();
                                for tok in tokens {
                                    on_token(&tok);
                                    full.push_str(&tok);
                                }
                                break;
                            }
                        }
                    }
                }
            }

            Ok(full)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        response::Response,
        routing::{get, post},
        Router,
    };
    use futures_util::stream;
    use std::convert::Infallible;

    #[test]
    fn sse_parser_handles_split_utf8_and_keepalive() {
        let mut parser = SseParser::new();
        // Contiene "á" (0xC3 0xA1) y "🛡️" (4 bytes UTF-8) partidos entre chunks TCP.
        let full_event = "data: {\"choices\":[{\"delta\":{\"content\":\"Holá 🛡️\"}}]}\n\n".as_bytes();
        let keepalive = b": keep-alive\n\n";
        let done_event = b"data: [DONE]\n\n";

        let mut combined = Vec::new();
        combined.extend_from_slice(keepalive);
        combined.extend_from_slice(full_event);
        combined.extend_from_slice(done_event);

        // Enviar byte a byte para forzar splits en medio de cada carácter UTF-8.
        let mut got = String::new();
        let mut saw_done = false;
        for b in combined {
            let (toks, done) = parser.push(&[b]);
            for t in toks {
                got.push_str(&t);
            }
            if done {
                saw_done = true;
                break;
            }
        }
        assert_eq!(got, "Holá 🛡️");
        assert!(saw_done);
    }

    #[test]
    fn sse_parser_ignores_invalid_json_and_handles_crlf() {
        let mut parser = SseParser::new();
        let raw = b"data: {bad json}\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\r\n\r\ndata: [DONE]\r\n\r\n";
        let (toks, done) = parser.push(raw);
        assert_eq!(toks, vec!["ok"]);
        assert!(done);
    }

    #[tokio::test]
    async fn client_streams_and_cancels_against_mock_server() {
        let app = Router::new()
            .route("/health", get(|| async { "ok" }))
            .route(
                "/v1/chat/completions",
                post(|| async {
                    let chunks: Vec<Result<axum::body::Bytes, Infallible>> = vec![
                        Ok(axum::body::Bytes::from_static(
                            b"data: {\"choices\":[{\"delta\":{\"content\":\"Hola \"}}]}\n\n",
                        )),
                        Ok(axum::body::Bytes::from_static(
                            b"data: {\"choices\":[{\"delta\":{\"content\":\"Kiru\"}}]}\n\n",
                        )),
                        Ok(axum::body::Bytes::from_static(b"data: [DONE]\n\n")),
                    ];
                    Response::builder()
                        .header("Content-Type", "text/event-stream")
                        .body(Body::from_stream(stream::iter(chunks)))
                        .unwrap()
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = LlamaClient::new(format!("http://{}", addr));
        let health = client.health().await;
        assert_eq!(health.state, LlmState::Ready);

        let mut received = String::new();
        let res = client
            .stream_chat(
                vec![ChatMessage {
                    role: "user".into(),
                    content: "hi".into(),
                }],
                SamplingOptions::default(),
                CancellationToken::new(),
                Box::new(|tok| received.push_str(tok)),
            )
            .await
            .unwrap();
        assert_eq!(res, "Hola Kiru");
        assert_eq!(received, "Hola Kiru");

        // Cancelación inmediata antes de enviar
        let cancelled = CancellationToken::new();
        cancelled.cancel();
        let res_cancelled = client
            .stream_chat(
                vec![],
                SamplingOptions::default(),
                cancelled,
                Box::new(|_| {}),
            )
            .await
            .unwrap();
        assert!(res_cancelled.is_empty());

        server.abort();
    }
}
