use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::path::Path;

use crate::paths::KiruPaths;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub server_host: String,
    pub server_port: u16,
    pub backend: String, // "llama" (default) | "ollama"
    pub ollama_url: String,
    pub llama_server_bin: Option<String>,
    pub llama_url: Option<String>,
    pub llama_port: u16,
    pub active_model: Option<String>,
    pub scout_model: Option<String>,
    pub analyst_model: Option<String>,
    pub gpu_layers: String,
    pub ctx_size: usize,
    pub threads: Option<u32>,
    pub temperature: f32,
    pub top_p: f32,
    pub top_k: u32,
    pub repeat_penalty: f32,
    pub output_dir: String,
    pub sandbox_dir: String,
    pub rag_docs_dir: String,
    pub plugins_dir: String,
    pub default_mode: String,
    pub max_history: usize,
    pub sandbox_enabled: bool,
    pub sandbox_network: bool,
    pub sandbox_timeout_secs: u64,
    pub max_output_bytes: usize,
}

impl Default for AppConfig {
    fn default() -> Self {
        let paths = KiruPaths::discover();
        Self::default_for_paths(&paths)
    }
}

impl AppConfig {
    pub fn default_for_paths(paths: &KiruPaths) -> Self {
        Self {
            server_host: "127.0.0.1".to_string(),
            server_port: 5000,
            backend: "llama".to_string(),
            ollama_url: "http://127.0.0.1:11434".to_string(),
            llama_server_bin: None,
            llama_url: None,
            llama_port: 8089,
            active_model: None,
            scout_model: None,
            analyst_model: None,
            gpu_layers: "auto".to_string(),
            ctx_size: 8192,
            threads: None,
            temperature: 0.2,
            top_p: 0.9,
            top_k: 40,
            repeat_penalty: 1.1,
            output_dir: paths.output().to_string_lossy().to_string(),
            sandbox_dir: paths.sandbox().to_string_lossy().to_string(),
            rag_docs_dir: paths.rag().to_string_lossy().to_string(),
            plugins_dir: paths.plugins().to_string_lossy().to_string(),
            default_mode: "code".to_string(),
            max_history: 20,
            sandbox_enabled: true,
            sandbox_network: true,
            sandbox_timeout_secs: 30,
            max_output_bytes: 1_048_576,
        }
    }

    pub fn load(paths: &KiruPaths) -> Self {
        let mut cfg = Self::default_for_paths(paths);
        let cfg_path = paths.config_file();

        if cfg_path.is_file() {
            if let Ok(contents) = fs::read_to_string(&cfg_path) {
                if let Ok(parsed) = serde_json::from_str::<AppConfig>(&contents) {
                    cfg = parsed;
                }
            }
        } else {
            // Migración opcional desde ~/.config/kiru/config.json
            let legacy = KiruPaths::legacy_config_file();
            if legacy.is_file() {
                if let Ok(contents) = fs::read_to_string(&legacy) {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&contents) {
                        if let Some(out) = val.get("output_dir").and_then(|v| v.as_str()) {
                            if !out.trim().is_empty() {
                                cfg.output_dir = out.to_string();
                            }
                        }
                        if let Some(sb) = val.get("sandbox_dir").and_then(|v| v.as_str()) {
                            if !sb.trim().is_empty() {
                                cfg.sandbox_dir = sb.to_string();
                            }
                        }
                    }
                }
            }
        }

        // Variables de entorno con prioridad
        if let Ok(h) = env::var("KIRU_HOST") {
            if !h.trim().is_empty() {
                cfg.server_host = h;
            }
        }
        if let Ok(p) = env::var("KIRU_PORT") {
            if let Ok(port) = p.parse::<u16>() {
                cfg.server_port = port;
            }
        }
        if let Ok(url) = env::var("KIRU_LLAMA_URL") {
            let trimmed = url.trim();
            if !trimmed.is_empty() {
                cfg.llama_url = Some(trimmed.to_string());
            }
        }
        if let Ok(m) = env::var("KIRU_MODEL") {
            let trimmed = m.trim();
            if !trimmed.is_empty() {
                cfg.active_model = Some(trimmed.to_string());
            }
        }
        if let Ok(bin) = env::var("KIRU_LLAMA_BIN") {
            let trimmed = bin.trim();
            if !trimmed.is_empty() {
                cfg.llama_server_bin = Some(trimmed.to_string());
            }
        }

        // Asegurar rutas no vacías
        if cfg.output_dir.trim().is_empty() {
            cfg.output_dir = paths.output().to_string_lossy().to_string();
        }
        if cfg.sandbox_dir.trim().is_empty() {
            cfg.sandbox_dir = paths.sandbox().to_string_lossy().to_string();
        }
        if cfg.rag_docs_dir.trim().is_empty() {
            cfg.rag_docs_dir = paths.rag().to_string_lossy().to_string();
        }
        if cfg.plugins_dir.trim().is_empty() {
            cfg.plugins_dir = paths.plugins().to_string_lossy().to_string();
        }

        cfg
    }

    /// Escritura atómica en `KIRU_HOME/config.json` (`.tmp` + `rename`).
    pub fn save(&self, paths: &KiruPaths) -> Result<(), String> {
        let cfg_path = paths.config_file();
        if let Some(parent) = cfg_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Error creando dir config: {}", e))?;
        }
        let tmp_path = cfg_path.with_extension("json.tmp");
        let data = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Error serializando config: {}", e))?;
        fs::write(&tmp_path, data).map_err(|e| format!("Error escribiendo config temporal: {}", e))?;
        fs::rename(&tmp_path, &cfg_path)
            .map_err(|e| format!("Error guardando config atómicamente: {}", e))?;
        Ok(())
    }

    /// Aplica un ajuste validando clave y tipo.
    pub fn apply_setting(&mut self, key: &str, value: &str) -> Result<(), String> {
        let val = value.trim();
        match key {
            "output_dir" => {
                if val.is_empty() {
                    return Err("output_dir no puede estar vacío".to_string());
                }
                self.output_dir = val.to_string();
            }
            "sandbox_dir" => {
                if val.is_empty() {
                    return Err("sandbox_dir no puede estar vacío".to_string());
                }
                self.sandbox_dir = val.to_string();
            }
            "rag_docs_dir" => {
                if val.is_empty() {
                    return Err("rag_docs_dir no puede estar vacío".to_string());
                }
                self.rag_docs_dir = val.to_string();
            }
            "plugins_dir" => {
                if val.is_empty() {
                    return Err("plugins_dir no puede estar vacío".to_string());
                }
                self.plugins_dir = val.to_string();
            }
            "llama_server_bin" => {
                self.llama_server_bin = if val.is_empty() {
                    None
                } else {
                    Some(val.to_string())
                };
            }
            "llama_url" => {
                if val.is_empty() {
                    self.llama_url = None;
                } else if val.starts_with("http://") || val.starts_with("https://") {
                    self.llama_url = Some(val.trim_end_matches('/').to_string());
                } else {
                    return Err("llama_url debe iniciar con http:// o https://".to_string());
                }
            }
            "backend" => match val.to_lowercase().as_str() {
                "llama" | "ollama" => self.backend = val.to_lowercase(),
                _ => return Err("backend debe ser 'llama' o 'ollama'".to_string()),
            },
            "ollama_url" => {
                if val.starts_with("http://") || val.starts_with("https://") {
                    self.ollama_url = val.trim_end_matches('/').to_string();
                } else {
                    return Err("ollama_url debe iniciar con http:// o https://".to_string());
                }
            }
            "llama_port" => {
                let p: u16 = val
                    .parse()
                    .map_err(|_| "llama_port debe ser un puerto válido (1-65535)".to_string())?;
                if p == 0 {
                    return Err("llama_port debe ser mayor que 0".to_string());
                }
                self.llama_port = p;
            }
            "active_model" | "model" => {
                self.active_model = if val.is_empty() {
                    None
                } else {
                    Some(val.to_string())
                };
            }
            "scout_model" => {
                self.scout_model = if val.is_empty() {
                    None
                } else {
                    Some(val.to_string())
                };
            }
            "analyst_model" => {
                self.analyst_model = if val.is_empty() {
                    None
                } else {
                    Some(val.to_string())
                };
            }
            "gpu_layers" => {
                if val == "auto" || val == "all" || val.parse::<i32>().is_ok() {
                    self.gpu_layers = val.to_string();
                } else {
                    return Err("gpu_layers debe ser 'auto', 'all' o un número entero".to_string());
                }
            }
            "ctx_size" => {
                let c: usize = val
                    .parse()
                    .map_err(|_| "ctx_size debe ser un entero positivo".to_string())?;
                if !(256..=131_072).contains(&c) {
                    return Err("ctx_size debe estar entre 256 y 131072".to_string());
                }
                self.ctx_size = c;
            }
            "threads" => {
                if val.is_empty() || val == "auto" {
                    self.threads = None;
                } else {
                    let t: u32 = val
                        .parse()
                        .map_err(|_| "threads debe ser un entero positivo o vacío".to_string())?;
                    if t == 0 || t > 512 {
                        return Err("threads debe estar entre 1 y 512".to_string());
                    }
                    self.threads = Some(t);
                }
            }
            "temperature" => {
                let t: f32 = val
                    .parse()
                    .map_err(|_| "temperature debe ser un número decimal".to_string())?;
                if !(0.0..=2.0).contains(&t) {
                    return Err("temperature debe estar entre 0.0 y 2.0".to_string());
                }
                self.temperature = t;
            }
            "top_p" => {
                let p: f32 = val
                    .parse()
                    .map_err(|_| "top_p debe ser un número decimal".to_string())?;
                if !(0.0..=1.0).contains(&p) {
                    return Err("top_p debe estar entre 0.0 y 1.0".to_string());
                }
                self.top_p = p;
            }
            "top_k" => {
                let k: u32 = val
                    .parse()
                    .map_err(|_| "top_k debe ser un entero positivo".to_string())?;
                self.top_k = k;
            }
            "repeat_penalty" => {
                let r: f32 = val
                    .parse()
                    .map_err(|_| "repeat_penalty debe ser un número decimal".to_string())?;
                if !(0.5..=2.5).contains(&r) {
                    return Err("repeat_penalty debe estar entre 0.5 y 2.5".to_string());
                }
                self.repeat_penalty = r;
            }
            "sandbox_enabled" => {
                self.sandbox_enabled = matches!(val.to_lowercase().as_str(), "true" | "1" | "yes" | "si");
            }
            "sandbox_network" => {
                self.sandbox_network = matches!(val.to_lowercase().as_str(), "true" | "1" | "yes" | "si");
            }
            "sandbox_timeout_secs" => {
                let s: u64 = val
                    .parse()
                    .map_err(|_| "sandbox_timeout_secs debe ser un entero".to_string())?;
                if !(1..=600).contains(&s) {
                    return Err("sandbox_timeout_secs debe estar entre 1 y 600".to_string());
                }
                self.sandbox_timeout_secs = s;
            }
            "max_output_bytes" => {
                let b: usize = val
                    .parse()
                    .map_err(|_| "max_output_bytes debe ser un entero".to_string())?;
                if !(1024..=32 * 1024 * 1024).contains(&b) {
                    return Err("max_output_bytes debe estar entre 1024 y 33554432".to_string());
                }
                self.max_output_bytes = b;
            }
            "default_mode" => match val.to_lowercase().as_str() {
                "code" | "docs" | "general" | "sandbox" => self.default_mode = val.to_lowercase(),
                _ => return Err("default_mode inválido (code|docs|general|sandbox)".to_string()),
            },
            other => return Err(format!("Clave de configuración desconocida: '{}'", other)),
        }
        Ok(())
    }

    pub fn effective_llama_base_url(&self) -> String {
        if let Some(url) = &self.llama_url {
            let trimmed = url.trim().trim_end_matches('/');
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        format!("http://127.0.0.1:{}", self.llama_port)
    }

    pub fn is_external_llama(&self) -> bool {
        self.llama_url
            .as_deref()
            .map(|u| !u.trim().is_empty())
            .unwrap_or(false)
    }

    pub fn is_loopback_host(&self) -> bool {
        matches!(
            self.server_host.trim(),
            "127.0.0.1" | "localhost" | "::1" | "[::1]"
        )
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        for d in [
            Path::new(&self.output_dir),
            Path::new(&self.sandbox_dir),
            Path::new(&self.rag_docs_dir),
            Path::new(&self.plugins_dir),
        ] {
            fs::create_dir_all(d)?;
        }
        Ok(())
    }
}
