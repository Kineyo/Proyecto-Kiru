use serde::{Deserialize, Serialize};

use crate::code_extractor::ExtractedCode;
use crate::plugins::PluginInfo;
use crate::sandbox::{SafetyVerdict, SandboxResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Code,
    Docs,
    General,
    Sandbox,
}

impl Mode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Mode::Code => "code",
            Mode::Docs => "docs",
            Mode::General => "general",
            Mode::Sandbox => "sandbox",
        }
    }

    pub fn parse_loose(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "code" | "codigo" | "código" => Some(Mode::Code),
            "docs" | "doc" => Some(Mode::Docs),
            "general" | "chat" => Some(Mode::General),
            "sandbox" | "console" | "consola" => Some(Mode::Sandbox),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationLevel {
    Bwrap,
    Basic,
    HostSudo,
}

impl IsolationLevel {
    pub fn label(&self) -> &'static str {
        match self {
            IsolationLevel::Bwrap => "bwrap",
            IsolationLevel::Basic => "básico",
            IsolationLevel::HostSudo => "host+sudo",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LlmState {
    Ready,
    Loading,
    Stopped,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmStatus {
    pub state: LlmState,
    pub message: String,
    pub active_model: Option<String>,
    pub external_url: Option<String>,
    pub llama_bin_found: bool,
    pub base_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledModel {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub size_human: String,
    pub has_mmproj: bool,
    pub modified_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionPlan {
    pub objective: String,
    pub tools: String,
    pub command: String,
    pub privilege: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThermalPhase {
    #[default]
    Idle,
    ScoutRunning,
    ScoutDone,
    AnalystRunning,
    AnalystDone,
    Verifying,
    Done,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HeatLevel {
    #[default]
    Cold,
    Warm,
    Hot,
    Critical,
}

impl HeatLevel {
    pub fn label(&self) -> &'static str {
        match self {
            HeatLevel::Cold => "COLD",
            HeatLevel::Warm => "WARM",
            HeatLevel::Hot => "HOT",
            HeatLevel::Critical => "CRITICAL",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ClientAction {
    Auth {
        token: String,
    },
    SendMessage {
        message: String,
    },
    StopGeneration,
    SetMode {
        mode: Mode,
    },
    UseModel {
        path: String,
    },
    PullModel {
        id: String,
    },
    CancelPull {
        id: String,
    },
    RunCommand {
        command: String,
        #[serde(default)]
        sudo_password: Option<String>,
        #[serde(default)]
        confirmed: bool,
    },
    SetSudo {
        allow_sudo: bool,
    },
    RunPlugin {
        name: String,
        #[serde(default)]
        args: String,
    },
    RunThermal {
        target: String,
        #[serde(default = "default_true")]
        include_local_audit: bool,
    },
    ReloadPlugins,
    ClearChat,
    GetState,
}

fn default_true() -> bool {
    true
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum ServerEvent {
    AuthOk,
    State {
        llm: LlmStatus,
        models: Vec<InstalledModel>,
        active_model: Option<String>,
        mode: Mode,
        isolation: IsolationLevel,
        allow_sudo: bool,
        sudo_warning: String,
        sandbox_dir: String,
        output_dir: String,
        plugins: Vec<PluginInfo>,
    },
    LlmStatus(LlmStatus),
    Thinking {
        content: String,
    },
    Token {
        content: String,
    },
    Done {
        full_response: String,
    },
    Error {
        message: String,
    },
    CodeSaved {
        files: Vec<ExtractedCode>,
    },
    CommandProposed {
        id: u64,
        command: String,
        verdict: SafetyVerdict,
        plan: Option<ExecutionPlan>,
    },
    SandboxResult(SandboxResult),
    SudoChanged {
        allow_sudo: bool,
        warning: String,
    },
    PullProgress {
        id: String,
        file: String,
        completed: u64,
        total: u64,
        percent: u8,
        status: String,
    },
    PullDone {
        id: String,
        ok: bool,
        error: Option<String>,
    },
    PluginOutput {
        name: String,
        output: String,
        ok: bool,
    },
    PluginsList {
        plugins: Vec<PluginInfo>,
    },
    ThermalUpdate {
        phase: ThermalPhase,
        heat: HeatLevel,
        scout_model: String,
        analyst_model: String,
        scout_report: String,
        analyst_response: String,
        proposed_script: Option<String>,
        verdict: Option<SafetyVerdict>,
        sandbox_result: Option<SandboxResult>,
        status: String,
    },
    FilesChanged,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_action_serde_roundtrip() {
        let cases = vec![
            r#"{"action":"auth","token":"abc"}"#,
            r#"{"action":"send_message","message":"hola"}"#,
            r#"{"action":"stop_generation"}"#,
            r#"{"action":"set_mode","mode":"sandbox"}"#,
            r#"{"action":"use_model","path":"/tmp/m.gguf"}"#,
            r#"{"action":"pull_model","id":"qwen3.5-2b"}"#,
            r#"{"action":"cancel_pull","id":"qwen3.5-2b"}"#,
            r#"{"action":"run_command","command":"ls","sudo_password":null,"confirmed":true}"#,
            r#"{"action":"set_sudo","allow_sudo":true}"#,
            r#"{"action":"run_plugin","name":"notes","args":"hola"}"#,
            r#"{"action":"reload_plugins"}"#,
            r#"{"action":"clear_chat"}"#,
            r#"{"action":"get_state"}"#,
        ];
        for raw in cases {
            let parsed: ClientAction = serde_json::from_str(raw).expect(raw);
            let re = serde_json::to_string(&parsed).unwrap();
            let _: ClientAction = serde_json::from_str(&re).unwrap();
        }
        assert!(serde_json::from_str::<ClientAction>(r#"{"action":"set_mode","mode":"bogus"}"#).is_err());
    }

    #[test]
    fn server_event_serde_roundtrip() {
        let events = vec![
            ServerEvent::AuthOk,
            ServerEvent::Token {
                content: "hola".into(),
            },
            ServerEvent::Thinking {
                content: "pensando".into(),
            },
            ServerEvent::Done {
                full_response: "ok".into(),
            },
            ServerEvent::Error {
                message: "boom".into(),
            },
            ServerEvent::PullProgress {
                id: "qwen3.5-2b".into(),
                file: "m.gguf".into(),
                completed: 50,
                total: 100,
                percent: 50,
                status: "descargando".into(),
            },
            ServerEvent::PullDone {
                id: "qwen3.5-2b".into(),
                ok: true,
                error: None,
            },
            ServerEvent::PluginOutput {
                name: "quick_notes".into(),
                output: "ok".into(),
                ok: true,
            },
            ServerEvent::FilesChanged,
        ];
        for ev in events {
            let json = serde_json::to_string(&ev).unwrap();
            let _: ServerEvent = serde_json::from_str(&json).unwrap();
        }
    }
}
