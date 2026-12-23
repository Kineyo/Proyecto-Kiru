use regex::Regex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use tokio::sync::{mpsc, RwLock};
use tokio_util::sync::CancellationToken;

use crate::code_extractor::CodeExtractor;
use crate::config::AppConfig;
use crate::core::protocol::{ExecutionPlan, ServerEvent};
use crate::core::session::Session;
use crate::file_manager::FileManager;
use crate::llm::{ChatMessage, LlamaManager, SamplingOptions};
use crate::paths::KiruPaths;
use crate::plugins::PluginManager;
use crate::rag::RagEngine;
use crate::sandbox::SandboxExecutor;
use crate::system_prompt::SystemPromptManager;

static OBJECTIVE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)Objetivo\s*/?\s*Fin:\**\s*([^\n]+)").unwrap());
static TOOLS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)Herramientas\s*Requeridas:\**\s*([^\n]+)").unwrap());
static PRIV_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)Nivel\s*de\s*Privilegio:\**\s*([^\n]+)").unwrap());

static PROPOSAL_COUNTER: AtomicU64 = AtomicU64::new(1);

pub fn parse_execution_plan(markdown: &str, command: &str, detected_tools: &[String]) -> ExecutionPlan {
    let objective = OBJECTIVE_RE
        .captures(markdown)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().trim_matches('*').trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Ejecución técnica propuesta por el asistente.".to_string());

    let tools = TOOLS_RE
        .captures(markdown)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().trim_matches('*').trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if detected_tools.is_empty() {
                "shell".to_string()
            } else {
                detected_tools.join(", ")
            }
        });

    let privilege = PRIV_RE
        .captures(markdown)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().trim_matches('*').trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Usuario estándar en Sandbox".to_string());

    ExecutionPlan {
        objective,
        tools,
        command: command.to_string(),
        privilege,
    }
}

pub struct ChatEngine {
    pub paths: KiruPaths,
    pub config: Arc<RwLock<AppConfig>>,
    pub llm: Arc<LlamaManager>,
    pub rag: Arc<RwLock<RagEngine>>,
    pub extractor: CodeExtractor,
    pub file_manager: FileManager,
    pub sandbox: SandboxExecutor,
    pub plugins: Arc<Mutex<PluginManager>>,
    pub prompt_manager: SystemPromptManager,
    pub allow_sudo: Arc<RwLock<bool>>,
}

impl ChatEngine {
    pub fn new(
        paths: KiruPaths,
        config: Arc<RwLock<AppConfig>>,
        llm: Arc<LlamaManager>,
        rag: Arc<RwLock<RagEngine>>,
        plugins: Arc<Mutex<PluginManager>>,
    ) -> Self {
        let sandbox = SandboxExecutor::with_plugins(Arc::clone(&plugins));
        Self {
            paths,
            config,
            llm,
            rag,
            extractor: CodeExtractor::new(),
            file_manager: FileManager::new(),
            sandbox,
            plugins,
            prompt_manager: SystemPromptManager::new(),
            allow_sudo: Arc::new(RwLock::new(false)),
        }
    }

    /// Procesa un mensaje de usuario completo en una sesión, emitiendo `ServerEvent`s.
    /// El contexto RAG se inyecta SOLO en este turno y no se persiste en `session.history`.
    pub async fn process_message(
        &self,
        session: Arc<tokio::sync::Mutex<Session>>,
        raw_user_message: String,
        cancel: CancellationToken,
        tx: mpsc::Sender<ServerEvent>,
    ) {
        if raw_user_message.trim().is_empty() {
            return;
        }

        let _ = tx
            .send(ServerEvent::Thinking {
                content: "Consultando base de conocimiento y preparando respuesta...".to_string(),
            })
            .await;

        // 1. Hooks Lua de entrada
        let processed_user = {
            if let Ok(pm) = self.plugins.lock() {
                pm.run_user_hooks(&raw_user_message)
            } else {
                raw_user_message.clone()
            }
        };

        // 2. Consulta RAG (solo para este turno)
        let rag_context = {
            let rag = self.rag.read().await;
            rag.query(&processed_user, 3)
        };
        let has_rag = rag_context.is_some();
        let current_turn_content = if let Some(ctx) = rag_context {
            let _ = tx
                .send(ServerEvent::Thinking {
                    content: "Contexto RAG encontrado e inyectado.".to_string(),
                })
                .await;
            format!(
                "CONTEXTO RECUPERADO (RAG):\n{}\n\nCONSULTA DEL USUARIO:\n{}",
                ctx, processed_user
            )
        } else {
            processed_user.clone()
        };

        let cfg = self.config.read().await.clone();
        let (mode, prompt_messages) = {
            let sess = session.lock().await;
            let sys_prompt = self.prompt_manager.get_prompt(sess.mode, has_rag);
            let msgs = sess.build_prompt_messages(
                sys_prompt,
                current_turn_content,
                cfg.ctx_size,
                cfg.max_history,
            );
            (sess.mode, msgs)
        };

        let opts = SamplingOptions {
            temperature: cfg.temperature,
            top_p: cfg.top_p,
            top_k: cfg.top_k,
            repeat_penalty: cfg.repeat_penalty,
        };

        let tx_tok = tx.clone();
        let stream_res = self
            .llm
            .stream_chat(prompt_messages, opts, cancel.clone(), move |tok| {
                let _ = tx_tok.try_send(ServerEvent::Token {
                    content: tok.to_string(),
                });
            })
            .await;

        {
            let mut sess = session.lock().await;
            sess.finish_generation();
        }

        match stream_res {
            Ok(mut full_text) => {
                if cancel.is_cancelled() {
                    if !full_text.is_empty() {
                        let mut sess = session.lock().await;
                        sess.history.push(ChatMessage {
                            role: "user".to_string(),
                            content: raw_user_message,
                        });
                        sess.history.push(ChatMessage {
                            role: "assistant".to_string(),
                            content: full_text.clone(),
                        });
                    }
                    let _ = tx
                        .send(ServerEvent::Done {
                            full_response: full_text,
                        })
                        .await;
                    return;
                }

                // Hooks Lua de salida
                if let Ok(pm) = self.plugins.lock() {
                    full_text = pm.run_assistant_hooks(&full_text);
                }

                // Guardar mensaje ORIGINAL del usuario (sin RAG) + respuesta del asistente
                {
                    let mut sess = session.lock().await;
                    sess.history.push(ChatMessage {
                        role: "user".to_string(),
                        content: raw_user_message,
                    });
                    sess.history.push(ChatMessage {
                        role: "assistant".to_string(),
                        content: full_text.clone(),
                    });
                    if sess.history.len() > cfg.max_history * 2 {
                        let excess = sess.history.len() - cfg.max_history * 2;
                        sess.history.drain(0..excess);
                    }
                }

                // Extraer y guardar bloques de código
                let mut blocks = self.extractor.extract_blocks(&full_text);
                if !blocks.is_empty() {
                    let save_ok = self.extractor.save_all(&mut blocks, &cfg.output_dir).is_ok();
                    if save_ok {
                        let _ = tx
                            .send(ServerEvent::CodeSaved {
                                files: blocks.clone(),
                            })
                            .await;
                        let _ = tx.send(ServerEvent::FilesChanged).await;
                    }

                    // Proponer comandos shell al controlador de Sandbox (siempre con veredicto y plan)
                    let allow_sudo = *self.allow_sudo.read().await;
                    for b in &blocks {
                        let lang = b.language.to_lowercase();
                        let is_shell = matches!(
                            lang.as_str(),
                            "bash" | "sh" | "zsh" | "shell" | "powershell" | "ps1"
                        );
                        if !is_shell {
                            continue;
                        }
                        let cmd_clean = b
                            .code
                            .lines()
                            .filter(|l| !l.trim().starts_with('#'))
                            .collect::<Vec<&str>>()
                            .join("\n")
                            .trim()
                            .to_string();
                        if cmd_clean.is_empty() {
                            continue;
                        }
                        let verdict = self.sandbox.validate_command(&cmd_clean, allow_sudo);
                        let plan = if mode == crate::core::protocol::Mode::Sandbox
                            || OBJECTIVE_RE.is_match(&full_text)
                        {
                            Some(parse_execution_plan(
                                &full_text,
                                &cmd_clean,
                                &verdict.detected_tools,
                            ))
                        } else {
                            None
                        };
                        let id = PROPOSAL_COUNTER.fetch_add(1, Ordering::Relaxed);
                        let _ = tx
                            .send(ServerEvent::CommandProposed {
                                id,
                                command: cmd_clean,
                                verdict,
                                plan,
                            })
                            .await;
                    }
                }

                let _ = tx
                    .send(ServerEvent::Done {
                        full_response: full_text,
                    })
                    .await;
            }
            Err(e) => {
                let _ = tx.send(ServerEvent::Error { message: e }).await;
            }
        }
    }
}
