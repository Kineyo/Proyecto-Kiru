mod cli;
mod code_extractor;
mod config;
mod core;
mod file_manager;
mod gui;
mod llm;
mod paths;
mod pentest;
mod plugins;
mod rag;
mod sandbox;
mod system_prompt;

use clap::{Parser, Subcommand};
use std::io::{self, Write};
use std::sync::Arc;
use tokio::sync::RwLock;

use config::AppConfig;
use core::engine::ChatEngine;
use gui::browser::open_browser;
use gui::security::SecurityConfig;
use gui::server::{create_router, AppState};
use llm::catalog::{find_model_spec, get_hauhau_catalog};
use llm::{list_installed_models, setup::setup_llama, DownloadCoordinator, LlamaManager};
use paths::KiruPaths;
use pentest::PentestAuditor;
use plugins::PluginManager;
use rag::RagEngine;

#[derive(Parser)]
#[command(
    name = "kiru",
    version = "3.0.0",
    about = "Kiru AI v3.0 — Asistente portable (GUI + CLI) con llama.cpp, Lua y Sandbox"
)]
struct Cli {
    /// Inicia la interfaz gráfica nativa (Iced, sin WebView)
    #[arg(long, global = true)]
    gui: bool,

    /// Inicia la consola interactiva TUI (/help, /model, /server, /sandbox, /config)
    #[arg(long, global = true)]
    cli: bool,

    /// Inicia el servidor API/WebSocket en segundo plano sin abrir ventana ni navegador
    #[arg(long, global = true)]
    headless: bool,

    /// Usa llama.cpp (llama-server) como backend (por defecto)
    #[arg(long, global = true)]
    llama: bool,

    /// Usa Ollama como backend
    #[arg(long, global = true)]
    ollama: bool,

    /// Modelo activo (ruta GGUF para llama.cpp o nombre para Ollama)
    #[arg(long, global = true)]
    model: Option<String>,

    /// Modelo Scout ligero para Etapa 1 de Arquitectura de Calor (ej. gemma-3-270m-it)
    #[arg(long, global = true)]
    scout_model: Option<String>,

    /// Modelo Analista para Etapa 2 de Arquitectura de Calor (4B/7B/9B)
    #[arg(long, global = true)]
    analyst_model: Option<String>,

    /// URL del servidor Ollama (por defecto http://127.0.0.1:11434)
    #[arg(long, global = true)]
    ollama_url: Option<String>,

    /// URL externa de llama-server (desactiva gestión automática)
    #[arg(long, global = true)]
    llama_url: Option<String>,

    /// Ruta al binario llama-server
    #[arg(long, global = true)]
    llama_bin: Option<String>,

    /// Puerto interno para llama-server (por defecto 8089)
    #[arg(long, global = true)]
    llama_port: Option<u16>,

    /// Puerto HTTP para el modo headless/serve
    #[arg(long, global = true)]
    port: Option<u16>,

    /// Host de escucha (por defecto 127.0.0.1)
    #[arg(long, global = true)]
    host: Option<String>,

    /// Permite enlazar en una dirección distinta a loopback (riesgo de exposición)
    #[arg(long, global = true)]
    i_know_what_im_doing: bool,

    /// Activa el modo Sandbox por defecto
    #[arg(long, global = true)]
    sandbox: bool,

    /// Desactiva la ejecución de comandos en Sandbox
    #[arg(long, global = true)]
    no_sandbox: bool,

    /// Directorio de trabajo del Sandbox
    #[arg(long, global = true)]
    sandbox_dir: Option<String>,

    /// Permite acceso a red dentro del Sandbox (por defecto true)
    #[arg(long, global = true)]
    sandbox_net: bool,

    /// Bloquea acceso a red dentro del Sandbox (--unshare-net en bwrap)
    #[arg(long, global = true)]
    no_sandbox_net: bool,

    /// Timeout en segundos para comandos del Sandbox
    #[arg(long, global = true)]
    sandbox_timeout: Option<u64>,

    /// Habilita Sudo Controlado al iniciar
    #[arg(long, global = true)]
    allow_sudo: bool,

    /// Modo inicial del asistente (code|docs|general|sandbox)
    #[arg(long, global = true)]
    mode: Option<String>,

    /// Tamaño de contexto en tokens (num_ctx / -c)
    #[arg(long, global = true)]
    ctx_size: Option<usize>,

    /// Capas en GPU (-ngl: auto, all o entero)
    #[arg(long, global = true)]
    gpu_layers: Option<String>,

    /// Hilos de CPU para llama-server (-t)
    #[arg(long, global = true)]
    threads: Option<u32>,

    /// Temperatura de muestreo (0.0 - 2.0)
    #[arg(long, global = true)]
    temp: Option<f32>,

    /// Top-P de muestreo (0.0 - 1.0)
    #[arg(long, global = true)]
    top_p: Option<f32>,

    /// Top-K de muestreo
    #[arg(long, global = true)]
    top_k: Option<u32>,

    /// Penalización por repetición
    #[arg(long, global = true)]
    repeat_penalty: Option<f32>,

    /// Máximo de turnos en historial
    #[arg(long, global = true)]
    max_history: Option<usize>,

    /// Límite de bytes de salida en Sandbox
    #[arg(long, global = true)]
    max_output_bytes: Option<usize>,

    /// Directorio raíz portable (sobrescribe KIRU_HOME)
    #[arg(long, global = true)]
    home: Option<String>,

    /// Directorio de salida para código extraído
    #[arg(long, global = true)]
    output_dir: Option<String>,

    /// Directorio de documentos Markdown para RAG
    #[arg(long, global = true)]
    rag_dir: Option<String>,

    /// Directorio de plugins Lua
    #[arg(long, global = true)]
    plugins_dir: Option<String>,

    /// Omite la carga de plugins Lua
    #[arg(long, global = true)]
    no_plugins: bool,

    /// Omite la indexación RAG al iniciar
    #[arg(long, global = true)]
    no_rag: bool,

    /// Salida detallada en consola
    #[arg(short, long, global = true)]
    verbose: bool,

    /// Salida mínima en consola
    #[arg(short, long, global = true)]
    quiet: bool,

    /// Formato JSON en subcomandos compatibles
    #[arg(long, global = true)]
    json: bool,

    /// No abrir navegador en modo serve/gui web
    #[arg(long, global = true)]
    no_browser: bool,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Inicia la interfaz gráfica nativa (Iced)
    Gui,
    /// Inicia el servidor web/API (usa --no-browser para no abrir navegador)
    Serve,
    /// Inicia el servidor en modo headless (API + WebSocket)
    Headless,
    /// Inicia la consola interactiva TUI
    Cli,
    /// Ejecuta una auditoría local de seguridad
    Audit,
    /// Lista modelos GGUF instalados y catálogo HauhauCS
    Models,
    /// Descarga un modelo del catálogo HauhauCS a ~/kiru/models/
    Pull {
        /// ID del modelo (ej. qwen3.5-4b, qwen3.5-2b)
        id: String,
    },
    /// Lista plugins Lua cargados y estado de policy.lua
    Plugins,
    /// Descarga e instala llama-server en ~/kiru/bin/
    SetupLlama,
    /// Ejecuta un comando único en el Sandbox
    Run {
        /// Comando a ejecutar
        cmd: String,
    },
    /// Envía una consulta única al modelo activo
    Ask {
        /// Prompt para el modelo
        prompt: String,
    },
    /// Ejecuta la Arquitectura de Calor (Scout 270M → Analista 4B/7B+ → confirmación Sandbox)
    Thermal {
        /// Objetivo, ruta o descripción opcional (la auditoría local se incluye)
        target: Option<String>,
    },
    /// Muestra la configuración actual en JSON
    Config,
    /// Lista los archivos generados en output/
    Files,
    /// Muestra estadísticas de la base RAG
    Rag,
    /// Muestra versión e información de compilación
    Version,
}

async fn bind_with_fallback(host: &str, start_port: u16) -> Result<(tokio::net::TcpListener, u16), String> {
    for offset in 0..10u16 {
        let port = start_port.saturating_add(offset);
        let addr = format!("{}:{}", host, port);
        match tokio::net::TcpListener::bind(&addr).await {
            Ok(l) => return Ok((l, port)),
            Err(e) if offset < 9 && e.kind() == io::ErrorKind::AddrInUse => continue,
            Err(e) => return Err(format!("No se pudo enlazar {}: {}", addr, e)),
        }
    }
    Err(format!("No se encontró un puerto libre desde {}", start_port))
}

async fn build_engine(
    paths: KiruPaths,
    config: AppConfig,
    no_rag: bool,
    no_plugins: bool,
    allow_sudo: bool,
) -> Arc<ChatEngine> {
    let rag_dir = config.rag_docs_dir.clone();
    let plugins_dir = config.plugins_dir.clone();
    let policy_path = paths.policy_lua();

    let cfg_arc = Arc::new(RwLock::new(config));
    let llm = Arc::new(LlamaManager::new(paths.clone(), Arc::clone(&cfg_arc)));

    let rag_engine = if no_rag {
        RagEngine::default()
    } else {
        tokio::task::spawn_blocking(move || RagEngine::new(&rag_dir))
            .await
            .unwrap_or_default()
    };
    let rag_arc = Arc::new(RwLock::new(rag_engine));

    let plugins_arc = if no_plugins {
        PluginManager::disabled(&plugins_dir, &policy_path)
    } else {
        PluginManager::shared(&plugins_dir, &policy_path)
    };
    let engine = Arc::new(ChatEngine::new(paths, cfg_arc, llm, rag_arc, plugins_arc));
    if allow_sudo {
        *engine.allow_sudo.write().await = true;
    }
    engine
}

async fn wait_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut sigterm = signal(SignalKind::terminate()).expect("No se pudo registrar SIGTERM");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = sigterm.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let paths = match &cli.home {
        Some(h) => KiruPaths::from_root(h),
        None => KiruPaths::discover(),
    };
    let _ = paths.ensure_all();

    let mut config = AppConfig::load(&paths);
    let _ = config.ensure_dirs();
    if let Some(p) = cli.port {
        config.server_port = p;
    }
    if let Some(h) = cli.host {
        config.server_host = h;
    }
    if cli.ollama {
        config.backend = "ollama".to_string();
    } else if cli.llama {
        config.backend = "llama".to_string();
    }
    if let Some(m) = cli.model {
        config.active_model = Some(m);
    }
    if let Some(sm) = cli.scout_model {
        config.scout_model = Some(sm);
    }
    if let Some(am) = cli.analyst_model {
        config.analyst_model = Some(am);
    }
    if let Some(u) = cli.ollama_url {
        config.ollama_url = u;
    }
    if let Some(u) = cli.llama_url {
        config.llama_url = Some(u);
    }
    if let Some(b) = cli.llama_bin {
        config.llama_server_bin = Some(b);
    }
    if let Some(lp) = cli.llama_port {
        config.llama_port = lp;
    }
    if cli.no_sandbox {
        config.sandbox_enabled = false;
    } else if cli.sandbox {
        config.sandbox_enabled = true;
        config.default_mode = "sandbox".to_string();
    }
    if let Some(sd) = cli.sandbox_dir {
        config.sandbox_dir = sd;
    }
    if cli.no_sandbox_net {
        config.sandbox_network = false;
    } else if cli.sandbox_net {
        config.sandbox_network = true;
    }
    if let Some(st) = cli.sandbox_timeout {
        config.sandbox_timeout_secs = st;
    }
    if let Some(mode) = cli.mode {
        config.default_mode = mode;
    }
    if let Some(c) = cli.ctx_size {
        config.ctx_size = c;
    }
    if let Some(g) = cli.gpu_layers {
        config.gpu_layers = g;
    }
    if let Some(t) = cli.threads {
        config.threads = Some(t);
    }
    if let Some(t) = cli.temp {
        config.temperature = t;
    }
    if let Some(p) = cli.top_p {
        config.top_p = p;
    }
    if let Some(k) = cli.top_k {
        config.top_k = k;
    }
    if let Some(r) = cli.repeat_penalty {
        config.repeat_penalty = r;
    }
    if let Some(mh) = cli.max_history {
        config.max_history = mh;
    }
    if let Some(mo) = cli.max_output_bytes {
        config.max_output_bytes = mo;
    }
    if let Some(od) = cli.output_dir {
        config.output_dir = od;
    }
    if let Some(rd) = cli.rag_dir {
        config.rag_docs_dir = rd;
    }
    if let Some(pd) = cli.plugins_dir {
        config.plugins_dir = pd;
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    let no_rag = cli.no_rag;
    let no_plugins = cli.no_plugins;
    let allow_sudo = cli.allow_sudo;
    let verbose = cli.verbose;
    let quiet = cli.quiet;
    let json = cli.json;
    let no_browser = cli.no_browser;
    let allow_non_loopback = cli.i_know_what_im_doing;

    if cli.headless {
        return rt.block_on(run_gui_server(
            paths,
            config,
            allow_non_loopback,
            false,
            no_rag,
            no_plugins,
            allow_sudo,
            quiet,
            verbose,
        ));
    }
    if cli.cli {
        let engine = rt.block_on(build_engine(paths, config, no_rag, no_plugins, allow_sudo));
        rt.block_on(cli::repl::run_repl(engine));
        return Ok(());
    }
    if cli.gui {
        let initial_cfg = config.clone();
        let engine = rt.block_on(build_engine(paths, config, no_rag, no_plugins, allow_sudo));
        let res = gui::iced_app::run_iced_gui(Arc::clone(&engine), initial_cfg, rt.handle().clone());
        rt.block_on(engine.llm.stop());
        res?;
        return Ok(());
    }

    match cli.command {
        Some(Commands::Audit) => {
            let report = rt.block_on(async { tokio::task::spawn_blocking(PentestAuditor::full_audit).await })?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!("Auditoría local Kiru ({})", report.timestamp);
                println!("  Root/Admin: {} (EUID: {})", report.privileges.is_root, report.privileges.euid);
                println!("  Sudo:       {}", report.privileges.sudo_status);
                println!("  SUID:       {} binarios únicos", report.privileges.suid_binaries_count);
                println!("  Kernel:     {} ({})", report.kernel.release, report.kernel.arch);
                println!("  Interfaces: {}", report.network_interfaces.len());
            }
            Ok(())
        }
        Some(Commands::Models) => {
            let installed = list_installed_models(&paths.models());
            let catalog = get_hauhau_catalog();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "models_dir": paths.models().to_string_lossy(),
                        "installed": installed,
                        "catalog": catalog
                    }))?
                );
            } else {
                println!("Directorio de modelos: {}", paths.models().display());
                println!("\nInstalados ({}):", installed.len());
                for m in installed {
                    println!("  - {} ({}) -> {}", m.name, m.size_human, m.path);
                }
                println!("\nCatálogo HauhauCS:");
                for spec in catalog {
                    let star = if spec.recommended { "⭐ " } else { "   " };
                    println!("  {}{:<20} {:<14} {}", star, spec.id, spec.ssd_size, spec.name);
                }
            }
            Ok(())
        }
        Some(Commands::Pull { id }) => {
            let Some(spec) = find_model_spec(&id) else {
                eprintln!("Error: modelo '{}' no encontrado en el catálogo.", id);
                std::process::exit(1);
            };
            let downloader = DownloadCoordinator::new();
            let res = rt.block_on(downloader.pull_spec(&spec, &paths.models(), |u| {
                if !quiet {
                    print!("\r{} ({}%)          ", u.status, u.percent);
                    let _ = io::stdout().flush();
                }
            }));
            match res {
                Ok(dest) => {
                    if !quiet {
                        println!("\n✅ Modelo guardado en {}", dest.display());
                    }
                    config.active_model = Some(dest.to_string_lossy().to_string());
                    let _ = config.save(&paths);
                    Ok(())
                }
                Err(e) => {
                    eprintln!("\n❌ {}", e);
                    std::process::exit(1);
                }
            }
        }
        Some(Commands::Plugins) => {
            let mgr_arc = if no_plugins {
                PluginManager::disabled(&config.plugins_dir, paths.policy_lua())
            } else {
                PluginManager::shared(&config.plugins_dir, paths.policy_lua())
            };
            let mgr = mgr_arc.lock().unwrap();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "plugins_dir": config.plugins_dir,
                        "policy_lua_active": mgr.has_policy(),
                        "plugins": mgr.list(),
                        "errors": mgr.load_errors
                    }))?
                );
            } else {
                println!("Directorio de plugins: {}", config.plugins_dir);
                println!("policy.lua: {}", if mgr.has_policy() { "activa" } else { "no presente" });
                for p in mgr.list() {
                    println!("  - {} v{} ({}) — {}", p.name, p.version, p.file, p.description);
                }
                for err in &mgr.load_errors {
                    eprintln!("  ⚠️  {}", err);
                }
            }
            Ok(())
        }
        Some(Commands::SetupLlama) => match rt.block_on(setup_llama(&paths)) {
            Ok(bin) => {
                println!("✅ llama-server instalado en {}", bin.display());
                Ok(())
            }
            Err(e) => {
                eprintln!("❌ {}", e);
                std::process::exit(1);
            }
        },
        Some(Commands::Cli) => {
            let engine = rt.block_on(build_engine(paths, config, no_rag, no_plugins, allow_sudo));
            rt.block_on(cli::repl::run_repl(engine));
            Ok(())
        }
        Some(Commands::Serve) => rt.block_on(run_gui_server(
            paths,
            config,
            allow_non_loopback,
            !no_browser,
            no_rag,
            no_plugins,
            allow_sudo,
            quiet,
            verbose,
        )),
        Some(Commands::Headless) => rt.block_on(run_gui_server(
            paths,
            config,
            allow_non_loopback,
            false,
            no_rag,
            no_plugins,
            allow_sudo,
            quiet,
            verbose,
        )),
        Some(Commands::Run { cmd }) => {
            let sandbox_dir = config.sandbox_dir.clone();
            let sandbox_opts = crate::sandbox::SandboxOptions {
                enabled: config.sandbox_enabled,
                allow_sudo,
                sudo_password: None,
                confirmed: true,
                network: config.sandbox_network,
                timeout_secs: config.sandbox_timeout_secs,
                max_output_bytes: config.max_output_bytes,
            };
            let res = rt.block_on(async {
                let engine = build_engine(paths, config, no_rag, no_plugins, allow_sudo).await;
                engine.sandbox.execute(&cmd, &sandbox_dir, sandbox_opts).await
            });
            if json {
                println!("{}", serde_json::to_string_pretty(&res)?);
            } else {
                print!("{}{}", res.stdout, res.stderr);
            }
            Ok(())
        }
        Some(Commands::Ask { prompt }) => {
            let start_llama = config.backend == "llama" && !config.is_external_llama();
            let mode = crate::core::protocol::Mode::parse_loose(&config.default_mode)
                .unwrap_or(crate::core::protocol::Mode::Code);
            rt.block_on(async {
                let engine = build_engine(paths, config, no_rag, no_plugins, allow_sudo).await;
                if start_llama {
                    engine
                        .llm
                        .start_configured_model(move |st| {
                            if verbose && !quiet {
                                eprintln!("[LLM] {:?}: {}", st.state, st.message);
                            }
                        })
                        .await;
                }
                let sess = Arc::new(tokio::sync::Mutex::new(crate::core::session::Session::new(mode)));
                let (tx, mut rx) = tokio::sync::mpsc::channel(128);
                let cancel = tokio_util::sync::CancellationToken::new();
                let eng_c = Arc::clone(&engine);
                tokio::spawn(async move {
                    eng_c.process_message(sess, prompt, cancel, tx).await;
                });
                while let Some(ev) = rx.recv().await {
                    match ev {
                        crate::core::protocol::ServerEvent::Token { content } => {
                            print!("{}", content);
                            let _ = io::stdout().flush();
                        }
                        crate::core::protocol::ServerEvent::Error { message } => {
                            eprintln!("\nError: {}", message);
                            break;
                        }
                        crate::core::protocol::ServerEvent::Done { .. } => {
                            println!();
                            break;
                        }
                        _ => {}
                    }
                }
                if start_llama {
                    engine.llm.stop().await;
                }
            });
            Ok(())
        }
        Some(Commands::Thermal { target }) => {
            let tgt = target.unwrap_or_default();
            rt.block_on(async {
                let engine = build_engine(paths, config, no_rag, no_plugins, allow_sudo).await;
                let (tx, mut rx) = tokio::sync::mpsc::channel(256);
                let cancel = tokio_util::sync::CancellationToken::new();
                let eng_c = Arc::clone(&engine);
                let task = tokio::spawn(async move {
                    crate::core::thermal::ThermalPipeline::run(eng_c, tgt, true, cancel, tx).await;
                });
                let mut proposed: Option<(String, bool)> = None;
                let mut last_scout = String::new();
                let mut last_analyst = String::new();
                let mut last_heat = crate::core::protocol::HeatLevel::Cold;
                while let Some(ev) = rx.recv().await {
                    if let crate::core::protocol::ServerEvent::ThermalUpdate {
                        phase,
                        heat,
                        scout_report,
                        analyst_response,
                        proposed_script,
                        verdict,
                        status,
                        ..
                    } = ev
                    {
                        last_heat = heat;
                        if !scout_report.is_empty() {
                            last_scout = scout_report;
                        }
                        if !analyst_response.is_empty() {
                            last_analyst = analyst_response;
                        }
                        if let Some(s) = proposed_script {
                            let allowed = verdict.as_ref().map(|v| v.allowed).unwrap_or(false);
                            proposed = Some((s, allowed));
                        }
                        if !quiet && matches!(phase, crate::core::protocol::ThermalPhase::ScoutDone | crate::core::protocol::ThermalPhase::AnalystDone | crate::core::protocol::ThermalPhase::Error) {
                            eprintln!("[CALOR: {}] {}", last_heat.label(), status);
                        }
                    }
                }
                let _ = task.await;
                engine.llm.stop().await;
                println!("=== Etapa 1: Scout (CALOR: {}) ===\n{}\n", last_heat.label(), last_scout);
                println!("=== Etapa 2: Analista ===\n{}\n", last_analyst);
                if let Some((script, allowed)) = proposed {
                    println!("=== Script propuesto (Firewall OK: {}) ===\n{}\n", allowed, script);
                    if allowed {
                        print!("¿Ejecutar verificación en Sandbox? [s/N]: ");
                        let _ = io::stdout().flush();
                        let mut ans = String::new();
                        if io::stdin().read_line(&mut ans).is_ok()
                            && matches!(ans.trim().to_lowercase().as_str(), "s" | "si" | "sí" | "y" | "yes")
                        {
                            let cfg = engine.config.read().await.clone();
                            let res = engine
                                .sandbox
                                .execute(
                                    &script,
                                    &cfg.sandbox_dir,
                                    crate::sandbox::SandboxOptions {
                                        enabled: cfg.sandbox_enabled,
                                        allow_sudo: false,
                                        sudo_password: None,
                                        confirmed: true,
                                        network: cfg.sandbox_network,
                                        timeout_secs: cfg.sandbox_timeout_secs,
                                        max_output_bytes: cfg.max_output_bytes,
                                    },
                                )
                                .await;
                            print!("{}{}", res.stdout, res.stderr);
                        }
                    }
                }
            });
            Ok(())
        }
        Some(Commands::Config) => {
            println!("{}", serde_json::to_string_pretty(&config)?);
            Ok(())
        }
        Some(Commands::Files) => {
            let fm = crate::file_manager::FileManager::new();
            let (files, stats) = fm.list_with_stats(&config.output_dir);
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({ "files": files, "stats": stats }))?
                );
            } else {
                for f in files {
                    println!("{} ({}) [{}]", f.name, f.size_human, f.modified);
                }
            }
            Ok(())
        }
        Some(Commands::Rag) => {
            let rag = if no_rag {
                RagEngine::default()
            } else {
                RagEngine::new(&config.rag_docs_dir)
            };
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "rag_dir": config.rag_docs_dir,
                        "enabled": !no_rag,
                        "chunks": rag.total_chunks()
                    }))?
                );
            } else {
                println!(
                    "RAG dir: {} | Habilitado: {} | Chunks: {}",
                    config.rag_docs_dir,
                    !no_rag,
                    rag.total_chunks()
                );
            }
            Ok(())
        }
        Some(Commands::Version) => {
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "name": "kiru",
                        "version": env!("CARGO_PKG_VERSION"),
                        "os": std::env::consts::OS,
                        "arch": std::env::consts::ARCH
                    }))?
                );
            } else {
                println!(
                    "Kiru AI v{} ({}/{})",
                    env!("CARGO_PKG_VERSION"),
                    std::env::consts::OS,
                    std::env::consts::ARCH
                );
            }
            Ok(())
        }
        Some(Commands::Gui) | None => {
            let initial_cfg = config.clone();
            let engine = rt.block_on(build_engine(paths, config, no_rag, no_plugins, allow_sudo));
            let res =
                gui::iced_app::run_iced_gui(Arc::clone(&engine), initial_cfg, rt.handle().clone());
            rt.block_on(engine.llm.stop());
            res?;
            Ok(())
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_gui_server(
    paths: KiruPaths,
    config: AppConfig,
    allow_non_loopback: bool,
    launch_browser: bool,
    no_rag: bool,
    no_plugins: bool,
    allow_sudo: bool,
    quiet: bool,
    verbose: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if !config.is_loopback_host() && !allow_non_loopback {
        eprintln!(
            "⚠️  ADVERTENCIA DE SEGURIDAD: Intentando exponer Kiru en '{}' (no loopback).\n\
             Si realmente deseas hacerlo, añade --i-know-what-im-doing.",
            config.server_host
        );
        std::process::exit(1);
    }

    let host = config.server_host.clone();
    let desired_port = config.server_port;
    let backend_label = config.backend.clone();
    let sandbox_enabled = config.sandbox_enabled;
    let engine = build_engine(paths.clone(), config, no_rag, no_plugins, allow_sudo).await;

    let sec = SecurityConfig::generate(allow_non_loopback);
    let state = Arc::new(AppState::new(Arc::clone(&engine), sec));
    let router = create_router(state);

    let (listener, actual_port) = bind_with_fallback(&host, desired_port).await?;
    let url = format!("http://{}:{}", host, actual_port);

    if !quiet {
        let rag_chunks = engine.rag.read().await.total_chunks();
        let plugin_count = engine.plugins.lock().map(|p| p.list().len()).unwrap_or(0);
        println!("============================================================");
        println!("✦ Kiru AI v3.0 — Portable Studio (Rust + Lua + {})", backend_label);
        println!("============================================================");
        println!("  🌐 URL:          {}", url);
        println!("  📁 KIRU_HOME:    {}", paths.root.display());
        println!("  🤖 Modelos GGUF: {}", paths.models().display());
        println!(
            "  🛡️  Sandbox:      {} ({})",
            if sandbox_enabled { "activo" } else { "deshabilitado" },
            engine.sandbox.default_isolation().label()
        );
        println!("  📚 RAG chunks:   {}", rag_chunks);
        println!("  🧩 Plugins Lua:  {}", plugin_count);
        if verbose {
            println!("  🔐 Sudo inicial: {}", allow_sudo);
        }
        println!("============================================================");
    }

    // Arrancar backend LLM en segundo plano sin bloquear el servidor web.
    let engine_llm = Arc::clone(&engine);
    tokio::spawn(async move {
        engine_llm
            .llm
            .start_configured_model(move |st| {
                if !quiet && (verbose || st.state != crate::core::protocol::LlmState::Stopped) {
                    println!("  [LLM] {:?}: {}", st.state, st.message);
                }
            })
            .await;
    });

    if launch_browser {
        open_browser(&url);
    }

    axum::serve(listener, router)
        .with_graceful_shutdown(wait_shutdown_signal())
        .await?;

    if !quiet {
        println!("\nApagando Kiru y backend LLM...");
    }
    engine.llm.stop().await;
    Ok(())
}
