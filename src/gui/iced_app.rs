use iced::widget::{
    button, column, container, horizontal_space, row, scrollable, text, text_input, Column, Row,
};
use iced::{
    Alignment, Background, Border, Color, Element, Font, Length, Shadow, Subscription, Task,
    Theme, Vector,
};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::config::AppConfig;
use crate::core::engine::ChatEngine;
use crate::core::protocol::{HeatLevel, InstalledModel, Mode, ServerEvent, ThermalPhase};
use crate::core::session::Session;
use crate::core::thermal::{display_model_name, pick_thermal_models, ThermalPipeline};
use crate::llm::catalog::{find_model_spec, get_hauhau_catalog, HauhauModelSpec};
use crate::llm::{list_installed_models, DownloadCoordinator};
use crate::pentest::{FullAuditReport, PentestAuditor};
use crate::plugins::PluginInfo;
use crate::sandbox::{SafetyVerdict, SandboxOptions, SandboxResult};

// ===== Paleta Cyberpunk / Studio Oscuro =====
const BG_APP: Color = Color::from_rgb(9.0 / 255.0, 13.0 / 255.0, 22.0 / 255.0);
const BG_SIDEBAR: Color = Color::from_rgb(14.0 / 255.0, 20.0 / 255.0, 34.0 / 255.0);
const BG_CARD: Color = Color::from_rgb(19.0 / 255.0, 27.0 / 255.0, 46.0 / 255.0);
const BG_CARD_ALT: Color = Color::from_rgb(15.0 / 255.0, 22.0 / 255.0, 38.0 / 255.0);
const BG_TERM: Color = Color::from_rgb(8.0 / 255.0, 12.0 / 255.0, 20.0 / 255.0);
const BORDER_SUBTLE: Color = Color::from_rgb(31.0 / 255.0, 45.0 / 255.0, 74.0 / 255.0);

const TEXT_PRIMARY: Color = Color::from_rgb(236.0 / 255.0, 242.0 / 255.0, 255.0 / 255.0);
const TEXT_MUTED: Color = Color::from_rgb(144.0 / 255.0, 162.0 / 255.0, 194.0 / 255.0);
const TEXT_DIM: Color = Color::from_rgb(98.0 / 255.0, 116.0 / 255.0, 148.0 / 255.0);

const ACCENT_CYAN: Color = Color::from_rgb(0.0, 229.0 / 255.0, 1.0);
const ACCENT_VIOLET: Color = Color::from_rgb(168.0 / 255.0, 85.0 / 255.0, 247.0 / 255.0);
const ACCENT_EMERALD: Color = Color::from_rgb(16.0 / 255.0, 185.0 / 255.0, 129.0 / 255.0);
const ACCENT_AMBER: Color = Color::from_rgb(245.0 / 255.0, 158.0 / 255.0, 11.0 / 255.0);
const ACCENT_HEAT: Color = Color::from_rgb(244.0 / 255.0, 63.0 / 255.0, 94.0 / 255.0);
const ACCENT_ORANGE: Color = Color::from_rgb(249.0 / 255.0, 115.0 / 255.0, 22.0 / 255.0);

fn alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

fn heat_color(heat: HeatLevel) -> Color {
    match heat {
        HeatLevel::Cold => ACCENT_CYAN,
        HeatLevel::Warm => ACCENT_AMBER,
        HeatLevel::Hot => ACCENT_ORANGE,
        HeatLevel::Critical => ACCENT_HEAT,
    }
}

fn card_box<'a>(
    content: impl Into<Element<'a, Message>>,
    border_color: Color,
    bg: Color,
    pad: u16,
) -> Element<'a, Message> {
    container(content)
        .padding(pad)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                radius: 10.0.into(),
                width: 1.0,
                color: border_color,
            },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.28),
                offset: Vector::new(0.0, 3.0),
                blur_radius: 10.0,
            },
            ..Default::default()
        })
        .into()
}

fn status_badge<'a>(label: String, color: Color) -> Element<'a, Message> {
    container(text(label).size(11).color(color))
        .padding([4, 10])
        .style(move |_| container::Style {
            background: Some(Background::Color(alpha(color, 0.14))),
            border: Border {
                radius: 12.0.into(),
                width: 1.0,
                color: alpha(color, 0.45),
            },
            ..Default::default()
        })
        .into()
}

fn pill_btn<'a>(
    label: &'a str,
    active: bool,
    accent: Color,
    msg: Message,
) -> Element<'a, Message> {
    button(text(label).size(12))
        .padding([6, 12])
        .style(move |_, status| {
            let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if active {
                    alpha(accent, 0.22)
                } else if hover {
                    alpha(accent, 0.12)
                } else {
                    BG_CARD_ALT
                })),
                text_color: if active || hover { accent } else { TEXT_MUTED },
                border: Border {
                    radius: 8.0.into(),
                    width: 1.0,
                    color: if active {
                        accent
                    } else if hover {
                        alpha(accent, 0.5)
                    } else {
                        BORDER_SUBTLE
                    },
                },
                ..Default::default()
            }
        })
        .on_press(msg)
        .into()
}

fn primary_btn<'a>(label: &'a str, msg: Message) -> Element<'a, Message> {
    button(text(label).size(13))
        .padding([9, 16])
        .style(|_, status| {
            let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if hover {
                    alpha(ACCENT_CYAN, 0.34)
                } else {
                    alpha(ACCENT_CYAN, 0.22)
                })),
                text_color: ACCENT_CYAN,
                border: Border {
                    radius: 9.0.into(),
                    width: 1.0,
                    color: ACCENT_CYAN,
                },
                ..Default::default()
            }
        })
        .on_press(msg)
        .into()
}

fn danger_btn<'a>(label: &'a str, msg: Message) -> Element<'a, Message> {
    button(text(label).size(13))
        .padding([9, 16])
        .style(|_, status| {
            let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if hover {
                    alpha(ACCENT_HEAT, 0.34)
                } else {
                    alpha(ACCENT_HEAT, 0.20)
                })),
                text_color: ACCENT_HEAT,
                border: Border {
                    radius: 9.0.into(),
                    width: 1.0,
                    color: ACCENT_HEAT,
                },
                ..Default::default()
            }
        })
        .on_press(msg)
        .into()
}

fn dark_input_style(_theme: &Theme, status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused);
    text_input::Style {
        background: Background::Color(BG_TERM),
        border: Border {
            radius: 9.0.into(),
            width: 1.0,
            color: if focused { ACCENT_CYAN } else { BORDER_SUBTLE },
        },
        icon: TEXT_MUTED,
        placeholder: TEXT_DIM,
        value: TEXT_PRIMARY,
        selection: alpha(ACCENT_CYAN, 0.28),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Chat,
    Thermal,
    Models,
    Sandbox,
    Audit,
    Config,
}

#[derive(Debug, Clone)]
pub enum Message {
    SelectTab(Tab),
    InputChanged(String),
    QuickPrompt(String),
    SendChat,
    StopChat,
    SetMode(Mode),
    PollEvents,
    RefreshModels,
    UseModel(String),
    SetScoutModel(String),
    SetAnalystModel(String),
    PullModel(String),
    SandboxInputChanged(String),
    RunSandboxCmd(String),
    RunSandbox,
    ClearSandbox,
    RunAudit,
    AuditDone(FullAuditReport),
    SendAuditToThermal,
    ThermalTargetChanged(String),
    StartThermal,
    StopThermal,
    ConfirmThermalScript,
    ReloadPlugins,
    ClearChat,
}

#[derive(Clone)]
struct ChatBubble {
    role: String,
    content: String,
}

pub struct KiruIcedApp {
    engine: Arc<ChatEngine>,
    rt: tokio::runtime::Handle,
    downloader: DownloadCoordinator,
    session: Arc<tokio::sync::Mutex<Session>>,
    ev_tx: mpsc::Sender<ServerEvent>,
    ev_rx: Arc<tokio::sync::Mutex<mpsc::Receiver<ServerEvent>>>,

    tab: Tab,
    mode: Mode,
    input: String,
    messages: Vec<ChatBubble>,
    is_generating: bool,
    active_cancel: Option<CancellationToken>,
    status_text: String,

    installed_models: Vec<InstalledModel>,
    catalog: Vec<HauhauModelSpec>,
    active_model: Option<String>,
    scout_model: Option<String>,
    analyst_model: Option<String>,
    pull_status: String,

    sandbox_enabled: bool,
    sandbox_input: String,
    sandbox_output: String,

    last_audit: Option<FullAuditReport>,
    audit_output: String,

    plugins: Vec<PluginInfo>,
    policy_lua_active: bool,

    // Pipeline de Calor
    thermal_target: String,
    thermal_phase: ThermalPhase,
    thermal_heat: HeatLevel,
    thermal_scout_label: String,
    thermal_analyst_label: String,
    thermal_scout_report: String,
    thermal_analyst_response: String,
    thermal_script: Option<String>,
    thermal_verdict: Option<SafetyVerdict>,
    thermal_result: Option<SandboxResult>,
    thermal_status: String,
    thermal_cancel: Option<CancellationToken>,

    backend_name: String,
    isolation_label: String,
}

impl KiruIcedApp {
    fn new(
        engine: Arc<ChatEngine>,
        initial_cfg: AppConfig,
        rt: tokio::runtime::Handle,
    ) -> (Self, Task<Message>) {
        let (ev_tx, ev_rx) = mpsc::channel(512);
        let mode = Mode::parse_loose(&initial_cfg.default_mode).unwrap_or(Mode::Code);
        let installed = list_installed_models(&engine.paths.models());
        let isolation_label = if initial_cfg.sandbox_enabled {
            engine.sandbox.default_isolation().label().to_string()
        } else {
            "OFF".to_string()
        };
        let (auto_scout, auto_analyst) = pick_thermal_models(&initial_cfg, &installed);
        let (plugins, policy_lua_active) = engine
            .plugins
            .lock()
            .map(|pm| (pm.list(), pm.has_policy()))
            .unwrap_or_default();

        if initial_cfg.backend == "llama" && !initial_cfg.is_external_llama() {
            let eng_c = Arc::clone(&engine);
            rt.spawn(async move {
                eng_c.llm.start_configured_model(|_| {}).await;
            });
        }

        let app = Self {
            engine,
            rt,
            downloader: DownloadCoordinator::new(),
            session: Arc::new(tokio::sync::Mutex::new(Session::new(mode))),
            ev_tx,
            ev_rx: Arc::new(tokio::sync::Mutex::new(ev_rx)),
            tab: Tab::Chat,
            mode,
            input: String::new(),
            messages: Vec::new(),
            is_generating: false,
            active_cancel: None,
            status_text: "Listo".to_string(),
            installed_models: installed,
            catalog: get_hauhau_catalog(),
            active_model: initial_cfg.active_model,
            scout_model: initial_cfg.scout_model,
            analyst_model: initial_cfg.analyst_model,
            pull_status: String::new(),
            sandbox_enabled: initial_cfg.sandbox_enabled,
            sandbox_input: String::new(),
            sandbox_output: "[Kiru Sandbox v3.0] Listo para ejecutar comandos verificados.".to_string(),
            last_audit: None,
            audit_output: "Pulsa 'Ejecutar Auditoría' para inspeccionar privilegios, SUID, kernel y red."
                .to_string(),
            plugins,
            policy_lua_active,
            thermal_target: String::new(),
            thermal_phase: ThermalPhase::Idle,
            thermal_heat: HeatLevel::Cold,
            thermal_scout_label: display_model_name(auto_scout.as_deref()),
            thermal_analyst_label: display_model_name(auto_analyst.as_deref()),
            thermal_scout_report: String::new(),
            thermal_analyst_response: String::new(),
            thermal_script: None,
            thermal_verdict: None,
            thermal_result: None,
            thermal_status: "Listo para iniciar triaje Scout 270M → Analista 4B/7B/9B → Sandbox.".to_string(),
            thermal_cancel: None,
            backend_name: initial_cfg.backend,
            isolation_label,
        };
        (app, Task::none())
    }

    fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::SelectTab(t) => {
                self.tab = t;
                if t == Tab::Models {
                    self.installed_models = list_installed_models(&self.engine.paths.models());
                }
            }
            Message::InputChanged(s) => self.input = s,
            Message::QuickPrompt(p) => {
                self.input = p;
                return self.update(Message::SendChat);
            }
            Message::SetMode(m) => {
                self.mode = m;
                let sess = Arc::clone(&self.session);
                self.rt.spawn(async move {
                    sess.lock().await.mode = m;
                });
            }
            Message::ClearChat => {
                self.messages.clear();
                let sess = Arc::clone(&self.session);
                self.rt.spawn(async move {
                    sess.lock().await.clear();
                });
            }
            Message::StopChat => {
                if let Some(c) = self.active_cancel.take() {
                    c.cancel();
                }
                self.is_generating = false;
                self.status_text = "Generación detenida".to_string();
            }
            Message::SendChat => {
                let text = self.input.trim().to_string();
                if text.is_empty() || self.is_generating {
                    return Task::none();
                }
                self.input.clear();
                self.messages.push(ChatBubble {
                    role: "user".to_string(),
                    content: text.clone(),
                });
                self.is_generating = true;
                self.status_text = "Generando respuesta...".to_string();

                let cancel = CancellationToken::new();
                self.active_cancel = Some(cancel.clone());
                let eng = Arc::clone(&self.engine);
                let sess = Arc::clone(&self.session);
                let tx = self.ev_tx.clone();
                self.rt.spawn(async move {
                    eng.process_message(sess, text, cancel, tx).await;
                });
            }
            Message::PollEvents => {
                if let Ok(mut rx) = self.ev_rx.try_lock() {
                    while let Ok(ev) = rx.try_recv() {
                        match ev {
                            ServerEvent::Thinking { content } => self.status_text = content,
                            ServerEvent::Token { content } => {
                                if let Some(last) = self.messages.last_mut() {
                                    if last.role == "assistant" {
                                        last.content.push_str(&content);
                                        continue;
                                    }
                                }
                                self.messages.push(ChatBubble {
                                    role: "assistant".to_string(),
                                    content,
                                });
                            }
                            ServerEvent::CodeSaved { files } => {
                                self.messages.push(ChatBubble {
                                    role: "system".to_string(),
                                    content: format!("Archivos guardados en output/: {}", files.len()),
                                });
                            }
                            ServerEvent::SandboxResult(res) => {
                                let formatted = format!(
                                    "[Exit {:?} · {}ms · aislamiento: {}]\n{}{}",
                                    res.exit_code,
                                    res.execution_time_ms,
                                    res.isolation.label(),
                                    res.stdout,
                                    res.stderr
                                );
                                self.sandbox_output = formatted;
                                if matches!(self.thermal_phase, ThermalPhase::Verifying) {
                                    self.thermal_phase = ThermalPhase::Done;
                                    self.thermal_status = format!(
                                        "Verificación finalizada (Exit {:?}, {}).",
                                        res.exit_code,
                                        res.isolation.label()
                                    );
                                    self.thermal_result = Some(res);
                                }
                            }
                            ServerEvent::PullProgress {
                                file,
                                percent,
                                status,
                                ..
                            } => {
                                self.pull_status = format!("{} ({}%) — {}", file, percent, status);
                            }
                            ServerEvent::PullDone { id, ok, error } => {
                                if ok {
                                    self.pull_status = format!("Descarga completada: {}", id);
                                    self.installed_models =
                                        list_installed_models(&self.engine.paths.models());
                                } else {
                                    self.pull_status = format!(
                                        "Error descargando {}: {}",
                                        id,
                                        error.unwrap_or_default()
                                    );
                                }
                            }
                            ServerEvent::ThermalUpdate {
                                phase,
                                heat,
                                scout_model,
                                analyst_model,
                                scout_report,
                                analyst_response,
                                proposed_script,
                                verdict,
                                sandbox_result,
                                status,
                            } => {
                                self.thermal_phase = phase;
                                self.thermal_heat = heat;
                                self.thermal_scout_label = scout_model;
                                self.thermal_analyst_label = analyst_model;
                                self.thermal_scout_report = scout_report;
                                self.thermal_analyst_response = analyst_response;
                                if proposed_script.is_some() {
                                    self.thermal_script = proposed_script;
                                }
                                if verdict.is_some() {
                                    self.thermal_verdict = verdict;
                                }
                                if sandbox_result.is_some() {
                                    self.thermal_result = sandbox_result;
                                }
                                self.thermal_status = status;
                            }
                            ServerEvent::Error { message } => {
                                self.is_generating = false;
                                self.status_text = format!("Error: {}", message);
                                self.messages.push(ChatBubble {
                                    role: "system".to_string(),
                                    content: format!("Error: {}", message),
                                });
                            }
                            ServerEvent::Done { .. } => {
                                self.is_generating = false;
                                self.status_text = "Listo".to_string();
                            }
                            _ => {}
                        }
                    }
                }
            }
            Message::RefreshModels => {
                self.installed_models = list_installed_models(&self.engine.paths.models());
            }
            Message::UseModel(path) => {
                self.active_model = Some(path.clone());
                self.status_text = "Cambiando modelo principal...".to_string();
                let eng = Arc::clone(&self.engine);
                self.rt.spawn(async move {
                    let _ = eng.llm.switch_model(&PathBuf::from(path)).await;
                });
            }
            Message::SetScoutModel(path) => {
                self.scout_model = Some(path.clone());
                self.thermal_scout_label = display_model_name(Some(&path));
                let eng = Arc::clone(&self.engine);
                self.rt.spawn(async move {
                    let mut cfg = eng.config.write().await;
                    cfg.scout_model = Some(path);
                    let _ = cfg.save(&eng.paths);
                });
            }
            Message::SetAnalystModel(path) => {
                self.analyst_model = Some(path.clone());
                self.thermal_analyst_label = display_model_name(Some(&path));
                let eng = Arc::clone(&self.engine);
                self.rt.spawn(async move {
                    let mut cfg = eng.config.write().await;
                    cfg.analyst_model = Some(path);
                    let _ = cfg.save(&eng.paths);
                });
            }
            Message::PullModel(id) => {
                if let Some(spec) = find_model_spec(&id) {
                    self.pull_status = format!("Iniciando descarga de {}...", spec.name);
                    let dl = self.downloader.clone();
                    let models_dir = self.engine.paths.models();
                    let tx = self.ev_tx.clone();
                    self.rt.spawn(async move {
                        let tx_p = tx.clone();
                        let res = dl
                            .pull_spec(&spec, &models_dir, move |u| {
                                let _ = tx_p.try_send(ServerEvent::PullProgress {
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
                            Ok(_) => {
                                let _ = tx
                                    .send(ServerEvent::PullDone {
                                        id: spec.id,
                                        ok: true,
                                        error: None,
                                    })
                                    .await;
                            }
                            Err(e) => {
                                let _ = tx
                                    .send(ServerEvent::PullDone {
                                        id: spec.id,
                                        ok: false,
                                        error: Some(e),
                                    })
                                    .await;
                            }
                        }
                    });
                }
            }
            Message::SandboxInputChanged(s) => self.sandbox_input = s,
            Message::RunSandboxCmd(cmd) => {
                self.sandbox_input = cmd;
                return self.update(Message::RunSandbox);
            }
            Message::RunSandbox => {
                let cmd = self.sandbox_input.trim().to_string();
                if cmd.is_empty() {
                    return Task::none();
                }
                self.sandbox_input.clear();
                self.sandbox_output = format!("Ejecutando: {}", cmd);
                let eng = Arc::clone(&self.engine);
                let tx = self.ev_tx.clone();
                self.rt.spawn(async move {
                    let cfg = eng.config.read().await.clone();
                    let res = eng
                        .sandbox
                        .execute(
                            &cmd,
                            &cfg.sandbox_dir,
                            SandboxOptions {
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
                    let _ = tx.send(ServerEvent::SandboxResult(res)).await;
                });
            }
            Message::ClearSandbox => {
                self.sandbox_output = "[Consola limpia]".to_string();
            }
            Message::RunAudit => {
                self.audit_output = "Ejecutando auditoría local...".to_string();
                return Task::perform(
                    async {
                        tokio::task::spawn_blocking(PentestAuditor::full_audit)
                            .await
                            .unwrap()
                    },
                    Message::AuditDone,
                );
            }
            Message::AuditDone(rep) => {
                self.audit_output = serde_json::to_string_pretty(&rep).unwrap_or_default();
                self.last_audit = Some(rep);
            }
            Message::SendAuditToThermal => {
                self.tab = Tab::Thermal;
                if self.thermal_target.trim().is_empty() {
                    self.thermal_target =
                        "Revisar privilegios, binarios SUID y configuración de kernel.".to_string();
                }
                return self.update(Message::StartThermal);
            }
            Message::ThermalTargetChanged(s) => self.thermal_target = s,
            Message::StartThermal => {
                if matches!(
                    self.thermal_phase,
                    ThermalPhase::ScoutRunning | ThermalPhase::AnalystRunning | ThermalPhase::Verifying
                ) {
                    return Task::none();
                }
                let target = self.thermal_target.clone();
                let cancel = CancellationToken::new();
                self.thermal_cancel = Some(cancel.clone());
                self.thermal_scout_report.clear();
                self.thermal_analyst_response.clear();
                self.thermal_script = None;
                self.thermal_verdict = None;
                self.thermal_result = None;
                self.thermal_phase = ThermalPhase::ScoutRunning;
                self.thermal_status = "Iniciando Arquitectura de Calor...".to_string();

                let eng = Arc::clone(&self.engine);
                let tx = self.ev_tx.clone();
                self.rt.spawn(async move {
                    ThermalPipeline::run(eng, target, true, cancel, tx).await;
                });
            }
            Message::StopThermal => {
                if let Some(c) = self.thermal_cancel.take() {
                    c.cancel();
                }
                self.thermal_phase = ThermalPhase::Idle;
                self.thermal_status = "Pipeline detenido.".to_string();
            }
            Message::ConfirmThermalScript => {
                let Some(script) = self.thermal_script.clone() else {
                    return Task::none();
                };
                self.thermal_phase = ThermalPhase::Verifying;
                self.thermal_status = "Ejecutando script de verificación en Sandbox...".to_string();
                let eng = Arc::clone(&self.engine);
                let tx = self.ev_tx.clone();
                self.rt.spawn(async move {
                    let cfg = eng.config.read().await.clone();
                    let res = eng
                        .sandbox
                        .execute(
                            &script,
                            &cfg.sandbox_dir,
                            SandboxOptions {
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
                    let _ = tx.send(ServerEvent::SandboxResult(res)).await;
                });
            }
            Message::ReloadPlugins => {
                if let Ok(mut pm) = self.engine.plugins.lock() {
                    pm.reload();
                    self.plugins = pm.list();
                    self.policy_lua_active = pm.has_policy();
                }
            }
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Message> {
        iced::time::every(std::time::Duration::from_millis(50)).map(|_| Message::PollEvents)
    }

    fn view(&self) -> Element<'_, Message> {
        let nav_btn = |symbol: &'static str, label: &'static str, tab: Tab, accent: Color| {
            let active = self.tab == tab;
            button(
                row![
                    text(symbol)
                        .size(14)
                        .color(if active { accent } else { TEXT_DIM }),
                    text(label).size(13),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([10, 12])
            .style(move |_, status| {
                let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(Background::Color(if active {
                        alpha(accent, 0.14)
                    } else if hover {
                        BG_CARD
                    } else {
                        Color::TRANSPARENT
                    })),
                    text_color: if active {
                        TEXT_PRIMARY
                    } else if hover {
                        TEXT_PRIMARY
                    } else {
                        TEXT_MUTED
                    },
                    border: Border {
                        radius: 8.0.into(),
                        width: if active { 1.0 } else { 0.0 },
                        color: if active {
                            alpha(accent, 0.65)
                        } else {
                            Color::TRANSPARENT
                        },
                    },
                    ..Default::default()
                }
            })
            .on_press(Message::SelectTab(tab))
        };

        let status_card = card_box(
            column![
                row![
                    text("●").size(10).color(if self.sandbox_enabled {
                        ACCENT_EMERALD
                    } else {
                        ACCENT_HEAT
                    }),
                    text(format!("Backend: {}", self.backend_name))
                        .size(11)
                        .color(TEXT_PRIMARY),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                text(format!("Sandbox: {}", self.isolation_label))
                    .size(11)
                    .color(if self.sandbox_enabled {
                        ACCENT_EMERALD
                    } else {
                        ACCENT_AMBER
                    }),
                text(format!("Scout: {}", self.thermal_scout_label))
                    .size(11)
                    .color(TEXT_MUTED),
                text(format!("Analista: {}", self.thermal_analyst_label))
                    .size(11)
                    .color(TEXT_MUTED),
            ]
            .spacing(4),
            BORDER_SUBTLE,
            BG_CARD_ALT,
            10,
        );

        let sidebar = container(
            column![
                column![
                    text("✦ KIRU").size(22).color(ACCENT_CYAN),
                    text("PORTABLE STUDIO v3.0")
                        .size(10)
                        .color(ACCENT_VIOLET),
                ]
                .spacing(2),
                column![
                    nav_btn("▸", "Asistente AI", Tab::Chat, ACCENT_CYAN),
                    nav_btn("◆", "Pipeline Calor", Tab::Thermal, ACCENT_HEAT),
                    nav_btn("◎", "Modelos & Hub", Tab::Models, ACCENT_VIOLET),
                    nav_btn("»", "Sandbox", Tab::Sandbox, ACCENT_EMERALD),
                    nav_btn("◈", "Auditoría", Tab::Audit, ACCENT_AMBER),
                    nav_btn("≡", "Configuración", Tab::Config, TEXT_MUTED),
                ]
                .spacing(6),
                iced::widget::vertical_space(),
                status_card,
            ]
            .spacing(16)
            .width(216)
            .height(Length::Fill),
        )
        .padding(16)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(BG_SIDEBAR)),
            border: Border {
                width: 1.0,
                color: BORDER_SUBTLE,
                radius: 0.0.into(),
            },
            ..Default::default()
        });

        let view_title = match self.tab {
            Tab::Chat => "Asistente AI",
            Tab::Thermal => "Arquitectura de Calor",
            Tab::Models => "Modelos GGUF & Hub",
            Tab::Sandbox => "Sandbox Terminal",
            Tab::Audit => "Auditoría de Seguridad",
            Tab::Config => "Configuración & Plugins",
        };

        let top_bar = container(
            row![
                text(view_title).size(18).color(TEXT_PRIMARY),
                horizontal_space(),
                status_badge(
                    format!("CALOR: {}", self.thermal_heat.label()),
                    heat_color(self.thermal_heat),
                ),
                status_badge(format!("LLM: {}", self.backend_name), ACCENT_CYAN),
                status_badge(
                    format!("SBX: {}", self.isolation_label),
                    if self.sandbox_enabled {
                        ACCENT_EMERALD
                    } else {
                        ACCENT_AMBER
                    },
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([12, 18])
        .width(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(BG_SIDEBAR)),
            border: Border {
                width: 1.0,
                color: BORDER_SUBTLE,
                radius: 0.0.into(),
            },
            ..Default::default()
        });

        let main_content: Element<'_, Message> = match self.tab {
            Tab::Chat => self.view_chat(),
            Tab::Thermal => self.view_thermal(),
            Tab::Models => self.view_models(),
            Tab::Sandbox => self.view_sandbox(),
            Tab::Audit => self.view_audit(),
            Tab::Config => self.view_config(),
        };

        let workspace = column![
            top_bar,
            container(main_content)
                .padding(18)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(|_| container::Style {
                    background: Some(Background::Color(BG_APP)),
                    ..Default::default()
                }),
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        row![sidebar, workspace].into()
    }

    fn view_chat(&self) -> Element<'_, Message> {
        let mode_row = row![
            pill_btn("Código", self.mode == Mode::Code, ACCENT_CYAN, Message::SetMode(Mode::Code)),
            pill_btn(
                "Sandbox",
                self.mode == Mode::Sandbox,
                ACCENT_EMERALD,
                Message::SetMode(Mode::Sandbox)
            ),
            pill_btn("Docs", self.mode == Mode::Docs, ACCENT_VIOLET, Message::SetMode(Mode::Docs)),
            pill_btn(
                "General",
                self.mode == Mode::General,
                ACCENT_AMBER,
                Message::SetMode(Mode::General)
            ),
            horizontal_space(),
            pill_btn("Limpiar", false, TEXT_MUTED, Message::ClearChat),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let content_area: Element<'_, Message> = if self.messages.is_empty() {
            let quick_card = |tag: &'static str, title: &'static str, desc: &'static str, accent: Color, msg: Message| {
                button(
                    column![
                        text(tag).size(11).color(accent),
                        text(title).size(14).color(TEXT_PRIMARY),
                        text(desc).size(12).color(TEXT_MUTED),
                    ]
                    .spacing(4),
                )
                .padding(14)
                .width(Length::Fill)
                .style(move |_, status| {
                    let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: Some(Background::Color(if hover {
                            alpha(accent, 0.12)
                        } else {
                            BG_CARD
                        })),
                        border: Border {
                            radius: 10.0.into(),
                            width: 1.0,
                            color: if hover { accent } else { BORDER_SUBTLE },
                        },
                        ..Default::default()
                    }
                })
                .on_press(msg)
            };

            container(
                column![
                    text("✦ Kiru Portable Studio").size(30).color(ACCENT_CYAN),
                    text("Rust + Lua 5.4 · llama.cpp / Ollama · Arquitectura de Calor")
                        .size(13)
                        .color(TEXT_MUTED),
                    row![
                        quick_card(
                            "◆ PIPELINE TÉRMICO",
                            "Triaje 270M + Verificación",
                            "Lanza Gemma 3 270M como Scout y escala al modelo 4B/7B/9B.",
                            ACCENT_HEAT,
                            Message::SelectTab(Tab::Thermal),
                        ),
                        quick_card(
                            "» SANDBOX BWRAP",
                            "Diagnóstico aislado",
                            "Prepara un plan de ejecución seguro para auditar el entorno.",
                            ACCENT_EMERALD,
                            Message::QuickPrompt(
                                "Prepara un Plan de Ejecución para revisar arquitectura, memoria y puertos abiertos en el Sandbox.".to_string()
                            ),
                        ),
                    ]
                    .spacing(12),
                    row![
                        quick_card(
                            "▸ INGENIERÍA",
                            "Servidor Tokio en Rust",
                            "Genera un servidor TCP concurrente con manejo de errores.",
                            ACCENT_CYAN,
                            Message::QuickPrompt(
                                "Escribe un servidor TCP concurrente en Rust con Tokio y manejo robusto de errores.".to_string()
                            ),
                        ),
                        quick_card(
                            "◎ PLUGINS LUA",
                            "Crear complemento rápido",
                            "Redacta un plugin seguro para ~/kiru/plugins/*.lua.",
                            ACCENT_VIOLET,
                            Message::QuickPrompt(
                                "Escribe un plugin en Lua 5.4 para Kiru (sin os/io) que formatee resúmenes técnicos.".to_string()
                            ),
                        ),
                    ]
                    .spacing(12),
                ]
                .spacing(16)
                .max_width(780)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
        } else {
            let mut chat_col = Column::new().spacing(10).width(Length::Fill);
            for m in &self.messages {
                let (label, accent) = match m.role.as_str() {
                    "user" => ("TÚ", ACCENT_EMERALD),
                    "assistant" => ("KIRU ✦", ACCENT_CYAN),
                    _ => ("SISTEMA", ACCENT_AMBER),
                };
                chat_col = chat_col.push(card_box(
                    column![
                        text(label).size(11).color(accent),
                        text(&m.content).size(14).color(TEXT_PRIMARY),
                    ]
                    .spacing(5),
                    alpha(accent, 0.35),
                    if m.role == "user" { BG_CARD_ALT } else { BG_CARD },
                    12,
                ));
            }
            scrollable(chat_col).height(Length::Fill).into()
        };

        let mut input_row = row![
            text_input("Escribe tu consulta técnica o tarea...", &self.input)
                .on_input(Message::InputChanged)
                .on_submit(Message::SendChat)
                .padding(11)
                .style(dark_input_style)
                .width(Length::Fill),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        if self.is_generating {
            input_row = input_row.push(danger_btn("Detener", Message::StopChat));
        } else {
            input_row = input_row.push(primary_btn("Enviar ▸", Message::SendChat));
        }

        column![
            mode_row,
            content_area,
            input_row,
            text(&self.status_text).size(11).color(TEXT_DIM),
        ]
        .spacing(12)
        .into()
    }

    fn view_thermal(&self) -> Element<'_, Message> {
        let hc = heat_color(self.thermal_heat);
        let is_running = matches!(
            self.thermal_phase,
            ThermalPhase::ScoutRunning | ThermalPhase::AnalystRunning | ThermalPhase::Verifying
        );

        let step1_active = matches!(self.thermal_phase, ThermalPhase::ScoutRunning);
        let step1_done = matches!(
            self.thermal_phase,
            ThermalPhase::ScoutDone
                | ThermalPhase::AnalystRunning
                | ThermalPhase::AnalystDone
                | ThermalPhase::Verifying
                | ThermalPhase::Done
        );
        let step2_active = matches!(self.thermal_phase, ThermalPhase::AnalystRunning);
        let step2_done = matches!(
            self.thermal_phase,
            ThermalPhase::AnalystDone | ThermalPhase::Verifying | ThermalPhase::Done
        );
        let step3_active = matches!(self.thermal_phase, ThermalPhase::Verifying);
        let step3_done = matches!(self.thermal_phase, ThermalPhase::Done);

        let step_card = |num: &'static str, title: &'static str, subtitle: &str, active: bool, done: bool, accent: Color| {
            let border = if active {
                accent
            } else if done {
                alpha(ACCENT_EMERALD, 0.7)
            } else {
                BORDER_SUBTLE
            };
            card_box(
                column![
                    row![
                        status_badge(
                            if done {
                                format!("{} LISTO", num)
                            } else if active {
                                format!("{} ACTIVO", num)
                            } else {
                                num.to_string()
                            },
                            if done {
                                ACCENT_EMERALD
                            } else if active {
                                accent
                            } else {
                                TEXT_DIM
                            },
                        ),
                        text(title).size(13).color(TEXT_PRIMARY),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    text(subtitle.to_string()).size(11).color(TEXT_MUTED),
                ]
                .spacing(4),
                border,
                BG_CARD,
                10,
            )
        };

        let steps = row![
            step_card(
                "[1]",
                "Scout (270M)",
                &self.thermal_scout_label,
                step1_active,
                step1_done,
                ACCENT_AMBER,
            ),
            step_card(
                "[2]",
                "Analista (4B/7B+)",
                &self.thermal_analyst_label,
                step2_active,
                step2_done,
                ACCENT_HEAT,
            ),
            step_card(
                "[3]",
                "Sandbox",
                &self.isolation_label,
                step3_active,
                step3_done,
                ACCENT_EMERALD,
            ),
        ]
        .spacing(10);

        let mut controls = row![
            text_input(
                "Describe objetivo, archivo o servicio a auditar (la auditoría local se incluye automáticamente)...",
                &self.thermal_target,
            )
            .on_input(Message::ThermalTargetChanged)
            .on_submit(Message::StartThermal)
            .padding(10)
            .style(dark_input_style)
            .width(Length::Fill),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        if is_running {
            controls = controls.push(danger_btn("Detener", Message::StopThermal));
        } else {
            controls = controls.push(primary_btn("Iniciar Pipeline Calor", Message::StartThermal));
        }

        let scout_panel = card_box(
            column![
                row![
                    text("◆ Etapa 1 — Reporte de Triaje (Scout)").size(13).color(ACCENT_AMBER),
                    horizontal_space(),
                    status_badge(format!("CALOR: {}", self.thermal_heat.label()), hc),
                ]
                .align_y(Alignment::Center),
                scrollable(
                    text(if self.thermal_scout_report.is_empty() {
                        "Sin reporte aún. Pulsa 'Iniciar Pipeline Calor'."
                    } else {
                        &self.thermal_scout_report
                    })
                    .size(12)
                    .color(TEXT_PRIMARY)
                )
                .height(Length::Fill),
            ]
            .spacing(8)
            .height(Length::Fill),
            alpha(ACCENT_AMBER, 0.45),
            BG_CARD,
            12,
        );

        let mut analyst_col = column![
            text("◆ Etapa 2 — Análisis y Script de Verificación").size(13).color(ACCENT_HEAT),
            scrollable(
                text(if self.thermal_analyst_response.is_empty() {
                    "Esperando reporte del Scout para generar comprobaciones..."
                } else {
                    &self.thermal_analyst_response
                })
                .size(12)
                .color(TEXT_PRIMARY)
            )
            .height(Length::FillPortion(2)),
        ]
        .spacing(8)
        .height(Length::Fill);

        if let Some(script) = &self.thermal_script {
            let allowed = self.thermal_verdict.as_ref().map(|v| v.allowed).unwrap_or(false);
            let reason = self
                .thermal_verdict
                .as_ref()
                .map(|v| v.reason.as_str())
                .unwrap_or("");
            let action_el: Element<'_, Message> = if allowed {
                primary_btn("Confirmar y Ejecutar en Sandbox", Message::ConfirmThermalScript)
            } else {
                status_badge(format!("BLOQUEADO: {}", reason), ACCENT_HEAT)
            };
            analyst_col = analyst_col.push(card_box(
                column![
                    row![
                        text("Script propuesto (solo lectura / diagnóstico)").size(11).color(ACCENT_CYAN),
                        horizontal_space(),
                        status_badge(
                            if allowed { "FIREWALL OK" } else { "BLOQUEADO" }.to_string(),
                            if allowed { ACCENT_EMERALD } else { ACCENT_HEAT },
                        ),
                    ]
                    .align_y(Alignment::Center),
                    text(script).font(Font::MONOSPACE).size(12).color(ACCENT_EMERALD),
                    action_el,
                ]
                .spacing(6),
                if allowed {
                    alpha(ACCENT_EMERALD, 0.6)
                } else {
                    alpha(ACCENT_HEAT, 0.7)
                },
                BG_TERM,
                10,
            ));
        }

        let analyst_panel = card_box(analyst_col, alpha(ACCENT_HEAT, 0.45), BG_CARD, 12);

        let verify_text = match &self.thermal_result {
            Some(r) => format!(
                "[Exit {:?} · {}ms · {}]\n{}{}",
                r.exit_code,
                r.execution_time_ms,
                r.isolation.label(),
                r.stdout,
                r.stderr
            ),
            None => self.thermal_status.clone(),
        };

        let footer_bar = card_box(
            column![
                text("» Salida de Verificación / Estado del Pipeline")
                    .size(11)
                    .color(TEXT_MUTED),
                scrollable(text(verify_text).font(Font::MONOSPACE).size(12).color(TEXT_PRIMARY))
                    .height(Length::Fixed(92.0)),
            ]
            .spacing(4),
            alpha(hc, 0.45),
            BG_TERM,
            10,
        );

        column![
            steps,
            controls,
            row![scout_panel, analyst_panel]
                .spacing(12)
                .height(Length::Fill),
            footer_bar,
        ]
        .spacing(12)
        .into()
    }

    fn view_models(&self) -> Element<'_, Message> {
        let mut local_col = Column::new().spacing(8);
        if self.installed_models.is_empty() {
            local_col = local_col.push(
                text("No hay modelos .gguf en ~/kiru/models/. Descarga uno desde el catálogo abajo.")
                    .size(13)
                    .color(TEXT_MUTED),
            );
        } else {
            for m in &self.installed_models {
                let is_main = self.active_model.as_deref() == Some(m.path.as_str());
                let is_scout = self.scout_model.as_deref() == Some(m.path.as_str());
                let is_analyst = self.analyst_model.as_deref() == Some(m.path.as_str());

                local_col = local_col.push(card_box(
                    row![
                        column![
                            text(&m.name).size(13).color(TEXT_PRIMARY),
                            text(&m.size_human).size(11).color(TEXT_MUTED),
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                        pill_btn(
                            if is_main { "Principal ●" } else { "Principal" },
                            is_main,
                            ACCENT_CYAN,
                            Message::UseModel(m.path.clone()),
                        ),
                        pill_btn(
                            if is_scout { "Scout ●" } else { "Scout 270M" },
                            is_scout,
                            ACCENT_AMBER,
                            Message::SetScoutModel(m.path.clone()),
                        ),
                        pill_btn(
                            if is_analyst { "Analista ●" } else { "Analista 4B+" },
                            is_analyst,
                            ACCENT_HEAT,
                            Message::SetAnalystModel(m.path.clone()),
                        ),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    BORDER_SUBTLE,
                    BG_CARD_ALT,
                    10,
                ));
            }
        }

        let mut cat_col = Column::new().spacing(8);
        for spec in &self.catalog {
            let accent = if spec.id.contains("270m") {
                ACCENT_AMBER
            } else if spec.recommended {
                ACCENT_CYAN
            } else {
                ACCENT_VIOLET
            };
            cat_col = cat_col.push(card_box(
                row![
                    column![
                        row![
                            text(&spec.name).size(13).color(TEXT_PRIMARY),
                            status_badge(spec.parameters.clone(), accent),
                            status_badge(spec.ssd_size.clone(), TEXT_MUTED),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                        text(&spec.description).size(11).color(TEXT_MUTED),
                    ]
                    .spacing(4)
                    .width(Length::Fill),
                    primary_btn("Descargar", Message::PullModel(spec.id.clone())),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                alpha(accent, 0.35),
                BG_CARD,
                10,
            ));
        }

        let mut root = column![
            row![
                text("Modelos GGUF locales (asigna Principal, Scout y Analista)")
                    .size(15)
                    .color(TEXT_PRIMARY),
                horizontal_space(),
                pill_btn("Actualizar", false, ACCENT_CYAN, Message::RefreshModels),
            ]
            .align_y(Alignment::Center),
            scrollable(local_col).height(Length::Fixed(180.0)),
            text("Catálogo HuggingFace (Gemma 3 270M Scout + HauhauCS)")
                .size(15)
                .color(TEXT_PRIMARY),
            scrollable(cat_col).height(Length::Fill),
        ]
        .spacing(10);

        if !self.pull_status.is_empty() {
            root = root.push(status_badge(self.pull_status.clone(), ACCENT_CYAN));
        }
        root.into()
    }

    fn view_sandbox(&self) -> Element<'_, Message> {
        let chips = row![
            pill_btn(
                "id && uname -a",
                false,
                ACCENT_EMERALD,
                Message::RunSandboxCmd("id && uname -a".to_string())
            ),
            pill_btn(
                "ls -la",
                false,
                ACCENT_CYAN,
                Message::RunSandboxCmd("ls -la".to_string())
            ),
            pill_btn(
                "Probar Firewall (rm -rf /)",
                false,
                ACCENT_HEAT,
                Message::RunSandboxCmd("rm -rf / --no-preserve-root".to_string())
            ),
            horizontal_space(),
            pill_btn("Limpiar", false, TEXT_MUTED, Message::ClearSandbox),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let console = card_box(
            scrollable(
                text(&self.sandbox_output)
                    .font(Font::MONOSPACE)
                    .size(13)
                    .color(ACCENT_EMERALD),
            )
            .height(Length::Fill),
            alpha(ACCENT_EMERALD, 0.4),
            BG_TERM,
            14,
        );

        column![
            chips,
            console,
            row![
                text_input("Comando bash / powershell...", &self.sandbox_input)
                    .on_input(Message::SandboxInputChanged)
                    .on_submit(Message::RunSandbox)
                    .padding(11)
                    .style(dark_input_style)
                    .width(Length::Fill),
                primary_btn("Ejecutar »", Message::RunSandbox),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(12)
        .into()
    }

    fn view_audit(&self) -> Element<'_, Message> {
        let metric_card = |label: &'static str, val: String, color: Color| {
            card_box(
                column![
                    text(label).size(11).color(TEXT_MUTED),
                    text(val).size(18).color(color),
                ]
                .spacing(4),
                alpha(color, 0.4),
                BG_CARD,
                12,
            )
        };

        let metrics = match &self.last_audit {
            Some(r) => row![
                metric_card(
                    "EUID / ROOT",
                    if r.privileges.is_root {
                        "ROOT".to_string()
                    } else {
                        format!("EUID {}", r.privileges.euid)
                    },
                    if r.privileges.is_root {
                        ACCENT_HEAT
                    } else {
                        ACCENT_EMERALD
                    },
                ),
                metric_card(
                    "SUDO",
                    if r.privileges.sudo_possible {
                        "NOPASSWD".to_string()
                    } else {
                        "CONTROLADO".to_string()
                    },
                    if r.privileges.sudo_possible {
                        ACCENT_HEAT
                    } else {
                        ACCENT_CYAN
                    },
                ),
                metric_card(
                    "BINARIOS SUID",
                    r.privileges.suid_binaries_count.to_string(),
                    ACCENT_AMBER,
                ),
                metric_card("KERNEL", r.kernel.release.clone(), ACCENT_VIOLET),
            ]
            .spacing(10),
            None => Row::new().spacing(10),
        };

        column![
            row![
                primary_btn("Ejecutar Auditoría Local", Message::RunAudit),
                pill_btn(
                    "◆ Enviar a Pipeline Calor",
                    true,
                    ACCENT_HEAT,
                    Message::SendAuditToThermal
                ),
            ]
            .spacing(10),
            metrics,
            card_box(
                scrollable(
                    text(&self.audit_output)
                        .font(Font::MONOSPACE)
                        .size(12)
                        .color(TEXT_PRIMARY)
                )
                .height(Length::Fill),
                BORDER_SUBTLE,
                BG_TERM,
                12,
            ),
        ]
        .spacing(12)
        .into()
    }

    fn view_config(&self) -> Element<'_, Message> {
        let paths_card = card_box(
            column![
                text("Rutas Portables").size(14).color(ACCENT_CYAN),
                text(format!("KIRU_HOME:  {}", self.engine.paths.root.display()))
                    .font(Font::MONOSPACE)
                    .size(12)
                    .color(TEXT_PRIMARY),
                text(format!("Modelos:    {}", self.engine.paths.models().display()))
                    .font(Font::MONOSPACE)
                    .size(12)
                    .color(TEXT_PRIMARY),
                text(format!("Plugins:    {}", self.engine.paths.plugins().display()))
                    .font(Font::MONOSPACE)
                    .size(12)
                    .color(TEXT_PRIMARY),
            ]
            .spacing(6),
            BORDER_SUBTLE,
            BG_CARD,
            14,
        );

        let models_card = card_box(
            column![
                text("Modelos Asignados").size(14).color(ACCENT_HEAT),
                text(format!("Backend:    {}", self.backend_name))
                    .font(Font::MONOSPACE)
                    .size(12)
                    .color(TEXT_PRIMARY),
                text(format!("Principal:  {}", display_model_name(self.active_model.as_deref())))
                    .font(Font::MONOSPACE)
                    .size(12)
                    .color(TEXT_PRIMARY),
                text(format!("Scout 270M: {}", self.thermal_scout_label))
                    .font(Font::MONOSPACE)
                    .size(12)
                    .color(ACCENT_AMBER),
                text(format!("Analista:   {}", self.thermal_analyst_label))
                    .font(Font::MONOSPACE)
                    .size(12)
                    .color(ACCENT_HEAT),
            ]
            .spacing(6),
            BORDER_SUBTLE,
            BG_CARD,
            14,
        );

        let mut plug_col = Column::new().spacing(6);
        plug_col = plug_col.push(row![
            text("policy.lua (firewall)").size(12).color(TEXT_PRIMARY),
            horizontal_space(),
            status_badge(
                if self.policy_lua_active {
                    "ACTIVA".to_string()
                } else {
                    "No presente".to_string()
                },
                if self.policy_lua_active {
                    ACCENT_EMERALD
                } else {
                    TEXT_DIM
                },
            ),
        ]);
        for p in &self.plugins {
            plug_col = plug_col.push(
                text(format!("▸ {} v{} ({}) — {}", p.name, p.version, p.file, p.description))
                    .size(12)
                    .color(TEXT_MUTED),
            );
        }

        let plugins_card = card_box(
            column![
                row![
                    text("Plugins & Políticas Lua 5.4").size(14).color(ACCENT_VIOLET),
                    horizontal_space(),
                    pill_btn("Recargar Plugins", false, ACCENT_VIOLET, Message::ReloadPlugins),
                ]
                .align_y(Alignment::Center),
                plug_col,
            ]
            .spacing(10),
            BORDER_SUBTLE,
            BG_CARD,
            14,
        );

        scrollable(column![paths_card, models_card, plugins_card].spacing(12))
            .height(Length::Fill)
            .into()
    }
}

pub fn run_iced_gui(
    engine: Arc<ChatEngine>,
    initial_cfg: AppConfig,
    rt: tokio::runtime::Handle,
) -> Result<(), iced::Error> {
    iced::application(
        "Kiru AI v3.0 — Portable Studio",
        KiruIcedApp::update,
        KiruIcedApp::view,
    )
    .theme(|_| Theme::Dark)
    .subscription(KiruIcedApp::subscription)
    .run_with(move || KiruIcedApp::new(engine, initial_cfg, rt))
}
