use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, RwLock};
use tokio_util::sync::CancellationToken;

use crate::config::AppConfig;
use crate::core::protocol::{LlmState, LlmStatus};
use crate::llm::backend::{ChatMessage, LlmBackend, SamplingOptions};
use crate::llm::client::LlamaClient;
use crate::paths::KiruPaths;

struct ManagedProcess {
    child: Child,
    model_path: PathBuf,
    port: u16,
}

pub struct LlamaManager {
    paths: KiruPaths,
    config: Arc<RwLock<AppConfig>>,
    process: Mutex<Option<ManagedProcess>>,
    status: RwLock<LlmStatus>,
    switch_lock: Mutex<()>,
}

impl LlamaManager {
    pub fn new(paths: KiruPaths, config: Arc<RwLock<AppConfig>>) -> Self {
        let initial_url = "http://127.0.0.1:8089".to_string();
        Self {
            paths,
            config,
            process: Mutex::new(None),
            status: RwLock::new(LlmStatus {
                state: LlmState::Stopped,
                message: "llama-server no iniciado".to_string(),
                active_model: None,
                external_url: None,
                llama_bin_found: false,
                base_url: initial_url,
            }),
            switch_lock: Mutex::new(()),
        }
    }

    /// Resuelve la ruta del ejecutable `llama-server` (`llama-server.exe` en Windows).
    pub fn find_llama_server_bin(&self, cfg: &AppConfig) -> Option<PathBuf> {
        if let Some(custom) = cfg.llama_server_bin.as_deref() {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                let p = PathBuf::from(trimmed);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
        let local_bin = self.paths.default_llama_bin();
        if local_bin.is_file() {
            return Some(local_bin);
        }
        KiruPaths::find_in_path(KiruPaths::default_llama_bin_name())
    }

    /// Busca un archivo `mmproj*.gguf` en el mismo directorio que el modelo.
    fn find_mmproj_sibling(model_path: &Path) -> Option<PathBuf> {
        let parent = model_path.parent()?;
        let entries = fs::read_dir(parent).ok()?;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if name.starts_with("mmproj") && name.ends_with(".gguf") {
                return Some(entry.path());
            }
        }
        None
    }

    pub async fn client(&self) -> LlamaClient {
        let cfg = self.config.read().await;
        LlamaClient::new(cfg.effective_llama_base_url())
    }

    pub async fn status(&self) -> LlmStatus {
        let cfg = self.config.read().await.clone();
        if cfg.backend == "ollama" {
            let client = reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(3))
                .timeout(Duration::from_secs(5))
                .build()
                .unwrap_or_default();
            let url = format!("{}/api/tags", cfg.ollama_url.trim_end_matches('/'));
            let (state, message) = match client.get(&url).send().await {
                Ok(r) if r.status().is_success() => {
                    (LlmState::Ready, format!("Ollama listo en {}", cfg.ollama_url))
                }
                Ok(r) => (LlmState::Error, format!("Ollama HTTP {}", r.status())),
                Err(_) => (LlmState::Stopped, format!("Sin conexión con Ollama en {}", cfg.ollama_url)),
            };
            return LlmStatus {
                state,
                message,
                active_model: cfg.active_model.clone(),
                external_url: Some(cfg.ollama_url.clone()),
                llama_bin_found: true,
                base_url: cfg.ollama_url,
            };
        }
        let bin_found = self.find_llama_server_bin(&cfg).is_some();
        let base_url = cfg.effective_llama_base_url();
        let external_url = cfg.llama_url.clone().filter(|u| !u.trim().is_empty());

        let client = LlamaClient::new(&base_url);
        let client_health = LlmBackend::health(&client).await;
        let (raw_state, raw_msg) = (client_health.state, client_health.message);

        let cached = self.status.read().await.clone();
        let (state, message) = if raw_state == LlmState::Ready {
            (LlmState::Ready, raw_msg)
        } else if cached.state == LlmState::Loading && raw_state != LlmState::Error {
            (LlmState::Loading, cached.message)
        } else if cached.state == LlmState::Error && raw_state == LlmState::Stopped {
            (LlmState::Error, cached.message)
        } else {
            (raw_state, raw_msg)
        };

        LlmStatus {
            state,
            message,
            active_model: cfg.active_model.clone(),
            external_url,
            llama_bin_found: bin_found,
            base_url,
        }
    }

    async fn set_status(&self, state: LlmState, message: impl Into<String>) {
        let cfg = self.config.read().await.clone();
        let mut s = self.status.write().await;
        *s = LlmStatus {
            state,
            message: message.into(),
            active_model: cfg.active_model.clone(),
            external_url: cfg.llama_url.clone().filter(|u| !u.trim().is_empty()),
            llama_bin_found: self.find_llama_server_bin(&cfg).is_some(),
            base_url: cfg.effective_llama_base_url(),
        };
    }

    /// Arranca el modelo configurado al iniciar Kiru (si no usa URL externa).
    pub async fn start_configured_model<F>(&self, on_status: F)
    where
        F: Fn(LlmStatus) + Send + Sync + 'static,
    {
        let cfg = self.config.read().await.clone();
        if cfg.backend == "ollama" || cfg.is_external_llama() {
            let st = self.status().await;
            on_status(st);
            return;
        }
        let Some(model_str) = cfg.active_model.clone() else {
            self.set_status(
                LlmState::Stopped,
                "Ningún modelo activo. Descarga o selecciona un GGUF en ~/kiru/models/.",
            )
            .await;
            on_status(self.status().await);
            return;
        };
        let model_path = PathBuf::from(&model_str);
        if !model_path.is_file() {
            self.set_status(
                LlmState::Error,
                format!("No se encontró el archivo GGUF: {}", model_str),
            )
            .await;
            on_status(self.status().await);
            return;
        }
        if let Err(e) = self.switch_model(&model_path).await {
            self.set_status(LlmState::Error, e).await;
        }
        on_status(self.status().await);
    }

    /// Cambia el modelo activo de forma serializada y lo persiste en config.json.
    pub async fn switch_model(&self, model_path: &Path) -> Result<LlmStatus, String> {
        self.switch_model_inner(model_path, true).await
    }

    /// Asegura que un GGUF específico esté cargado en llama-server sin sobrescribir `active_model`.
    pub async fn ensure_loaded_model(&self, model_path: &Path) -> Result<LlmStatus, String> {
        self.switch_model_inner(model_path, false).await
    }

    async fn switch_model_inner(&self, model_path: &Path, persist: bool) -> Result<LlmStatus, String> {
        let _guard = self.switch_lock.lock().await;

        let cfg = self.config.read().await.clone();
        if cfg.backend == "ollama" {
            if persist {
                let mut cfg_w = self.config.write().await;
                cfg_w.active_model = Some(model_path.to_string_lossy().to_string());
                let _ = cfg_w.save(&self.paths);
            }
            return Ok(self.status().await);
        }

        if !model_path.is_file() {
            return Err(format!(
                "Archivo de modelo no encontrado: {}",
                model_path.display()
            ));
        }

        if cfg.is_external_llama() {
            if persist {
                let mut cfg_w = self.config.write().await;
                cfg_w.active_model = Some(model_path.to_string_lossy().to_string());
                let _ = cfg_w.save(&self.paths);
            }
            return Ok(self.status().await);
        }

        let Some(llama_bin) = self.find_llama_server_bin(&cfg) else {
            let msg = format!(
                "No se encontró '{}'. Ejecuta 'kiru setup-llama' o colócalo en {}",
                KiruPaths::default_llama_bin_name(),
                self.paths.bin().display()
            );
            self.set_status(LlmState::Error, &msg).await;
            return Err(msg);
        };

        // Si ya está corriendo con el mismo modelo y puerto, verificar salud.
        {
            let mut proc_guard = self.process.lock().await;
            if let Some(mp) = proc_guard.as_mut() {
                let alive = mp.child.try_wait().ok().flatten().is_none();
                if alive && mp.model_path == model_path && mp.port == cfg.llama_port {
                    let st = self.status().await;
                    if st.state == LlmState::Ready {
                        return Ok(st);
                    }
                }
            }
            if let Some(mut old) = proc_guard.take() {
                let _ = old.child.kill().await;
                let _ = old.child.wait().await;
            }
        }

        if persist {
            let mut cfg_w = self.config.write().await;
            cfg_w.active_model = Some(model_path.to_string_lossy().to_string());
            let _ = cfg_w.save(&self.paths);
        }

        self.set_status(
            LlmState::Loading,
            format!(
                "Iniciando llama-server con {}...",
                model_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("modelo")
            ),
        )
        .await;

        let _ = fs::create_dir_all(self.paths.logs());
        let log_path = self.paths.logs().join("llama-server.log");
        let log_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .map_err(|e| format!("No se pudo abrir log {}: {}", log_path.display(), e))?;
        let log_err = log_file
            .try_clone()
            .map_err(|e| format!("Error duplicando descriptor de log: {}", e))?;

        let mut cmd = Command::new(&llama_bin);
        cmd.arg("-m")
            .arg(model_path)
            .arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(cfg.llama_port.to_string())
            .arg("-c")
            .arg(cfg.ctx_size.to_string())
            .arg("-ngl")
            .arg(&cfg.gpu_layers)
            .arg("--jinja");

        if let Some(threads) = cfg.threads {
            cmd.arg("-t").arg(threads.to_string());
        }
        if let Some(mmproj) = Self::find_mmproj_sibling(model_path) {
            cmd.arg("--mmproj").arg(mmproj);
        }

        cmd.stdin(Stdio::null())
            .stdout(Stdio::from(log_file))
            .stderr(Stdio::from(log_err))
            .kill_on_drop(true);

        let child = cmd.spawn().map_err(|e| {
            format!(
                "Error iniciando llama-server ({}): {}",
                llama_bin.display(),
                e
            )
        })?;

        {
            let mut proc_guard = self.process.lock().await;
            *proc_guard = Some(ManagedProcess {
                child,
                model_path: model_path.to_path_buf(),
                port: cfg.llama_port,
            });
        }

        // Esperar /health == 200 con backoff hasta 60s
        let client = LlamaClient::new(format!("http://127.0.0.1:{}", cfg.llama_port));
        let mut waited_ms: u64 = 0;
        let max_wait_ms: u64 = 60_000;
        let step_ms: u64 = 350;

        while waited_ms < max_wait_ms {
            {
                let mut proc_guard = self.process.lock().await;
                if let Some(mp) = proc_guard.as_mut() {
                    if let Ok(Some(exit)) = mp.child.try_wait() {
                        *proc_guard = None;
                        let msg = format!(
                            "llama-server terminó inesperadamente ({}). Revisa {}",
                            exit,
                            log_path.display()
                        );
                        self.set_status(LlmState::Error, &msg).await;
                        return Err(msg);
                    }
                }
            }

            let (st, _) = client.check_health_raw().await;
            if st == LlmState::Ready {
                self.set_status(LlmState::Ready, "llama-server listo").await;
                return Ok(self.status().await);
            }

            tokio::time::sleep(Duration::from_millis(step_ms)).await;
            waited_ms += step_ms;
        }

        let msg = format!(
            "Tiempo de espera agotado iniciando llama-server. Revisa {}",
            log_path.display()
        );
        self.set_status(LlmState::Error, &msg).await;
        Err(msg)
    }

    pub async fn stop(&self) {
        let _guard = self.switch_lock.lock().await;
        let mut proc_guard = self.process.lock().await;
        if let Some(mut mp) = proc_guard.take() {
            let _ = mp.child.kill().await;
            let _ = mp.child.wait().await;
        }
        self.set_status(LlmState::Stopped, "llama-server detenido")
            .await;
    }

    pub async fn stream_chat(
        &self,
        messages: Vec<ChatMessage>,
        opts: SamplingOptions,
        cancel: CancellationToken,
        on_token: impl FnMut(&str) + Send,
    ) -> Result<String, String> {
        self.stream_chat_for_model(None, messages, opts, cancel, on_token)
            .await
    }

    pub async fn stream_chat_for_model(
        &self,
        model_override: Option<&str>,
        messages: Vec<ChatMessage>,
        opts: SamplingOptions,
        cancel: CancellationToken,
        mut on_token: impl FnMut(&str) + Send,
    ) -> Result<String, String> {
        let cfg = self.config.read().await.clone();
        if cfg.backend == "ollama" {
            let model = model_override
                .map(|s| s.to_string())
                .or_else(|| cfg.active_model.clone())
                .unwrap_or_else(|| "qwen3:4b".to_string());
            let url = format!("{}/api/chat", cfg.ollama_url.trim_end_matches('/'));
            let http = reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(5))
                .build()
                .unwrap_or_default();
            let body = serde_json::json!({
                "model": model,
                "messages": messages,
                "stream": true,
                "options": {
                    "temperature": opts.temperature,
                    "top_p": opts.top_p,
                    "top_k": opts.top_k,
                    "repeat_penalty": opts.repeat_penalty
                }
            });
            let resp = tokio::select! {
                _ = cancel.cancelled() => return Ok(String::new()),
                r = http.post(&url).json(&body).send() => r,
            }
            .map_err(|e| format!("Error conectando con Ollama ({}): {}", cfg.ollama_url, e))?;
            if !resp.status().is_success() {
                return Err(format!("Ollama devolvió HTTP {}", resp.status()));
            }
            use futures_util::StreamExt;
            let mut stream = resp.bytes_stream();
            let mut buf = Vec::new();
            let mut full = String::new();
            loop {
                tokio::select! {
                    _ = cancel.cancelled() => break,
                    chunk = stream.next() => {
                        match chunk {
                            Some(Ok(b)) => {
                                buf.extend_from_slice(&b);
                                while let Some(pos) = buf.iter().position(|x| *x == b'\n') {
                                    let line: Vec<u8> = buf.drain(..=pos).collect();
                                    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&line) {
                                        if let Some(tok) = v.get("message").and_then(|m| m.get("content")).and_then(|c| c.as_str()) {
                                            if !tok.is_empty() {
                                                on_token(tok);
                                                full.push_str(tok);
                                            }
                                        }
                                    }
                                }
                            }
                            Some(Err(e)) => return Err(format!("Error stream Ollama: {}", e)),
                            None => break,
                        }
                    }
                }
            }
            return Ok(full);
        }
        if let Some(mpath) = model_override {
            if !cfg.is_external_llama() && !mpath.trim().is_empty() {
                self.ensure_loaded_model(Path::new(mpath)).await?;
            }
        }
        let client = self.client().await;
        client
            .stream_chat(messages, opts, cancel, Box::new(on_token))
            .await
    }
}

impl Drop for LlamaManager {
    fn drop(&mut self) {
        // kill_on_drop(true) termina el subproceso hijo automáticamente.
    }
}
