use reqwest::Client;
use serde::Deserialize;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::paths::KiruPaths;

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

fn platform_asset_keywords() -> &'static [&'static str] {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        &["ubuntu-x64", "linux-x64", "ubuntu-x86_64"]
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        &["win-cpu-x64", "win-avx2-x64", "win-x64"]
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        &["macos-arm64"]
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        &["macos-x64"]
    }
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
    )))]
    {
        &[]
    }
}

fn manual_instructions(paths: &KiruPaths) -> String {
    format!(
        "No se encontró un paquete binario compatible en los releases recientes de ggml-org/llama.cpp.\n\
         Opciones:\n\
         1. Descarga llama.cpp desde https://github.com/ggml-org/llama.cpp/releases\n\
         2. Copia '{}' (y sus librerías) en: {}\n\
         3. O compila llama.cpp con CMake y apunta 'llama_server_bin' o 'llama_url' en config.json.",
        KiruPaths::default_llama_bin_name(),
        paths.bin().display()
    )
}

/// Descarga y extrae `llama-server` en `KIRU_HOME/bin/`.
pub async fn setup_llama(paths: &KiruPaths) -> Result<PathBuf, String> {
    let keywords = platform_asset_keywords();
    if keywords.is_empty() {
        return Err(manual_instructions(paths));
    }

    let client = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(300))
        .user_agent("Kiru/3.0")
        .build()
        .map_err(|e| format!("Error creando cliente HTTP: {}", e))?;

    // Consultar los últimos 10 releases (no solo /latest, que puede no incluir binarios).
    let api_url = "https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=10";
    let releases: Vec<GhRelease> = client
        .get(api_url)
        .send()
        .await
        .map_err(|e| format!("Error consultando GitHub releases: {}\n{}", e, manual_instructions(paths)))?
        .error_for_status()
        .map_err(|e| format!("GitHub devolvió error: {}\n{}", e, manual_instructions(paths)))?
        .json()
        .await
        .map_err(|e| format!("Error parseando releases de GitHub: {}", e))?;

    let mut chosen: Option<(&GhRelease, &GhAsset)> = None;
    'outer: for rel in &releases {
        for kw in keywords {
            if let Some(asset) = rel.assets.iter().find(|a| {
                let n = a.name.to_lowercase();
                n.ends_with(".zip") && n.contains(kw) && !n.contains("cuda") && !n.contains("rocm")
            }) {
                chosen = Some((rel, asset));
                break 'outer;
            }
        }
    }

    let Some((rel, asset)) = chosen else {
        return Err(manual_instructions(paths));
    };

    println!("📦 Descargando llama.cpp {} ({})...", rel.tag_name, asset.name);
    let bytes = client
        .get(&asset.browser_download_url)
        .send()
        .await
        .map_err(|e| format!("Error descargando {}: {}", asset.name, e))?
        .error_for_status()
        .map_err(|e| format!("Error HTTP descargando {}: {}", asset.name, e))?
        .bytes()
        .await
        .map_err(|e| format!("Error leyendo zip: {}", e))?;

    fs::create_dir_all(paths.bin()).map_err(|e| format!("Error creando dir bin: {}", e))?;
    let bin_dir = paths.bin();
    let target_exe_name = KiruPaths::default_llama_bin_name();

    let cursor = io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| format!("Zip inválido: {}", e))?;

    let mut installed_bin: Option<PathBuf> = None;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("Error leyendo entrada zip: {}", e))?;
        if entry.is_dir() {
            continue;
        }
        let Some(file_name) = Path::new(entry.name())
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
        else {
            continue;
        };
        let lower = file_name.to_lowercase();
        let is_needed = file_name == target_exe_name
            || lower.contains(".so")
            || lower.ends_with(".dll")
            || lower.ends_with(".dylib");

        if !is_needed {
            continue;
        }

        let out_path = bin_dir.join(&file_name);
        let mut out_file = File::create(&out_path)
            .map_err(|e| format!("Error creando {}: {}", out_path.display(), e))?;
        io::copy(&mut entry, &mut out_file)
            .map_err(|e| format!("Error extrayendo {}: {}", file_name, e))?;

        #[cfg(unix)]
        if file_name == target_exe_name || lower.contains(".so") || lower.ends_with(".dylib") {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&out_path).map_err(|e| e.to_string())?.permissions();
            perms.set_mode(0o755);
            let _ = fs::set_permissions(&out_path, perms);
        }

        if file_name == target_exe_name {
            installed_bin = Some(out_path);
        }
    }

    installed_bin.ok_or_else(|| {
        format!(
            "El archivo {} no contenía '{}'.\n{}",
            asset.name,
            target_exe_name,
            manual_instructions(paths)
        )
    })
}
