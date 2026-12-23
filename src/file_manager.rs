use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutputFileInfo {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub size_human: String,
    pub modified: String,
    pub extension: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OutputStats {
    pub total_files: usize,
    pub total_size: u64,
    pub total_size_human: String,
    pub languages: HashMap<String, usize>,
}

#[derive(Clone, Default)]
pub struct FileManager;

impl FileManager {
    pub fn new() -> Self {
        Self
    }

    pub fn human_size(bytes: u64) -> String {
        const KB: f64 = 1024.0;
        const MB: f64 = KB * 1024.0;
        const GB: f64 = MB * 1024.0;

        let b = bytes as f64;
        if b < KB {
            format!("{} B", bytes)
        } else if b < MB {
            format!("{:.1} KB", b / KB)
        } else if b < GB {
            format!("{:.1} MB", b / MB)
        } else {
            format!("{:.2} GB", b / GB)
        }
    }

    /// Resuelve un nombre de archivo de forma estricta dentro de `output_dir`.
    /// Bloquea path traversal (`..`, `/`, `\`, NUL), rutas absolutas y symlinks que salgan de `output_dir`.
    pub fn resolve_in_output(output_dir: &Path, filename: &str) -> Result<PathBuf, String> {
        if filename.is_empty()
            || filename.contains('\0')
            || filename.contains('/')
            || filename.contains('\\')
            || filename == "."
            || filename == ".."
            || filename.contains("..")
        {
            return Err("Nombre de archivo inválido".to_string());
        }

        let canon_dir = fs::canonicalize(output_dir)
            .map_err(|_| "El directorio de salida no existe".to_string())?;
        let candidate = canon_dir.join(filename);

        let sym_meta =
            fs::symlink_metadata(&candidate).map_err(|_| "Archivo no encontrado".to_string())?;
        if sym_meta.file_type().is_symlink() {
            return Err("Acceso denegado: enlaces simbólicos no permitidos".to_string());
        }

        let canon_target =
            fs::canonicalize(&candidate).map_err(|_| "Archivo no encontrado".to_string())?;
        if !canon_target.starts_with(&canon_dir) || !canon_target.is_file() {
            return Err("Acceso denegado fuera del directorio de salida".to_string());
        }
        Ok(canon_target)
    }

    /// Escanea `output_dir` una sola vez y devuelve `(archivos, estadisticas)` ordenados por fecha real.
    pub fn list_with_stats(&self, output_dir: &str) -> (Vec<OutputFileInfo>, OutputStats) {
        let mut entries_with_time: Vec<(SystemTime, OutputFileInfo)> = Vec::new();
        let mut languages: HashMap<String, usize> = HashMap::new();
        let mut total_size: u64 = 0;

        let path = Path::new(output_dir);
        if path.exists() {
            if let Ok(entries) = fs::read_dir(path) {
                for entry in entries.flatten() {
                    let Ok(file_type) = entry.file_type() else {
                        continue;
                    };
                    if !file_type.is_file() {
                        continue;
                    }
                    let file_path = entry.path();
                    let name = entry.file_name().to_string_lossy().to_string();
                    let ext = file_path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_string();

                    let metadata = entry.metadata().ok();
                    let size = metadata.as_ref().map(|m| m.len()).unwrap_or(0);
                    let mtime = metadata
                        .and_then(|m| m.modified().ok())
                        .unwrap_or(SystemTime::UNIX_EPOCH);
                    let modified = if mtime == SystemTime::UNIX_EPOCH {
                        "-".to_string()
                    } else {
                        let dt: DateTime<Local> = mtime.into();
                        dt.format("%Y-%m-%d %H:%M:%S").to_string()
                    };

                    total_size += size;
                    let lang_key = if ext.is_empty() {
                        "other".to_string()
                    } else {
                        ext.clone()
                    };
                    *languages.entry(lang_key).or_insert(0) += 1;

                    entries_with_time.push((
                        mtime,
                        OutputFileInfo {
                            name,
                            path: file_path.to_string_lossy().to_string(),
                            size,
                            size_human: Self::human_size(size),
                            modified,
                            extension: ext,
                        },
                    ));
                }
            }
        }

        entries_with_time.sort_by_key(|a| std::cmp::Reverse(a.0));
        let files: Vec<OutputFileInfo> = entries_with_time.into_iter().map(|(_, f)| f).collect();
        let stats = OutputStats {
            total_files: files.len(),
            total_size,
            total_size_human: Self::human_size(total_size),
            languages,
        };
        (files, stats)
    }

    pub fn delete_in_output(&self, output_dir: &Path, filename: &str) -> Result<(), String> {
        let target = Self::resolve_in_output(output_dir, filename)?;
        fs::remove_file(target).map_err(|e| format!("Error eliminando archivo: {}", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_blocks_traversal_and_symlinks() {
        let base = std::env::temp_dir().join(format!("kiru_fm_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let out = base.join("out");
        let outside = base.join("secret.txt");
        fs::create_dir_all(&out).unwrap();
        fs::write(&outside, "secret").unwrap();
        fs::write(out.join("ok.txt"), "hello").unwrap();

        assert!(FileManager::resolve_in_output(&out, "ok.txt").is_ok());
        assert!(FileManager::resolve_in_output(&out, "../secret.txt").is_err());
        assert!(FileManager::resolve_in_output(&out, "../../etc/passwd").is_err());
        assert!(FileManager::resolve_in_output(&out, "a/b.txt").is_err());
        assert!(FileManager::resolve_in_output(&out, "..").is_err());
        assert!(FileManager::resolve_in_output(&out, "a..b").is_err());
        assert!(FileManager::resolve_in_output(&out, "/etc/passwd").is_err());

        #[cfg(unix)]
        {
            let link = out.join("escape_link.txt");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert!(FileManager::resolve_in_output(&out, "escape_link.txt").is_err());
        }

        let _ = fs::remove_dir_all(&base);
    }
}
