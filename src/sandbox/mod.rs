pub mod isolation;
pub mod policy;

use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::core::protocol::IsolationLevel;
use crate::plugins::PluginManager;

pub const SUDO_WARNING_TEXT: &str = "Darle comandos de superusuario puede resultar en la perdida de archivos importantes, daños, y uso de comandos peligrosos. Solo debe usarse en entorno controlados y comprendiendo por completo los riesgos que puede significar";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SafetyVerdict {
    pub allowed: bool,
    pub requires_sudo: bool,
    pub risk_level: String, // "safe", "sudo_required", "sudo_elevated", "blocked"
    pub reason: String,
    pub detected_tools: Vec<String>,
    pub missing_tools: Vec<String>,
    pub sudo_warning: Option<String>,
    pub policy_source: String, // "builtin" | "lua"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxResult {
    pub success: bool,
    pub blocked: bool,
    pub requires_sudo: bool,
    pub timed_out: bool,
    pub truncated: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub execution_time_ms: u128,
    pub isolation: IsolationLevel,
    pub verdict: SafetyVerdict,
}

#[derive(Clone, Default)]
pub struct SandboxExecutor {
    plugins: Option<Arc<Mutex<PluginManager>>>,
}

#[derive(Debug, Clone)]
pub struct SandboxOptions {
    pub enabled: bool,
    pub allow_sudo: bool,
    pub sudo_password: Option<String>,
    pub confirmed: bool,
    pub network: bool,
    pub timeout_secs: u64,
    pub max_output_bytes: usize,
}

impl Default for SandboxOptions {
    fn default() -> Self {
        Self {
            enabled: true,
            allow_sudo: false,
            sudo_password: None,
            confirmed: false,
            network: true,
            timeout_secs: 30,
            max_output_bytes: 1_048_576,
        }
    }
}

impl SandboxExecutor {
    pub fn with_plugins(plugins: Arc<Mutex<PluginManager>>) -> Self {
        Self {
            plugins: Some(plugins),
        }
    }

    /// Nivel de aislamiento efectivo para comandos sin sudo en este sistema.
    pub fn default_isolation(&self) -> IsolationLevel {
        isolation::default_isolation_level()
    }

    pub fn validate_command(&self, command: &str, allow_sudo: bool) -> SafetyVerdict {
        policy::validate_command(command, allow_sudo, self.plugins.as_deref())
    }

    pub async fn execute(
        &self,
        command: &str,
        working_dir: &str,
        opts: SandboxOptions,
    ) -> SandboxResult {
        let start = Instant::now();
        if !opts.enabled {
            return SandboxResult {
                success: false,
                blocked: true,
                requires_sudo: false,
                timed_out: false,
                truncated: false,
                exit_code: Some(126),
                stdout: String::new(),
                stderr: "🛑 Ejecución en Sandbox deshabilitada (--no-sandbox)".to_string(),
                execution_time_ms: start.elapsed().as_millis(),
                isolation: self.default_isolation(),
                verdict: SafetyVerdict {
                    allowed: false,
                    requires_sudo: false,
                    risk_level: "blocked".to_string(),
                    reason: "Ejecución en Sandbox deshabilitada (--no-sandbox)".to_string(),
                    detected_tools: vec![],
                    missing_tools: vec![],
                    sudo_warning: None,
                    policy_source: "builtin".to_string(),
                },
            };
        }
        let verdict = self.validate_command(command, opts.allow_sudo);

        if !verdict.allowed {
            return SandboxResult {
                success: false,
                blocked: true,
                requires_sudo: verdict.requires_sudo,
                timed_out: false,
                truncated: false,
                exit_code: Some(126),
                stdout: String::new(),
                stderr: format!(
                    "🛑 [SANDBOX FIREWALL BLOCK]\n{}{}",
                    verdict.reason,
                    verdict
                        .sudo_warning
                        .as_deref()
                        .map(|w| format!("\n⚠️ {}", w))
                        .unwrap_or_default()
                ),
                execution_time_ms: start.elapsed().as_millis(),
                isolation: self.default_isolation(),
                verdict,
            };
        }

        if verdict.requires_sudo && !opts.confirmed {
            return SandboxResult {
                success: false,
                blocked: true,
                requires_sudo: true,
                timed_out: false,
                truncated: false,
                exit_code: Some(126),
                stdout: String::new(),
                stderr: "⚠️ Confirmación explícita requerida antes de ejecutar un comando con sudo."
                    .to_string(),
                execution_time_ms: start.elapsed().as_millis(),
                isolation: IsolationLevel::HostSudo,
                verdict,
            };
        }

        let dir = Path::new(working_dir);
        let _ = tokio::fs::create_dir_all(dir).await;

        let effective_cmd = if verdict.requires_sudo && opts.sudo_password.is_some() {
            policy::rewrite_sudo_for_stdin(command)
        } else {
            command.to_string()
        };

        let timeout_dur = Duration::from_secs(opts.timeout_secs.max(1));
        let max_bytes = opts.max_output_bytes.max(1024);

        let run = isolation::run_command(
            &effective_cmd,
            dir,
            verdict.requires_sudo,
            opts.sudo_password,
            opts.network,
            timeout_dur,
            max_bytes,
        )
        .await;

        SandboxResult {
            success: !run.timed_out && run.exit_code == Some(0),
            blocked: false,
            requires_sudo: verdict.requires_sudo,
            timed_out: run.timed_out,
            truncated: run.truncated,
            exit_code: run.exit_code,
            stdout: run.stdout,
            stderr: run.stderr,
            execution_time_ms: start.elapsed().as_millis(),
            isolation: run.isolation,
            verdict,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn no_sandbox_option_blocks_execution() {
        let executor = SandboxExecutor::default();
        let res = executor
            .execute(
                "echo hello",
                ".",
                SandboxOptions {
                    enabled: false,
                    confirmed: true,
                    ..Default::default()
                },
            )
            .await;
        assert!(res.blocked);
        assert!(!res.success);
        assert_eq!(res.exit_code, Some(126));
        assert!(res.stderr.contains("--no-sandbox"));
    }
}
