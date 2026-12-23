use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::config::AppConfig;
use crate::core::engine::ChatEngine;
use crate::core::protocol::{HeatLevel, InstalledModel, ServerEvent, ThermalPhase};
use crate::llm::{list_installed_models, ChatMessage, SamplingOptions};
use crate::pentest::PentestAuditor;

const SCOUT_SYSTEM_PROMPT: &str = "\
Eres la Etapa 1 (SCOUT Térmico, modelo compacto) de la Arquitectura de Calor de Kiru.\n\
Tu tarea es realizar un triaje defensivo rápido sobre el objetivo, configuración o auditoría local provista.\n\
REGLAS ESTRICTAS:\n\
1. Tu PRIMERA línea debe ser exactamente una de estas etiquetas:\n\
   HEAT: COLD\n\
   HEAT: WARM\n\
   HEAT: HOT\n\
   HEAT: CRITICAL\n\
2. Luego entrega un reporte conciso con este formato:\n\
   ### Reporte de Triaje\n\
   - **Hallazgos:** lista numerada con posible debilidad o mala configuración, severidad y archivo/componente.\n\
   - **Qué verificar:** comprobaciones concretas de solo lectura que debe hacer el Analista.\n\
3. Sé objetivo y no inventes datos que no estén en el contexto.";

fn analyst_system_prompt() -> String {
    let shell_lang = if cfg!(windows) { "powershell" } else { "bash" };
    format!(
        "Eres la Etapa 2 (ANALISTA Caliente, modelo 4B/7B/9B) de la Arquitectura de Calor de Kiru.\n\
         Recibirás el objetivo original y el Reporte de Triaje generado por el Scout (Gemma 3 270M).\n\
         REGLAS OBLIGATORIAS:\n\
         1. Evalúa cada hallazgo del Scout y descarta falsos positivos.\n\
         2. Genera UN ÚNICO bloque de script ```{} con comprobaciones SEGURAS DE SOLO LECTURA / DIAGNÓSTICO \
            (versiones, permisos, configuración, sockets o checks locales) para verificar si los hallazgos existen realmente.\n\
         3. La primera línea del bloque debe ser un comentario con nombre de archivo (ej. # filename: verify_audit.sh).\n\
         4. PROHIBIDO incluir comandos destructivos, modificación de archivos del sistema o descargas remotas.",
        shell_lang
    )
}

/// Extrae el nivel de calor (`COLD`/`WARM`/`HOT`/`CRITICAL`) desde la salida del Scout.
pub fn parse_heat_level(report: &str) -> HeatLevel {
    for line in report.lines().take(6) {
        let up = line.trim().to_uppercase();
        if let Some(rest) = up.strip_prefix("HEAT:") {
            let val = rest.trim();
            if val.contains("CRITICAL") {
                return HeatLevel::Critical;
            }
            if val.contains("HOT") {
                return HeatLevel::Hot;
            }
            if val.contains("WARM") {
                return HeatLevel::Warm;
            }
            if val.contains("COLD") {
                return HeatLevel::Cold;
            }
        }
    }
    let up = report.to_uppercase();
    if up.contains("CRITICAL") || up.contains("CRÍTIC") {
        HeatLevel::Critical
    } else if up.contains("HIGH") || up.contains("ALTA") || up.contains("HOT") {
        HeatLevel::Hot
    } else if up.contains("MEDIUM") || up.contains("MEDIA") || up.contains("WARM") {
        HeatLevel::Warm
    } else {
        HeatLevel::Cold
    }
}

/// Selecciona `(scout_model, analyst_model)` según config y modelos instalados.
pub fn pick_thermal_models(
    cfg: &AppConfig,
    installed: &[InstalledModel],
) -> (Option<String>, Option<String>) {
    if cfg.backend == "ollama" {
        let scout = cfg
            .scout_model
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| Some("gemma3:270m".to_string()));
        let analyst = cfg
            .analyst_model
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| cfg.active_model.clone());
        return (scout, analyst);
    }

    let scout = cfg
        .scout_model
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            installed
                .iter()
                .find(|m| m.name.to_lowercase().contains("270m"))
                .map(|m| m.path.clone())
        })
        .or_else(|| {
            installed
                .iter()
                .min_by_key(|m| m.size_bytes)
                .map(|m| m.path.clone())
        })
        .or_else(|| cfg.active_model.clone());

    let analyst = cfg
        .analyst_model
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| cfg.active_model.clone().filter(|s| !s.trim().is_empty()))
        .or_else(|| {
            installed
                .iter()
                .max_by_key(|m| m.size_bytes)
                .map(|m| m.path.clone())
        });

    (scout, analyst)
}

pub fn display_model_name(raw: Option<&str>) -> String {
    match raw {
        Some(s) if !s.trim().is_empty() => std::path::Path::new(s)
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or(s)
            .to_string(),
        _ => "no asignado".to_string(),
    }
}

/// Extrae el primer bloque de script shell/powershell ejecutable de la respuesta del Analista.
pub fn extract_verification_script(
    extractor: &crate::code_extractor::CodeExtractor,
    markdown: &str,
) -> Option<String> {
    let blocks = extractor.extract_blocks(markdown);
    for b in &blocks {
        let lang = b.language.to_lowercase();
        let is_shell = matches!(
            lang.as_str(),
            "bash" | "sh" | "zsh" | "shell" | "powershell" | "ps1"
        );
        if !is_shell {
            continue;
        }
        let cleaned = b
            .code
            .lines()
            .filter(|l| {
                let t = l.trim();
                !t.is_empty() && !t.starts_with('#')
            })
            .collect::<Vec<&str>>()
            .join("\n")
            .trim()
            .to_string();
        if !cleaned.is_empty() {
            return Some(cleaned);
        }
    }
    None
}

pub struct ThermalPipeline;

impl ThermalPipeline {
    /// Ejecuta Etapa 1 (Scout 270M) → Etapa 2 (Analista 4B/7B/9B) y deja el script validado
    /// listo para confirmación humana y ejecución en Sandbox.
    pub async fn run(
        engine: Arc<ChatEngine>,
        target: String,
        include_local_audit: bool,
        cancel: CancellationToken,
        tx: mpsc::Sender<ServerEvent>,
    ) {
        let cfg = engine.config.read().await.clone();
        let installed = list_installed_models(&engine.paths.models());
        let (scout_opt, analyst_opt) = pick_thermal_models(&cfg, &installed);
        let scout_label = display_model_name(scout_opt.as_deref());
        let analyst_label = display_model_name(analyst_opt.as_deref());

        // 0. Contexto de auditoría local opcional
        let mut combined_target = target.trim().to_string();
        if include_local_audit {
            let _ = tx
                .send(ServerEvent::ThermalUpdate {
                    phase: ThermalPhase::ScoutRunning,
                    heat: HeatLevel::Cold,
                    scout_model: scout_label.clone(),
                    analyst_model: analyst_label.clone(),
                    scout_report: String::new(),
                    analyst_response: String::new(),
                    proposed_script: None,
                    verdict: None,
                    sandbox_result: None,
                    status: "Recolectando auditoría local del sistema...".to_string(),
                })
                .await;

            if let Ok(rep) = tokio::task::spawn_blocking(PentestAuditor::full_audit).await {
                let summary = serde_json::json!({
                    "is_root": rep.privileges.is_root,
                    "euid": rep.privileges.euid,
                    "sudo_possible": rep.privileges.sudo_possible,
                    "sudo_status": rep.privileges.sudo_status,
                    "suid_count": rep.privileges.suid_binaries_count,
                    "suid_samples": rep.privileges.suid_samples.iter().take(15).collect::<Vec<_>>(),
                    "kernel": rep.kernel.release,
                    "arch": rep.kernel.arch,
                    "kernel_warning": rep.kernel.warning,
                    "interfaces": rep.network_interfaces,
                });
                let audit_json = serde_json::to_string_pretty(&summary).unwrap_or_default();
                if combined_target.is_empty() {
                    combined_target = format!(
                        "Audita este estado local de seguridad:\n```json\n{}\n```",
                        audit_json
                    );
                } else {
                    combined_target = format!(
                        "OBJETIVO:\n{}\n\nAUDITORÍA LOCAL DEL SISTEMA:\n```json\n{}\n```",
                        combined_target, audit_json
                    );
                }
            }
        }

        if combined_target.is_empty() {
            let _ = tx
                .send(ServerEvent::ThermalUpdate {
                    phase: ThermalPhase::Error,
                    heat: HeatLevel::Cold,
                    scout_model: scout_label,
                    analyst_model: analyst_label,
                    scout_report: String::new(),
                    analyst_response: String::new(),
                    proposed_script: None,
                    verdict: None,
                    sandbox_result: None,
                    status: "Proporciona un objetivo o activa la auditoría local.".to_string(),
                })
                .await;
            return;
        }

        let opts_scout = SamplingOptions {
            temperature: 0.1,
            top_p: 0.9,
            top_k: cfg.top_k,
            repeat_penalty: cfg.repeat_penalty,
        };

        // 1. Etapa 1 — SCOUT (Gemma 3 270M)
        let _ = tx
            .send(ServerEvent::ThermalUpdate {
                phase: ThermalPhase::ScoutRunning,
                heat: HeatLevel::Cold,
                scout_model: scout_label.clone(),
                analyst_model: analyst_label.clone(),
                scout_report: String::new(),
                analyst_response: String::new(),
                proposed_script: None,
                verdict: None,
                sandbox_result: None,
                status: format!("Etapa 1/2: Triaje rápido con Scout ({})...", scout_label),
            })
            .await;

        let scout_msgs = vec![
            ChatMessage {
                role: "system".to_string(),
                content: SCOUT_SYSTEM_PROMPT.to_string(),
            },
            ChatMessage {
                role: "user".to_string(),
                content: combined_target.clone(),
            },
        ];

        let mut scout_acc = String::new();
        let tx_s = tx.clone();
        let sl_s = scout_label.clone();
        let al_s = analyst_label.clone();
        let scout_res = engine
            .llm
            .stream_chat_for_model(scout_opt.as_deref(), scout_msgs, opts_scout, cancel.clone(), |tok| {
                scout_acc.push_str(tok);
                let heat_now = parse_heat_level(&scout_acc);
                let _ = tx_s.try_send(ServerEvent::ThermalUpdate {
                    phase: ThermalPhase::ScoutRunning,
                    heat: heat_now,
                    scout_model: sl_s.clone(),
                    analyst_model: al_s.clone(),
                    scout_report: scout_acc.clone(),
                    analyst_response: String::new(),
                    proposed_script: None,
                    verdict: None,
                    sandbox_result: None,
                    status: format!("Etapa 1/2: Scout generando reporte ({})...", heat_now.label()),
                });
            })
            .await;

        let scout_report = match scout_res {
            Ok(txt) => txt,
            Err(e) => {
                let _ = tx
                    .send(ServerEvent::ThermalUpdate {
                        phase: ThermalPhase::Error,
                        heat: HeatLevel::Cold,
                        scout_model: scout_label,
                        analyst_model: analyst_label,
                        scout_report: scout_acc,
                        analyst_response: String::new(),
                        proposed_script: None,
                        verdict: None,
                        sandbox_result: None,
                        status: format!("Error en Etapa 1 (Scout): {}", e),
                    })
                    .await;
                return;
            }
        };

        if cancel.is_cancelled() {
            let _ = tx
                .send(ServerEvent::ThermalUpdate {
                    phase: ThermalPhase::ScoutDone,
                    heat: parse_heat_level(&scout_report),
                    scout_model: scout_label,
                    analyst_model: analyst_label,
                    scout_report,
                    analyst_response: String::new(),
                    proposed_script: None,
                    verdict: None,
                    sandbox_result: None,
                    status: "Pipeline detenido por el usuario tras Etapa 1.".to_string(),
                })
                .await;
            return;
        }

        let heat = parse_heat_level(&scout_report);
        let _ = tx
            .send(ServerEvent::ThermalUpdate {
                phase: ThermalPhase::ScoutDone,
                heat,
                scout_model: scout_label.clone(),
                analyst_model: analyst_label.clone(),
                scout_report: scout_report.clone(),
                analyst_response: String::new(),
                proposed_script: None,
                verdict: None,
                sandbox_result: None,
                status: format!(
                    "Etapa 1 completada (Calor: {}). Iniciando Analista ({})...",
                    heat.label(),
                    analyst_label
                ),
            })
            .await;

        // 2. Etapa 2 — ANALISTA (4B/7B/9B)
        let analyst_msgs = vec![
            ChatMessage {
                role: "system".to_string(),
                content: analyst_system_prompt(),
            },
            ChatMessage {
                role: "user".to_string(),
                content: format!(
                    "OBJETIVO Y CONTEXTO:\n{}\n\nREPORTE DEL SCOUT ({}):\n{}\n\nGenera el análisis detallado y el script seguro de verificación.",
                    combined_target, scout_label, scout_report
                ),
            },
        ];

        let opts_analyst = SamplingOptions {
            temperature: cfg.temperature,
            top_p: cfg.top_p,
            top_k: cfg.top_k,
            repeat_penalty: cfg.repeat_penalty,
        };

        let mut analyst_acc = String::new();
        let tx_a = tx.clone();
        let sl_a = scout_label.clone();
        let al_a = analyst_label.clone();
        let sr_a = scout_report.clone();
        let analyst_res = engine
            .llm
            .stream_chat_for_model(
                analyst_opt.as_deref(),
                analyst_msgs,
                opts_analyst,
                cancel.clone(),
                |tok| {
                    analyst_acc.push_str(tok);
                    let _ = tx_a.try_send(ServerEvent::ThermalUpdate {
                        phase: ThermalPhase::AnalystRunning,
                        heat,
                        scout_model: sl_a.clone(),
                        analyst_model: al_a.clone(),
                        scout_report: sr_a.clone(),
                        analyst_response: analyst_acc.clone(),
                        proposed_script: None,
                        verdict: None,
                        sandbox_result: None,
                        status: format!("Etapa 2/2: Analista ({}) generando verificación...", al_a),
                    });
                },
            )
            .await;

        let analyst_response = match analyst_res {
            Ok(txt) => txt,
            Err(e) => {
                let _ = tx
                    .send(ServerEvent::ThermalUpdate {
                        phase: ThermalPhase::Error,
                        heat,
                        scout_model: scout_label,
                        analyst_model: analyst_label,
                        scout_report,
                        analyst_response: analyst_acc,
                        proposed_script: None,
                        verdict: None,
                        sandbox_result: None,
                        status: format!("Error en Etapa 2 (Analista): {}", e),
                    })
                    .await;
                return;
            }
        };

        // Guardar bloques de código extraídos en output/
        let mut blocks = engine.extractor.extract_blocks(&analyst_response);
        if !blocks.is_empty() {
            let _ = engine.extractor.save_all(&mut blocks, &cfg.output_dir);
            let _ = tx.send(ServerEvent::CodeSaved { files: blocks }).await;
            let _ = tx.send(ServerEvent::FilesChanged).await;
        }

        // Extraer script de verificación y validarlo (sin ejecutar automáticamente)
        let proposed_script = extract_verification_script(&engine.extractor, &analyst_response);
        let verdict = proposed_script
            .as_deref()
            .map(|s| engine.sandbox.validate_command(s, false));

        let status = match (&proposed_script, &verdict) {
            (Some(_), Some(v)) if v.allowed => {
                "Etapa 2 lista. Revisa el script y confirma para ejecutarlo en Sandbox.".to_string()
            }
            (Some(_), Some(v)) => {
                format!("Script propuesto bloqueado por Firewall: {}", v.reason)
            }
            _ => "Etapa 2 completada (sin bloque de script ejecutable detectado).".to_string(),
        };

        let _ = tx
            .send(ServerEvent::ThermalUpdate {
                phase: ThermalPhase::AnalystDone,
                heat,
                scout_model: scout_label,
                analyst_model: analyst_label,
                scout_report,
                analyst_response,
                proposed_script,
                verdict,
                sandbox_result: None,
                status,
            })
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::code_extractor::CodeExtractor;
    use crate::paths::KiruPaths;

    #[test]
    fn parses_heat_levels_from_scout_report() {
        assert_eq!(parse_heat_level("HEAT: CRITICAL\nDetalles..."), HeatLevel::Critical);
        assert_eq!(parse_heat_level("heat: hot\n..."), HeatLevel::Hot);
        assert_eq!(parse_heat_level("HEAT: WARM\n..."), HeatLevel::Warm);
        assert_eq!(parse_heat_level("HEAT: COLD\n..."), HeatLevel::Cold);
        assert_eq!(parse_heat_level("Severidad alta detectada"), HeatLevel::Hot);
        assert_eq!(parse_heat_level("Todo normal"), HeatLevel::Cold);
    }

    #[test]
    fn picks_270m_as_scout_and_largest_as_analyst() {
        let paths = KiruPaths::from_root("/tmp/kiru_thermal_unit");
        let cfg = AppConfig::default_for_paths(&paths);
        let installed = vec![
            InstalledModel {
                name: "gemma-3-270m-it-Q8_0.gguf".into(),
                path: "/models/gemma-3-270m-it-Q8_0.gguf".into(),
                size_bytes: 292_000_000,
                size_human: "292 MB".into(),
                has_mmproj: false,
                modified_at: "-".into(),
            },
            InstalledModel {
                name: "qwen3.5-4b-Q4_K_M.gguf".into(),
                path: "/models/qwen3.5-4b-Q4_K_M.gguf".into(),
                size_bytes: 2_700_000_000,
                size_human: "2.7 GB".into(),
                has_mmproj: false,
                modified_at: "-".into(),
            },
        ];

        let (scout, analyst) = pick_thermal_models(&cfg, &installed);
        assert_eq!(scout.as_deref(), Some("/models/gemma-3-270m-it-Q8_0.gguf"));
        assert_eq!(analyst.as_deref(), Some("/models/qwen3.5-4b-Q4_K_M.gguf"));
    }

    #[test]
    fn extracts_and_validates_verification_script() {
        let ext = CodeExtractor::new();
        let md = "Análisis completo.\n```bash\n# filename: check.sh\nuname -a\nid\n```";
        let script = extract_verification_script(&ext, md).expect("debe extraer script");
        assert_eq!(script, "uname -a\nid");

        let bad_md = "```bash\nrm -rf /\n```";
        let bad_script = extract_verification_script(&ext, bad_md).unwrap();
        let v = crate::sandbox::policy::validate_command(&bad_script, false, None);
        assert!(!v.allowed);
    }
}
