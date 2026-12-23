use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        DefaultBodyLimit, Path as AxumPath, State,
    },
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware,
    response::{Html, IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::mpsc;

use crate::core::engine::ChatEngine;
use crate::core::protocol::{ClientAction, Mode, ServerEvent};
use crate::core::session::Session;
use crate::file_manager::FileManager;
use crate::gui::assets::{render_index_html, serve_embedded_static};
use crate::gui::security::{api_token_guard, host_guard, is_allowed_ws_origin, SecurityConfig};
use crate::llm::catalog::{find_model_spec, get_hauhau_catalog};
use crate::llm::{list_installed_models, DownloadCoordinator};
use crate::pentest::PentestAuditor;
use crate::sandbox::{SandboxOptions, SUDO_WARNING_TEXT};

const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_WS_MSG_BYTES: usize = 128 * 1024;

pub struct AppState {
    pub engine: Arc<ChatEngine>,
    pub downloader: DownloadCoordinator,
    pub security: SecurityConfig,
    pub index_html: String,
}

impl AppState {
    pub fn new(engine: Arc<ChatEngine>, security: SecurityConfig) -> Self {
        let index_html = render_index_html(security.token_str());
        Self {
            engine,
            downloader: DownloadCoordinator::new(),
            security,
            index_html,
        }
    }
}

#[derive(Deserialize)]
pub struct ConfigUpdateReq {
    pub key: String,
    pub value: String,
}

#[derive(Deserialize)]
pub struct SandboxReq {
    pub command: String,
    #[serde(default)]
    pub allow_sudo: Option<bool>,
    #[serde(default)]
    pub sudo_password: Option<String>,
    #[serde(default)]
    pub confirmed: bool,
}

pub fn create_router(state: Arc<AppState>) -> Router {
    let sec = state.security.clone();

    let api_routes = Router::new()
        .route("/health", get(health_handler))
        .route("/catalog", get(catalog_handler))
        .route("/models", get(models_handler))
        .route("/files", get(files_handler))
        .route("/files/{filename}", get(download_file_handler))
        .route("/files/{filename}", delete(delete_file_handler))
        .route("/audit", get(audit_handler))
        .route("/config", get(get_config_handler))
        .route("/config", post(save_config_handler))
        .route("/plugins", get(list_plugins_handler))
        .route("/plugins/reload", post(reload_plugins_handler))
        .route("/sandbox", post(sandbox_handler))
        .route("/sandbox/validate", post(validate_sandbox_handler))
        .layer(middleware::from_fn_with_state(sec.clone(), api_token_guard));

    Router::new()
        .route("/", get(index_handler))
        .route("/static/{*path}", get(static_handler))
        .route("/assets/{*path}", get(assets_handler))
        .route("/ws", get(ws_handler))
        .nest("/api", api_routes)
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(middleware::from_fn_with_state(sec, host_guard))
        .with_state(state)
}

async fn index_handler(State(state): State<Arc<AppState>>) -> Html<String> {
    Html(state.index_html.clone())
}

async fn static_handler(AxumPath(path): AxumPath<String>) -> Response {
    serve_embedded_static(&format!("static/{}", path))
}

async fn assets_handler(AxumPath(path): AxumPath<String>) -> Response {
    serve_embedded_static(&format!("assets/{}", path))
}

async fn health_handler(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let llm = state.engine.llm.status().await;
    let models = list_installed_models(&state.engine.paths.models());
    Json(json!({
        "ok": llm.state == crate::core::protocol::LlmState::Ready,
        "llm": llm,
        "models_count": models.len(),
        "isolation": state.engine.sandbox.default_isolation().label(),
    }))
}

async fn catalog_handler(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let models = list_installed_models(&state.engine.paths.models());
    Json(json!({
        "catalog": get_hauhau_catalog(),
        "installed": models,
        "sudo_warning": SUDO_WARNING_TEXT,
    }))
}

async fn models_handler(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let cfg = state.engine.config.read().await;
    let models = list_installed_models(&state.engine.paths.models());
    Json(json!({
        "models": models,
        "active_model": cfg.active_model,
        "catalog": get_hauhau_catalog(),
    }))
}

async fn files_handler(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let output_dir = state.engine.config.read().await.output_dir.clone();
    let fm = state.engine.file_manager.clone();
    let (files, stats) = tokio::task::spawn_blocking(move || fm.list_with_stats(&output_dir))
        .await
        .unwrap_or_default();
    Json(json!({ "files": files, "stats": stats }))
}

fn safe_content_disposition(filename: &str) -> String {
    let ascii: String = filename
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let encoded: String = filename
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-') {
                (b as char).to_string()
            } else {
                format!("%{:02X}", b)
            }
        })
        .collect();
    format!("attachment; filename=\"{}\"; filename*=UTF-8''{}", ascii, encoded)
}

async fn download_file_handler(
    State(state): State<Arc<AppState>>,
    AxumPath(filename): AxumPath<String>,
) -> Response {
    let output_dir = PathBuf::from(state.engine.config.read().await.output_dir.clone());
    let resolved = match FileManager::resolve_in_output(&output_dir, &filename) {
        Ok(p) => p,
        Err(msg) => return (StatusCode::BAD_REQUEST, msg).into_response(),
    };

    match tokio::fs::read(&resolved).await {
        Ok(data) => {
            let mut resp = (StatusCode::OK, data).into_response();
            let headers = resp.headers_mut();
            headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            );
            if let Ok(cd) = HeaderValue::from_str(&safe_content_disposition(&filename)) {
                headers.insert(header::CONTENT_DISPOSITION, cd);
            }
            resp
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn delete_file_handler(
    State(state): State<Arc<AppState>>,
    AxumPath(filename): AxumPath<String>,
) -> Response {
    let output_dir = PathBuf::from(state.engine.config.read().await.output_dir.clone());
    match state.engine.file_manager.delete_in_output(&output_dir, &filename) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))).into_response(),
        Err(msg) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": msg })),
        )
            .into_response(),
    }
}

async fn audit_handler() -> Json<serde_json::Value> {
    let report = tokio::task::spawn_blocking(PentestAuditor::full_audit)
        .await
        .expect("Fallo ejecutando auditoría");
    Json(json!(report))
}

async fn validate_sandbox_handler(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<SandboxReq>,
) -> Json<serde_json::Value> {
    let global_sudo = *state.engine.allow_sudo.read().await;
    let allow_sudo = payload.allow_sudo.unwrap_or(global_sudo);
    let verdict = state.engine.sandbox.validate_command(&payload.command, allow_sudo);
    Json(json!(verdict))
}

async fn sandbox_handler(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<SandboxReq>,
) -> Json<serde_json::Value> {
    let cfg = state.engine.config.read().await.clone();
    let global_sudo = *state.engine.allow_sudo.read().await;
    let allow_sudo = payload.allow_sudo.unwrap_or(global_sudo);
    let opts = SandboxOptions {
        enabled: cfg.sandbox_enabled,
        allow_sudo,
        sudo_password: payload.sudo_password,
        confirmed: payload.confirmed,
        network: cfg.sandbox_network,
        timeout_secs: cfg.sandbox_timeout_secs,
        max_output_bytes: cfg.max_output_bytes,
    };
    let result = state
        .engine
        .sandbox
        .execute(&payload.command, &cfg.sandbox_dir, opts)
        .await;
    Json(json!(result))
}

async fn get_config_handler(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let cfg = state.engine.config.read().await.clone();
    let allow_sudo = *state.engine.allow_sudo.read().await;
    let has_policy = state
        .engine
        .plugins
        .lock()
        .map(|pm| pm.has_policy())
        .unwrap_or(false);
    Json(json!({
        "config": cfg,
        "allow_sudo": allow_sudo,
        "sudo_warning": SUDO_WARNING_TEXT,
        "isolation": state.engine.sandbox.default_isolation().label(),
        "kiru_home": state.engine.paths.root.to_string_lossy(),
        "models_dir": state.engine.paths.models().to_string_lossy(),
        "policy_lua_active": has_policy,
    }))
}

async fn save_config_handler(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<ConfigUpdateReq>,
) -> Response {
    if payload.key == "allow_sudo" {
        let enabled = matches!(payload.value.to_lowercase().as_str(), "true" | "1");
        let mut s = state.engine.allow_sudo.write().await;
        *s = enabled;
        return (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "key": "allow_sudo",
                "value": *s,
                "warning": SUDO_WARNING_TEXT,
            })),
        )
            .into_response();
    }

    let apply_res = {
        let mut cfg = state.engine.config.write().await;
        match cfg.apply_setting(&payload.key, &payload.value) {
            Ok(()) => cfg.save(&state.engine.paths),
            Err(e) => Err(e),
        }
    };

    match apply_res {
        Ok(()) => {
            // Re-indexar RAG si cambió el directorio.
            if payload.key == "rag_docs_dir" {
                let dir = state.engine.config.read().await.rag_docs_dir.clone();
                if let Ok(new_rag) =
                    tokio::task::spawn_blocking(move || crate::rag::RagEngine::new(&dir)).await
                {
                    let mut rag_w = state.engine.rag.write().await;
                    *rag_w = new_rag;
                }
            }
            (
                StatusCode::OK,
                Json(json!({ "ok": true, "key": payload.key, "value": payload.value })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

async fn list_plugins_handler(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let (plugins, errors, has_policy) = match state.engine.plugins.lock() {
        Ok(pm) => (pm.list(), pm.load_errors.clone(), pm.has_policy()),
        Err(_) => (vec![], vec!["Error bloqueando PluginManager".into()], false),
    };
    Json(json!({
        "plugins": plugins,
        "errors": errors,
        "policy_lua_active": has_policy,
    }))
}

async fn reload_plugins_handler(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let (plugins, errors, has_policy) = match state.engine.plugins.lock() {
        Ok(mut pm) => {
            pm.reload();
            (pm.list(), pm.load_errors.clone(), pm.has_policy())
        }
        Err(_) => (vec![], vec!["Error bloqueando PluginManager".into()], false),
    };
    Json(json!({
        "ok": errors.is_empty(),
        "plugins": plugins,
        "errors": errors,
        "policy_lua_active": has_policy,
    }))
}

// ===== WebSocket Full-Duplex =====
async fn ws_handler(
    ws: WebSocketUpgrade,
    headers: HeaderMap,
    State(state): State<Arc<AppState>>,
) -> Response {
    if !is_allowed_ws_origin(&headers, state.security.allow_non_loopback) {
        return (StatusCode::FORBIDDEN, "Origin no permitido para WebSocket").into_response();
    }
    ws.max_message_size(MAX_WS_MSG_BYTES)
        .on_upgrade(move |socket| handle_socket(socket, state))
}

async fn build_state_event(state: &AppState, mode: Mode) -> ServerEvent {
    let cfg = state.engine.config.read().await.clone();
    let llm = state.engine.llm.status().await;
    let models = list_installed_models(&state.engine.paths.models());
    let allow_sudo = *state.engine.allow_sudo.read().await;
    let plugins = state
        .engine
        .plugins
        .lock()
        .map(|pm| pm.list())
        .unwrap_or_default();

    ServerEvent::State {
        llm,
        models,
        active_model: cfg.active_model,
        mode,
        isolation: state.engine.sandbox.default_isolation(),
        allow_sudo,
        sudo_warning: SUDO_WARNING_TEXT.to_string(),
        sandbox_dir: cfg.sandbox_dir,
        output_dir: cfg.output_dir,
        plugins,
    }
}

async fn handle_socket(socket: WebSocket, state: Arc<AppState>) {
    let (mut ws_sender, mut ws_receiver) = socket.split();
    let (tx, mut rx) = mpsc::channel::<ServerEvent>(256);

    // Tarea de escritura dedicada (full-duplex)
    let writer = tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            if let Ok(json_str) = serde_json::to_string(&ev) {
                if ws_sender.send(Message::Text(json_str.into())).await.is_err() {
                    break;
                }
            }
        }
    });

    // Sesión aislada por conexión WebSocket
    let initial_mode = Mode::parse_loose(&state.engine.config.read().await.default_mode)
        .unwrap_or(Mode::Code);
    let session = Arc::new(tokio::sync::Mutex::new(Session::new(initial_mode)));
    let mut authed = false;

    while let Some(Ok(msg)) = ws_receiver.next().await {
        match msg {
            Message::Text(text) => {
                if text.len() > MAX_WS_MSG_BYTES {
                    let _ = tx
                        .send(ServerEvent::Error {
                            message: "Mensaje WebSocket demasiado grande".to_string(),
                        })
                        .await;
                    continue;
                }
                let action: ClientAction = match serde_json::from_str(&text) {
                    Ok(a) => a,
                    Err(e) => {
                        let _ = tx
                            .send(ServerEvent::Error {
                                message: format!("Acción inválida: {}", e),
                            })
                            .await;
                        continue;
                    }
                };

                if !authed {
                    match action {
                        ClientAction::Auth { token } if state.security.verify_token(&token) => {
                            authed = true;
                            let _ = tx.send(ServerEvent::AuthOk).await;
                            let mode = session.lock().await.mode;
                            let _ = tx.send(build_state_event(&state, mode).await).await;
                        }
                        _ => {
                            let _ = tx
                                .send(ServerEvent::Error {
                                    message: "Autenticación requerida antes de operar".to_string(),
                                })
                                .await;
                            break;
                        }
                    }
                    continue;
                }

                match action {
                    ClientAction::Auth { .. } => {
                        let _ = tx.send(ServerEvent::AuthOk).await;
                    }
                    ClientAction::GetState => {
                        let mode = session.lock().await.mode;
                        let _ = tx.send(build_state_event(&state, mode).await).await;
                    }
                    ClientAction::SetMode { mode } => {
                        session.lock().await.mode = mode;
                        let _ = tx.send(build_state_event(&state, mode).await).await;
                    }
                    ClientAction::ClearChat => {
                        session.lock().await.clear();
                    }
                    ClientAction::StopGeneration => {
                        session.lock().await.cancel_active();
                    }
                    ClientAction::SendMessage { message } => {
                        let cancel = session.lock().await.start_generation();
                        let engine = Arc::clone(&state.engine);
                        let sess = Arc::clone(&session);
                        let tx_c = tx.clone();
                        tokio::spawn(async move {
                            engine.process_message(sess, message, cancel, tx_c).await;
                        });
                    }
                    ClientAction::UseModel { path } => {
                        let engine = Arc::clone(&state.engine);
                        let tx_c = tx.clone();
                        let models_root = state.engine.paths.models();
                        tokio::spawn(async move {
                            let target = PathBuf::from(&path);
                            let in_models = match (
                                std::fs::canonicalize(&models_root),
                                std::fs::canonicalize(&target),
                            ) {
                                (Ok(r), Ok(t)) => t.starts_with(&r) && t.is_file(),
                                _ => false,
                            };
                            if !in_models && !Path::new(&path).is_file() {
                                let _ = tx_c
                                    .send(ServerEvent::Error {
                                        message: "Ruta de modelo no encontrada".to_string(),
                                    })
                                    .await;
                                return;
                            }
                            match engine.llm.switch_model(&target).await {
                                Ok(st) => {
                                    let _ = tx_c.send(ServerEvent::LlmStatus(st)).await;
                                }
                                Err(e) => {
                                    let st = engine.llm.status().await;
                                    let _ = tx_c.send(ServerEvent::LlmStatus(st)).await;
                                    let _ = tx_c.send(ServerEvent::Error { message: e }).await;
                                }
                            }
                        });
                    }
                    ClientAction::PullModel { id } => {
                        let Some(spec) = find_model_spec(&id) else {
                            let _ = tx
                                .send(ServerEvent::PullDone {
                                    id,
                                    ok: false,
                                    error: Some("Modelo no encontrado en el catálogo".to_string()),
                                })
                                .await;
                            continue;
                        };
                        let dl = state.downloader.clone();
                        let engine = Arc::clone(&state.engine);
                        let tx_c = tx.clone();
                        let models_dir = state.engine.paths.models();
                        let spec_id = spec.id.clone();
                        tokio::spawn(async move {
                            let tx_prog = tx_c.clone();
                            let res = dl
                                .pull_spec(&spec, &models_dir, move |u| {
                                    let _ = tx_prog.try_send(ServerEvent::PullProgress {
                                        id: u.id,
                                        file: u.file,
                                        completed: u.completed,
                                        total: u.total,
                                        percent: u.percent,
                                        status: u.status,
                                    });
                                })
                                .await;
                            match res {
                                Ok(main_path) => {
                                    let _ = tx_c
                                        .send(ServerEvent::PullDone {
                                            id: spec_id,
                                            ok: true,
                                            error: None,
                                        })
                                        .await;
                                    // Activar automáticamente el modelo recién descargado
                                    match engine.llm.switch_model(&main_path).await {
                                        Ok(st) => {
                                            let _ = tx_c.send(ServerEvent::LlmStatus(st)).await;
                                        }
                                        Err(e) => {
                                            let _ = tx_c
                                                .send(ServerEvent::Error { message: e })
                                                .await;
                                        }
                                    }
                                }
                                Err(e) => {
                                    let _ = tx_c
                                        .send(ServerEvent::PullDone {
                                            id: spec_id,
                                            ok: false,
                                            error: Some(e),
                                        })
                                        .await;
                                }
                            }
                        });
                    }
                    ClientAction::CancelPull { id } => {
                        let _ = state.downloader.cancel(&id).await;
                    }
                    ClientAction::SetSudo { allow_sudo } => {
                        let mut s = state.engine.allow_sudo.write().await;
                        *s = allow_sudo;
                        let _ = tx
                            .send(ServerEvent::SudoChanged {
                                allow_sudo,
                                warning: SUDO_WARNING_TEXT.to_string(),
                            })
                            .await;
                    }
                    ClientAction::RunCommand {
                        command,
                        sudo_password,
                        confirmed,
                    } => {
                        let engine = Arc::clone(&state.engine);
                        let tx_c = tx.clone();
                        tokio::spawn(async move {
                            let cfg = engine.config.read().await.clone();
                            let allow_sudo = *engine.allow_sudo.read().await;
                            let opts = SandboxOptions {
                                enabled: cfg.sandbox_enabled,
                                allow_sudo,
                                sudo_password,
                                confirmed,
                                network: cfg.sandbox_network,
                                timeout_secs: cfg.sandbox_timeout_secs,
                                max_output_bytes: cfg.max_output_bytes,
                            };
                            let res = engine
                                .sandbox
                                .execute(&command, &cfg.sandbox_dir, opts)
                                .await;
                            let _ = tx_c.send(ServerEvent::SandboxResult(res)).await;
                        });
                    }
                    ClientAction::RunPlugin { name, args } => {
                        let res = match state.engine.plugins.lock() {
                            Ok(pm) => pm.run_plugin(&name, &args),
                            Err(_) => Err("Error accediendo a plugins".to_string()),
                        };
                        match res {
                            Ok(output) => {
                                let _ = tx
                                    .send(ServerEvent::PluginOutput {
                                        name,
                                        output,
                                        ok: true,
                                    })
                                    .await;
                            }
                            Err(e) => {
                                let _ = tx
                                    .send(ServerEvent::PluginOutput {
                                        name,
                                        output: e,
                                        ok: false,
                                    })
                                    .await;
                            }
                        }
                    }
                    ClientAction::RunThermal {
                        target,
                        include_local_audit,
                    } => {
                        let engine = Arc::clone(&state.engine);
                        let tx_c = tx.clone();
                        let cancel = tokio_util::sync::CancellationToken::new();
                        tokio::spawn(async move {
                            crate::core::thermal::ThermalPipeline::run(
                                engine,
                                target,
                                include_local_audit,
                                cancel,
                                tx_c,
                            )
                            .await;
                        });
                    }
                    ClientAction::ReloadPlugins => {
                        let list = match state.engine.plugins.lock() {
                            Ok(mut pm) => {
                                pm.reload();
                                pm.list()
                            }
                            Err(_) => vec![],
                        };
                        let _ = tx.send(ServerEvent::PluginsList { plugins: list }).await;
                    }
                }
            }
            Message::Ping(_) => {
                // Axum responde automáticamente con Pong al recibir Ping.
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    session.lock().await.cancel_active();
    drop(tx);
    let _ = writer.await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_test_state() -> Arc<AppState> {
        let base = std::env::temp_dir().join(format!("kiru_gui_sec_{}", std::process::id()));
        let paths = crate::paths::KiruPaths::from_root(&base);
        let _ = paths.ensure_all();
        let cfg = Arc::new(tokio::sync::RwLock::new(
            crate::config::AppConfig::default_for_paths(&paths),
        ));
        let llm = Arc::new(crate::llm::LlamaManager::new(paths.clone(), Arc::clone(&cfg)));
        let rag = Arc::new(tokio::sync::RwLock::new(crate::rag::RagEngine::default()));
        let plugins = crate::plugins::PluginManager::shared(paths.plugins(), paths.policy_lua());
        let engine = Arc::new(ChatEngine::new(paths, cfg, llm, rag, plugins));
        let sec = SecurityConfig::generate(false);
        Arc::new(AppState::new(engine, sec))
    }

    #[tokio::test]
    async fn rest_security_rejects_bad_host_and_missing_token() {
        let state = make_test_state();
        let token = state.security.token_str().to_string();
        let app = create_router(state);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let r_host = client
            .get(format!("http://{}/api/health", addr))
            .header("Host", "evil.com")
            .header("X-Kiru-Token", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(r_host.status().as_u16(), 403);

        // 2. Sin token -> 401
        let r_no_tok = client
            .get(format!("http://{}/api/health", addr))
            .send()
            .await
            .unwrap();
        assert_eq!(r_no_tok.status().as_u16(), 401);

        // 3. Con token y Host válido -> 200
        let r_ok = client
            .get(format!("http://{}/api/health", addr))
            .header("X-Kiru-Token", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(r_ok.status().as_u16(), 200);

        // 4. Origin malicioso en WS -> 403
        let mut hm = HeaderMap::new();
        hm.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://evil.com"),
        );
        assert!(!is_allowed_ws_origin(&hm, false));

        hm.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://127.0.0.1:5000"),
        );
        assert!(is_allowed_ws_origin(&hm, false));

        srv.abort();
    }
}
