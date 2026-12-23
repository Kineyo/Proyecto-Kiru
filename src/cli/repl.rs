use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap},
    Terminal,
};
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::core::engine::ChatEngine;
use crate::core::protocol::{Mode, ServerEvent};
use crate::core::session::Session;
use crate::llm::catalog::{find_model_spec, get_hauhau_catalog};
use crate::llm::{list_installed_models, DownloadCoordinator};
use crate::pentest::PentestAuditor;
use crate::sandbox::SandboxOptions;

const KIRU_NODES_LOGO: &[&str] = &[
    "      (o)-------(o)      ╦╔═ ╦ ╦═╗ ╦ ╦",
    "     /   \\     /   \\     ╠╩╗ ║ ╠╦╝ ║ ║",
    "   (o)---(KIRU)---(o)    ╩ ╩ ╩ ╩╚═ ╚═╝",
    "     \\   /     \\   /     v3.0 · Portable AI",
    "      (o)-------(o)      llama.cpp · Lua · Sandbox",
];

#[derive(Clone)]
struct UiLine {
    role: String,
    text: String,
}

struct TuiModel {
    lines: Vec<UiLine>,
    input: String,
    history: Vec<String>,
    history_idx: usize,
    scroll: u16,
    is_generating: bool,
    status_msg: String,
    mode: Mode,
    backend: String,
    active_model: String,
    isolation: String,
    allow_sudo: bool,
    should_quit: bool,
    spinner_tick: usize,
}

impl TuiModel {
    fn push_system(&mut self, msg: impl Into<String>) {
        self.lines.push(UiLine {
            role: "system".to_string(),
            text: msg.into(),
        });
    }

    fn push_user(&mut self, msg: impl Into<String>) {
        self.lines.push(UiLine {
            role: "user".to_string(),
            text: msg.into(),
        });
    }

    fn append_assistant_token(&mut self, tok: &str) {
        if let Some(last) = self.lines.last_mut() {
            if last.role == "assistant" {
                last.text.push_str(tok);
                return;
            }
        }
        self.lines.push(UiLine {
            role: "assistant".to_string(),
            text: tok.to_string(),
        });
    }
}

pub async fn run_repl(engine: Arc<ChatEngine>) {
    let cfg_init = engine.config.read().await.clone();
    let initial_mode = Mode::parse_loose(&cfg_init.default_mode).unwrap_or(Mode::Code);
    let session = Arc::new(tokio::sync::Mutex::new(Session::new(initial_mode)));
    let downloader = DownloadCoordinator::new();

    let mut model = TuiModel {
        lines: Vec::new(),
        input: String::new(),
        history: Vec::new(),
        history_idx: 0,
        scroll: 0,
        is_generating: false,
        status_msg: "Listo. Escribe /help para ver los comandos.".to_string(),
        mode: initial_mode,
        backend: cfg_init.backend.clone(),
        active_model: cfg_init
            .active_model
            .as_deref()
            .and_then(|p| std::path::Path::new(p).file_name().and_then(|s| s.to_str()))
            .unwrap_or("sin modelo")
            .to_string(),
        isolation: engine.sandbox.default_isolation().label().to_string(),
        allow_sudo: *engine.allow_sudo.read().await,
        should_quit: false,
        spinner_tick: 0,
    };

    model.push_system("Bienvenido a Kiru CLI v3.0. Usa /help, /model, /server, /sandbox, /config.");

    if cfg_init.backend == "llama" {
        let eng_c = Arc::clone(&engine);
        tokio::spawn(async move {
            eng_c.llm.start_configured_model(|_| {}).await;
        });
    }

    enable_raw_mode().expect("No se pudo activar raw mode");
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen).expect("No se pudo entrar en pantalla alterna");
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend).expect("No se pudo crear terminal ratatui");

    let (ev_tx, mut ev_rx) = mpsc::channel::<ServerEvent>(256);
    let mut active_cancel: Option<CancellationToken> = None;

    while !model.should_quit {
        model.spinner_tick = model.spinner_tick.wrapping_add(1);

        // Drenar eventos del motor sin bloquear la UI
        while let Ok(ev) = ev_rx.try_recv() {
            match ev {
                ServerEvent::Thinking { content } => {
                    model.status_msg = content;
                }
                ServerEvent::Token { content } => {
                    model.append_assistant_token(&content);
                }
                ServerEvent::CodeSaved { files } => {
                    model.push_system(format!("💾 {} archivo(s) guardado(s) en output/", files.len()));
                }
                ServerEvent::CommandProposed { command, verdict, .. } => {
                    if verdict.allowed {
                        model.push_system(format!(
                            "⚡ Comando propuesto: `{}` (ejecuta con `/sandbox {}`)",
                            command, command
                        ));
                    } else {
                        model.push_system(format!("🛡️ Bloqueado: {}", verdict.reason));
                    }
                }
                ServerEvent::Error { message } => {
                    model.push_system(format!("❌ {}", message));
                    model.is_generating = false;
                    model.status_msg = "Error en generación".to_string();
                }
                ServerEvent::Done { .. } => {
                    model.is_generating = false;
                    model.status_msg = "Listo".to_string();
                }
                _ => {}
            }
        }

        terminal
            .draw(|f| draw_tui(f, &model))
            .expect("Error dibujando TUI");

        if event::poll(Duration::from_millis(50)).unwrap_or(false) {
            if let Ok(Event::Key(key)) = event::read() {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                match (key.code, key.modifiers) {
                    (KeyCode::Char('c'), KeyModifiers::CONTROL) => {
                        if model.is_generating {
                            if let Some(c) = active_cancel.take() {
                                c.cancel();
                            }
                            model.is_generating = false;
                            model.status_msg = "Generación detenida".to_string();
                        } else {
                            model.should_quit = true;
                        }
                    }
                    (KeyCode::Esc, _) => {
                        if model.is_generating {
                            if let Some(c) = active_cancel.take() {
                                c.cancel();
                            }
                            model.is_generating = false;
                            model.status_msg = "Generación detenida".to_string();
                        } else {
                            model.should_quit = true;
                        }
                    }
                    (KeyCode::PageUp, _) => {
                        model.scroll = model.scroll.saturating_add(4);
                    }
                    (KeyCode::PageDown, _) => {
                        model.scroll = model.scroll.saturating_sub(4);
                    }
                    (KeyCode::Up, _) => {
                        if !model.history.is_empty() && model.history_idx > 0 {
                            model.history_idx -= 1;
                            model.input = model.history[model.history_idx].clone();
                        }
                    }
                    (KeyCode::Down, _) => {
                        if model.history_idx + 1 < model.history.len() {
                            model.history_idx += 1;
                            model.input = model.history[model.history_idx].clone();
                        } else {
                            model.history_idx = model.history.len();
                            model.input.clear();
                        }
                    }
                    (KeyCode::Backspace, _) => {
                        model.input.pop();
                    }
                    (KeyCode::Char(c), _) => {
                        model.input.push(c);
                    }
                    (KeyCode::Enter, _) => {
                        let cmd = model.input.trim().to_string();
                        model.input.clear();
                        if cmd.is_empty() {
                            continue;
                        }
                        model.history.push(cmd.clone());
                        model.history_idx = model.history.len();
                        model.scroll = 0;

                        if cmd.starts_with('/') {
                            handle_slash_command(
                                &cmd,
                                &mut model,
                                &engine,
                                &session,
                                &downloader,
                            )
                            .await;
                        } else if !model.is_generating {
                            model.push_user(&cmd);
                            model.is_generating = true;
                            model.status_msg = "Generando respuesta...".to_string();
                            let cancel = session.lock().await.start_generation();
                            active_cancel = Some(cancel.clone());
                            let eng_c = Arc::clone(&engine);
                            let sess_c = Arc::clone(&session);
                            let tx_c = ev_tx.clone();
                            tokio::spawn(async move {
                                eng_c.process_message(sess_c, cmd, cancel, tx_c).await;
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    let _ = disable_raw_mode();
    let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
    let _ = terminal.show_cursor();
    engine.llm.stop().await;
}

async fn handle_slash_command(
    cmd: &str,
    model: &mut TuiModel,
    engine: &Arc<ChatEngine>,
    session: &Arc<tokio::sync::Mutex<Session>>,
    downloader: &DownloadCoordinator,
) {
    let mut parts = cmd.splitn(2, ' ');
    let head = parts.next().unwrap_or("");
    let arg = parts.next().unwrap_or("").trim();

    match head {
        "/exit" | "/quit" => {
            model.should_quit = true;
        }
        "/clear" => {
            session.lock().await.clear();
            model.lines.clear();
            model.push_system("Historial limpiado.");
        }
        "/help" => {
            model.push_system(
                "Comandos disponibles:\n\
                 /help                 Muestra esta ayuda\n\
                 /model [idx|id]       Lista modelos o activa uno (ej. /model 0)\n\
                 /pull <id>            Descarga un GGUF de HauhauCS a ~/kiru/models/\n\
                 /server [status|stop] Estado del backend LLM (llama/ollama) o detenerlo\n\
                 /sandbox <cmd>        Ejecuta un comando en el Sandbox aislado\n\
                 /thermal [objetivo]   Ejecuta Arquitectura de Calor (Scout 270M → Analista → Verificación)\n\
                 /sudo <on|off>        Activa o desactiva Sudo Controlado\n\
                 /config [key val]     Muestra o cambia configuración\n\
                 /mode <code|docs|general|sandbox>  Cambia el modo del asistente\n\
                 /audit                Auditoría rápida de seguridad\n\
                 /plugins              Lista plugins Lua cargados\n\
                 /clear | /exit        Limpiar chat o salir",
            );
        }
        "/mode" => {
            if let Some(m) = Mode::parse_loose(arg) {
                session.lock().await.mode = m;
                model.mode = m;
                model.push_system(format!("Modo cambiado a: {}", m.as_str()));
            } else {
                model.push_system("Uso: /mode <code|docs|general|sandbox>");
            }
        }
        "/model" => {
            let installed = list_installed_models(&engine.paths.models());
            if arg.is_empty() {
                let mut out = format!("Modelos GGUF en {}:\n", engine.paths.models().display());
                if installed.is_empty() {
                    out.push_str("  (ninguno instalado)\n");
                } else {
                    for (i, m) in installed.iter().enumerate() {
                        out.push_str(&format!("  [{}] {} ({})\n", i, m.name, m.size_human));
                    }
                }
                out.push_str("Catálogo HauhauCS (/pull <id>): ");
                let ids: Vec<String> = get_hauhau_catalog().into_iter().map(|s| s.id).collect();
                out.push_str(&ids.join(", "));
                model.push_system(out);
            } else {
                let target = if let Ok(idx) = arg.parse::<usize>() {
                    installed.get(idx).map(|m| PathBuf::from(&m.path))
                } else {
                    Some(PathBuf::from(arg))
                };
                match target {
                    Some(p) => match engine.llm.switch_model(&p).await {
                        Ok(st) => {
                            model.active_model = p
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("modelo")
                                .to_string();
                            model.push_system(format!("✅ {}", st.message));
                        }
                        Err(e) => model.push_system(format!("❌ {}", e)),
                    },
                    None => model.push_system("Índice de modelo inválido."),
                }
            }
        }
        "/pull" => {
            if let Some(spec) = find_model_spec(arg) {
                model.push_system(format!("Descargando {} ({})...", spec.name, spec.ssd_size));
                match downloader.pull_spec(&spec, &engine.paths.models(), |_| {}).await {
                    Ok(p) => {
                        model.push_system(format!("✅ Descargado en {}", p.display()));
                        if let Ok(st) = engine.llm.switch_model(&p).await {
                            model.active_model = spec.id;
                            model.push_system(format!("✅ {}", st.message));
                        }
                    }
                    Err(e) => model.push_system(format!("❌ {}", e)),
                }
            } else {
                model.push_system("Uso: /pull <id> (ej. /pull qwen3.5-2b)");
            }
        }
        "/server" => {
            if arg == "stop" {
                engine.llm.stop().await;
                model.push_system("Servidor LLM detenido.");
            } else {
                let st = engine.llm.status().await;
                model.push_system(format!(
                    "Backend: {} | Estado: {:?} | URL: {} | {}",
                    model.backend, st.state, st.base_url, st.message
                ));
            }
        }
        "/sandbox" => {
            if arg.is_empty() {
                model.push_system(format!(
                    "Sandbox activo (aislamiento: {}). Uso: /sandbox <comando>",
                    model.isolation
                ));
            } else {
                let cfg = engine.config.read().await.clone();
                let res = engine
                    .sandbox
                    .execute(
                        arg,
                        &cfg.sandbox_dir,
                        SandboxOptions {
                            enabled: cfg.sandbox_enabled,
                            allow_sudo: model.allow_sudo,
                            sudo_password: None,
                            confirmed: true,
                            network: cfg.sandbox_network,
                            timeout_secs: cfg.sandbox_timeout_secs,
                            max_output_bytes: cfg.max_output_bytes,
                        },
                    )
                    .await;
                let mut out = format!(
                    "[Exit {:?} · {}ms · {}]\n",
                    res.exit_code,
                    res.execution_time_ms,
                    res.isolation.label()
                );
                if !res.stdout.is_empty() {
                    out.push_str(&res.stdout);
                }
                if !res.stderr.is_empty() {
                    out.push_str(&res.stderr);
                }
                model.push_system(out.trim_end().to_string());
            }
        }
        "/thermal" => {
            model.push_system("Iniciando Arquitectura de Calor (Etapa 1 Scout 270M → Etapa 2 Analista)...");
            let (tx_t, mut rx_t) = mpsc::channel::<ServerEvent>(128);
            let eng_c = Arc::clone(engine);
            let target = arg.to_string();
            let cancel = CancellationToken::new();
            tokio::spawn(async move {
                crate::core::thermal::ThermalPipeline::run(eng_c, target, true, cancel, tx_t).await;
            });
            let mut last_scout = String::new();
            let mut last_analyst = String::new();
            let mut final_script: Option<String> = None;
            let mut last_status = String::new();
            while let Some(ev) = rx_t.recv().await {
                if let ServerEvent::ThermalUpdate {
                    scout_report,
                    analyst_response,
                    proposed_script,
                    status,
                    phase,
                    ..
                } = ev
                {
                    if !scout_report.is_empty() {
                        last_scout = scout_report;
                    }
                    if !analyst_response.is_empty() {
                        last_analyst = analyst_response;
                    }
                    if proposed_script.is_some() {
                        final_script = proposed_script;
                    }
                    last_status = status;
                    if matches!(phase, crate::core::protocol::ThermalPhase::Error | crate::core::protocol::ThermalPhase::AnalystDone) {
                        break;
                    }
                }
            }
            if !last_scout.is_empty() {
                model.push_system(format!("◆ [Scout 270M]\n{}", last_scout));
            }
            if !last_analyst.is_empty() {
                model.push_system(format!("◆ [Analista]\n{}", last_analyst));
            }
            if let Some(script) = final_script {
                model.push_system(format!("Script listo. Ejecútalo con: /sandbox {}", script));
            } else {
                model.push_system(last_status);
            }
        }
        "/sudo" => match arg.to_lowercase().as_str() {
            "on" | "true" | "1" => {
                *engine.allow_sudo.write().await = true;
                model.allow_sudo = true;
                model.push_system("⚠️ Sudo Controlado activado (usa con extrema precaución).");
            }
            "off" | "false" | "0" => {
                *engine.allow_sudo.write().await = false;
                model.allow_sudo = false;
                model.push_system("Sudo Controlado desactivado.");
            }
            _ => {
                model.push_system(format!(
                    "Sudo actual: {}. Uso: /sudo <on|off>",
                    if model.allow_sudo { "ON" } else { "OFF" }
                ));
            }
        },
        "/config" => {
            if arg.is_empty() {
                let cfg = engine.config.read().await.clone();
                model.push_system(format!(
                    "backend={} | port={} | ctx={} | sandbox={}\nUsa `/config <clave> <valor>` para editar.",
                    cfg.backend, cfg.server_port, cfg.ctx_size, cfg.sandbox_dir
                ));
            } else {
                let mut kv = arg.splitn(2, ' ');
                let k = kv.next().unwrap_or("");
                let v = kv.next().unwrap_or("");
                let mut cfg = engine.config.write().await;
                match cfg.apply_setting(k, v) {
                    Ok(()) => {
                        let _ = cfg.save(&engine.paths);
                        model.backend = cfg.backend.clone();
                        model.push_system(format!("✅ {} = {}", k, v));
                    }
                    Err(e) => model.push_system(format!("❌ {}", e)),
                }
            }
        }
        "/audit" => {
            let rep = tokio::task::spawn_blocking(PentestAuditor::full_audit)
                .await
                .unwrap();
            model.push_system(format!(
                "EUID: {} | Root: {} | SUID únicos: {} | Kernel: {}",
                rep.privileges.euid,
                rep.privileges.is_root,
                rep.privileges.suid_binaries_count,
                rep.kernel.release
            ));
        }
        "/plugins" => {
            if let Ok(pm) = engine.plugins.lock() {
                let list: Vec<String> = pm
                    .list()
                    .into_iter()
                    .map(|p| format!("{} v{}", p.name, p.version))
                    .collect();
                model.push_system(format!(
                    "policy.lua: {} | plugins: {}",
                    pm.has_policy(),
                    if list.is_empty() {
                        "(ninguno)".to_string()
                    } else {
                        list.join(", ")
                    }
                ));
            }
        }
        _ => {
            model.push_system(format!("Comando desconocido '{}'. Usa /help.", head));
        }
    }
}

fn draw_tui(f: &mut ratatui::Frame, model: &TuiModel) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(7),
            Constraint::Min(6),
            Constraint::Length(3),
            Constraint::Length(1),
        ])
        .split(f.area());

    // 1. Header con logo ASCII de nodos interconectados
    let logo_lines: Vec<Line> = KIRU_NODES_LOGO
        .iter()
        .map(|l| {
            Line::from(Span::styled(
                *l,
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ))
        })
        .collect();
    let header = Paragraph::new(logo_lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Magenta))
            .title(" ✦ KIRU STUDIO "),
    );
    f.render_widget(header, chunks[0]);

    // 2. Chat / Output
    let mut chat_lines: Vec<Line> = Vec::new();
    for item in &model.lines {
        let (prefix, color) = match item.role.as_str() {
            "user" => ("Tú > ", Color::Green),
            "assistant" => ("Kiru ✦ ", Color::Cyan),
            _ => ("• ", Color::Yellow),
        };
        for (idx, sub) in item.text.lines().enumerate() {
            if idx == 0 {
                chat_lines.push(Line::from(vec![
                    Span::styled(prefix, Style::default().fg(color).add_modifier(Modifier::BOLD)),
                    Span::raw(sub),
                ]));
            } else {
                chat_lines.push(Line::from(Span::raw(format!("  {}", sub))));
            }
        }
    }
    let chat = Paragraph::new(chat_lines)
        .wrap(Wrap { trim: false })
        .scroll((model.scroll, 0))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::DarkGray))
                .title(format!(
                    " Modo: {} · Backend: {} · Modelo: {} ",
                    model.mode.as_str(),
                    model.backend,
                    model.active_model
                )),
        );
    f.render_widget(chat, chunks[1]);

    // 3. Input
    let spinner = if model.is_generating {
        let frames = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
        frames[model.spinner_tick % frames.len()]
    } else {
        ">"
    };
    let input = Paragraph::new(format!("{} {}", spinner, model.input)).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Cyan))
            .title(" Mensaje o /comando (/help /model /server /sandbox /config) "),
    );
    f.render_widget(input, chunks[2]);

    // 4. Status bar
    let status = Paragraph::new(Line::from(vec![
        Span::styled(
            format!(" [{}] ", model.isolation),
            Style::default().fg(Color::Green),
        ),
        Span::styled(&model.status_msg, Style::default().fg(Color::Gray)),
        Span::styled(
            "  |  Esc/Ctrl+C: Salir/Detener",
            Style::default().fg(Color::DarkGray),
        ),
    ]));
    f.render_widget(status, chunks[3]);
}
