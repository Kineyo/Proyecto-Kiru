use axum::{
    extract::{Request, State},
    http::{header, HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::sync::Arc;

#[derive(Clone)]
pub struct SecurityConfig {
    pub token: Arc<String>,
    pub allow_non_loopback: bool,
}

impl SecurityConfig {
    pub fn generate(allow_non_loopback: bool) -> Self {
        let mut bytes = [0u8; 32];
        getrandom::getrandom(&mut bytes).expect("No se pudo generar entropía para token de sesión");
        let mut hex = String::with_capacity(64);
        for b in bytes {
            hex.push_str(&format!("{:02x}", b));
        }
        Self {
            token: Arc::new(hex),
            allow_non_loopback,
        }
    }

    pub fn token_str(&self) -> &str {
        self.token.as_str()
    }

    pub fn verify_token(&self, candidate: &str) -> bool {
        constant_time_eq(self.token.as_bytes(), candidate.trim().as_bytes())
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn extract_host_without_port(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('[') {
        rest.split(']').next().unwrap_or(trimmed)
    } else {
        trimmed.split(':').next().unwrap_or(trimmed)
    }
}

pub fn is_loopback_host_header(host: &str) -> bool {
    matches!(
        extract_host_without_port(host).to_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "::1"
    )
}

/// Middleware contra DNS rebinding: solo acepta `Host` loopback salvo que el usuario lo habilite explícitamente.
pub async fn host_guard(
    State(sec): State<SecurityConfig>,
    req: Request,
    next: Next,
) -> Response {
    if !sec.allow_non_loopback {
        let host = req
            .headers()
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if host.is_empty() || !is_loopback_host_header(host) {
            return (StatusCode::FORBIDDEN, "Host header rechazado").into_response();
        }
    }
    next.run(req).await
}

/// Middleware para `/api/*`: exige `X-Kiru-Token` válido.
pub async fn api_token_guard(
    State(sec): State<SecurityConfig>,
    req: Request,
    next: Next,
) -> Response {
    let header_token = req
        .headers()
        .get("x-kiru-token")
        .and_then(|v| v.to_str().ok());

    match header_token {
        Some(t) if sec.verify_token(t) => next.run(req).await,
        _ => (
            StatusCode::UNAUTHORIZED,
            "Token de sesión inválido o ausente (X-Kiru-Token)",
        )
            .into_response(),
    }
}

/// Valida `Origin` en el upgrade de WebSocket (bloquea páginas externas maliciosas).
pub fn is_allowed_ws_origin(headers: &HeaderMap, allow_non_loopback: bool) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        // Clientes CLI/nativos pueden omitir Origin.
        return true;
    };
    let origin_clean = origin
        .trim()
        .strip_prefix("http://")
        .or_else(|| origin.trim().strip_prefix("https://"))
        .unwrap_or("");
    if origin_clean.is_empty() {
        return false;
    }
    let origin_host_port = origin_clean.split('/').next().unwrap_or("");
    if allow_non_loopback {
        if let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) {
            return origin_host_port.eq_ignore_ascii_case(host.trim());
        }
        return true;
    }
    is_loopback_host_header(origin_host_port)
}
