use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// Resuelve el directorio HOME del usuario (Unix: HOME, Windows: USERPROFILE).
pub fn resolve_home_dir() -> PathBuf {
    #[cfg(unix)]
    {
        if let Ok(h) = env::var("HOME") {
            if !h.is_empty() {
                return PathBuf::from(h);
            }
        }
    }
    #[cfg(windows)]
    {
        if let Ok(h) = env::var("USERPROFILE") {
            if !h.is_empty() {
                return PathBuf::from(h);
            }
        }
        if let (Ok(drive), Ok(path)) = (env::var("HOMEDRIVE"), env::var("HOMEPATH")) {
            let combined = format!("{}{}", drive, path);
            if !combined.is_empty() {
                return PathBuf::from(combined);
            }
        }
    }
    env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// Resuelve el directorio raíz portable de Kiru:
/// 1. Variable de entorno `KIRU_HOME`
/// 2. `<dir_ejecutable>/kiru-data` (si existe, modo USB portable)
/// 3. `~/kiru/`
pub fn resolve_kiru_home() -> PathBuf {
    if let Ok(custom) = env::var("KIRU_HOME") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(parent) = exe.parent() {
            let portable = parent.join("kiru-data");
            if portable.is_dir() {
                return portable;
            }
        }
    }
    resolve_home_dir().join("kiru")
}

#[derive(Debug, Clone)]
pub struct KiruPaths {
    pub root: PathBuf,
}

impl KiruPaths {
    pub fn discover() -> Self {
        Self {
            root: resolve_kiru_home(),
        }
    }

    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn models(&self) -> PathBuf {
        self.root.join("models")
    }

    pub fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }

    pub fn output(&self) -> PathBuf {
        self.root.join("output")
    }

    pub fn sandbox(&self) -> PathBuf {
        self.root.join("sandbox")
    }

    pub fn rag(&self) -> PathBuf {
        self.root.join("rag")
    }

    pub fn plugins(&self) -> PathBuf {
        self.root.join("plugins")
    }

    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn config_file(&self) -> PathBuf {
        self.root.join("config.json")
    }

    pub fn policy_lua(&self) -> PathBuf {
        self.root.join("policy.lua")
    }

    pub fn legacy_config_file() -> PathBuf {
        resolve_home_dir()
            .join(".config")
            .join("kiru")
            .join("config.json")
    }

    pub fn default_llama_bin_name() -> &'static str {
        #[cfg(windows)]
        {
            "llama-server.exe"
        }
        #[cfg(not(windows))]
        {
            "llama-server"
        }
    }

    pub fn default_llama_bin(&self) -> PathBuf {
        self.bin().join(Self::default_llama_bin_name())
    }

    /// Crea todos los subdirectorios de trabajo si no existen.
    pub fn ensure_all(&self) -> std::io::Result<()> {
        let dirs = [
            self.root.clone(),
            self.models(),
            self.bin(),
            self.output(),
            self.sandbox(),
            self.rag(),
            self.plugins(),
            self.logs(),
        ];
        for d in dirs {
            fs::create_dir_all(d)?;
        }
        Ok(())
    }

    /// Busca un binario en `$PATH`.
    pub fn find_in_path(name: &str) -> Option<PathBuf> {
        let path_var = env::var_os("PATH")?;
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join(name);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
            #[cfg(windows)]
            {
                if candidate.extension().is_none() {
                    for ext in ["exe", "cmd", "bat"] {
                        let with_ext = dir.join(format!("{}.{}", name, ext));
                        if with_ext.is_file() {
                            return Some(with_ext);
                        }
                    }
                }
            }
        }
        None
    }
}

#[cfg(unix)]
pub fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    match fs::metadata(path) {
        Ok(meta) => meta.is_file() && (meta.permissions().mode() & 0o111) != 0,
        Err(_) => false,
    }
}

#[cfg(windows)]
pub fn is_executable_file(path: &Path) -> bool {
    path.is_file()
}
