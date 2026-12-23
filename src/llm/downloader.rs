use chrono::{DateTime, Local};
use futures_util::StreamExt;
use reqwest::header::{CONTENT_LENGTH, CONTENT_RANGE, RANGE};
use reqwest::Client;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::fs::OpenOptions;
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use walkdir::WalkDir;

use crate::core::protocol::InstalledModel;
use crate::file_manager::FileManager;
use crate::llm::catalog::HauhauModelSpec;

#[derive(Debug, Clone)]
pub struct PullUpdate {
    pub id: String,
    pub file: String,
    pub completed: u64,
    pub total: u64,
    pub percent: u8,
    pub status: String,
}

#[derive(Debug, Deserialize)]
struct HfModelInfo {
    #[serde(default)]
    siblings: Vec<HfSibling>,
}

#[derive(Debug, Deserialize)]
struct HfSibling {
    rfilename: String,
}

/// Selecciona el GGUF principal que coincida con `quant` (excluyendo `mmproj`) y,
/// si `needs_mmproj` es true, incluye también el archivo `mmproj*.gguf`.
pub fn select_gguf_files(
    siblings: &[String],
    quant: &str,
    needs_mmproj: bool,
) -> Result<Vec<String>, String> {
    let q_lower = quant.to_lowercase();

    let mut main_candidates: Vec<&String> = siblings
        .iter()
        .filter(|s| {
            let l = s.to_lowercase();
            l.ends_with(".gguf") && !l.starts_with("mmproj") && !l.contains("/mmproj")
        })
        .collect();

    main_candidates.sort();

    let main_file = main_candidates
        .iter()
        .find(|s| s.to_lowercase().contains(&q_lower))
        .or_else(|| {
            main_candidates
                .iter()
                .find(|s| s.to_lowercase().contains("q4_k_m"))
        })
        .or_else(|| main_candidates.first())
        .map(|s| (*s).clone())
        .ok_or_else(|| "No se encontró ningún archivo .gguf en el repositorio".to_string())?;

    let mut result = vec![main_file];

    if needs_mmproj {
        let mut mmproj_candidates: Vec<&String> = siblings
            .iter()
            .filter(|s| {
                let l = s.to_lowercase();
                l.ends_with(".gguf") && (l.starts_with("mmproj") || l.contains("/mmproj"))
            })
            .collect();
        mmproj_candidates.sort();

        if let Some(mm) = mmproj_candidates
            .iter()
            .find(|s| s.to_lowercase().contains("f16") || s.to_lowercase().contains("bf16"))
            .or_else(|| mmproj_candidates.first())
        {
            result.push((*mm).clone());
        }
    }

    Ok(result)
}

pub fn repo_slug(repo: &str) -> String {
    repo.replace(['/', '\\'], "__")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_' || *c == '.')
        .collect()
}

/// Descarga un archivo a `<dest>.part` con soporte de reanudación HTTP `Range` y rename atómico.
pub async fn download_file<F>(
    client: &Client,
    url: &str,
    dest: &Path,
    model_id: &str,
    cancel: CancellationToken,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(PullUpdate) + Send,
{
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("Error creando directorio {}: {}", parent.display(), e))?;
    }

    let file_name = dest
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("model.gguf")
        .to_string();
    let part_path = dest.with_extension(format!(
        "{}.part",
        dest.extension().and_then(|e| e.to_str()).unwrap_or("gguf")
    ));

    let existing_len = tokio::fs::metadata(&part_path)
        .await
        .map(|m| m.len())
        .unwrap_or(0);

    let mut req = client.get(url);
    if existing_len > 0 {
        req = req.header(RANGE, format!("bytes={}-", existing_len));
    }

    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err("Descarga cancelada".to_string()),
        r = req.send() => r.map_err(|e| format!("Error iniciando descarga: {}", e))?,
    };

    let status = resp.status();
    if status.as_u16() == 416 {
        // Rango no satisfacible: puede que el archivo .part ya esté completo.
        tokio::fs::rename(&part_path, dest)
            .await
            .map_err(|e| format!("Error finalizando archivo: {}", e))?;
        return Ok(());
    }
    if !status.is_success() {
        return Err(format!("Error HTTP {} descargando {}", status, url));
    }

    let (mut file, mut downloaded, total) = if status.as_u16() == 206 {
        let total = resp
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.rsplit('/').next())
            .and_then(|n| n.parse::<u64>().ok())
            .or_else(|| {
                resp.headers()
                    .get(CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|n| n.parse::<u64>().ok())
                    .map(|len| len + existing_len)
            })
            .unwrap_or(0);
        let f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part_path)
            .await
            .map_err(|e| format!("Error abriendo .part para reanudar: {}", e))?;
        (f, existing_len, total)
    } else {
        let total = resp
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|n| n.parse::<u64>().ok())
            .unwrap_or(0);
        let f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&part_path)
            .await
            .map_err(|e| format!("Error creando archivo .part: {}", e))?;
        (f, 0u64, total)
    };

    let mut stream = resp.bytes_stream();
    let mut last_emit = Instant::now() - Duration::from_secs(1);

    on_progress(PullUpdate {
        id: model_id.to_string(),
        file: file_name.clone(),
        completed: downloaded,
        total,
        percent: if total > 0 {
            ((downloaded as f64 / total as f64) * 100.0).min(100.0) as u8
        } else {
            0
        },
        status: if downloaded > 0 {
            format!("Reanudando {}...", file_name)
        } else {
            format!("Descargando {}...", file_name)
        },
    });

    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                let _ = file.flush().await;
                return Err("Descarga cancelada (se conserva .part para reanudar)".to_string());
            }
            maybe_chunk = stream.next() => {
                match maybe_chunk {
                    Some(Ok(chunk)) => {
                        file.write_all(&chunk)
                            .await
                            .map_err(|e| format!("Error escribiendo disco: {}", e))?;
                        downloaded += chunk.len() as u64;
                        if last_emit.elapsed() >= Duration::from_millis(250) {
                            last_emit = Instant::now();
                            let pct = if total > 0 {
                                ((downloaded as f64 / total as f64) * 100.0).min(100.0) as u8
                            } else {
                                0
                            };
                            on_progress(PullUpdate {
                                id: model_id.to_string(),
                                file: file_name.clone(),
                                completed: downloaded,
                                total,
                                percent: pct,
                                status: format!("Descargando {} ({}/{})",
                                    file_name,
                                    FileManager::human_size(downloaded),
                                    if total > 0 { FileManager::human_size(total) } else { "?".into() }
                                ),
                            });
                        }
                    }
                    Some(Err(e)) => {
                        let _ = file.flush().await;
                        return Err(format!("Error de red en descarga: {}", e));
                    }
                    None => break,
                }
            }
        }
    }

    file.flush()
        .await
        .map_err(|e| format!("Error finalizando escritura: {}", e))?;
    drop(file);

    if total > 0 && downloaded != total {
        return Err(format!(
            "Descarga incompleta ({} de {} bytes). Reintenta para reanudar.",
            downloaded, total
        ));
    }

    tokio::fs::rename(&part_path, dest)
        .await
        .map_err(|e| format!("Error renombrando archivo final: {}", e))?;

    on_progress(PullUpdate {
        id: model_id.to_string(),
        file: file_name.clone(),
        completed: downloaded,
        total: total.max(downloaded),
        percent: 100,
        status: format!("Completado: {}", file_name),
    });

    Ok(())
}

/// Coordina descargas de HuggingFace evitando duplicados y permitiendo cancelación.
#[derive(Clone, Default)]
pub struct DownloadCoordinator {
    active: Arc<Mutex<HashMap<String, CancellationToken>>>,
}

impl DownloadCoordinator {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn cancel(&self, id: &str) -> bool {
        let map = self.active.lock().await;
        if let Some(tok) = map.get(id) {
            tok.cancel();
            true
        } else {
            false
        }
    }

    pub async fn pull_spec<F>(
        &self,
        spec: &HauhauModelSpec,
        models_dir: &Path,
        mut on_progress: F,
    ) -> Result<PathBuf, String>
    where
        F: FnMut(PullUpdate) + Send,
    {
        let token = CancellationToken::new();
        {
            let mut map = self.active.lock().await;
            if map.contains_key(&spec.id) {
                return Err(format!("El modelo '{}' ya se está descargando", spec.id));
            }
            map.insert(spec.id.clone(), token.clone());
        }

        let result = self
            .do_pull(spec, models_dir, token, &mut on_progress)
            .await;

        let mut map = self.active.lock().await;
        map.remove(&spec.id);
        result
    }

    async fn do_pull<F>(
        &self,
        spec: &HauhauModelSpec,
        models_dir: &Path,
        cancel: CancellationToken,
        on_progress: &mut F,
    ) -> Result<PathBuf, String>
    where
        F: FnMut(PullUpdate) + Send,
    {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .user_agent("Kiru/3.0")
            .build()
            .map_err(|e| format!("Error creando cliente HTTP: {}", e))?;

        let api_url = format!("https://huggingface.co/api/models/{}", spec.repo);
        on_progress(PullUpdate {
            id: spec.id.clone(),
            file: String::new(),
            completed: 0,
            total: 0,
            percent: 0,
            status: format!("Consultando HuggingFace ({})...", spec.repo),
        });

        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err("Descarga cancelada".to_string()),
            r = client.get(&api_url).send() => r.map_err(|e| format!("Error consultando API de HuggingFace: {}", e))?,
        };

        if !resp.status().is_success() {
            return Err(format!(
                "HuggingFace respondió HTTP {} para {}",
                resp.status(),
                spec.repo
            ));
        }

        let info: HfModelInfo = resp
            .json()
            .await
            .map_err(|e| format!("Error leyendo respuesta de HuggingFace: {}", e))?;
        let siblings: Vec<String> = info.siblings.into_iter().map(|s| s.rfilename).collect();
        let files = select_gguf_files(&siblings, &spec.quant, spec.needs_mmproj)?;

        let target_dir = models_dir.join(repo_slug(&spec.repo));
        tokio::fs::create_dir_all(&target_dir)
            .await
            .map_err(|e| format!("Error creando carpeta {}: {}", target_dir.display(), e))?;

        let mut main_path = None;
        for rel in files {
            let safe_name = Path::new(&rel)
                .file_name()
                .ok_or_else(|| format!("Nombre de archivo inválido en HF: {}", rel))?;
            let dest = target_dir.join(safe_name);
            let url = format!("https://huggingface.co/{}/resolve/main/{}", spec.repo, rel);

            if !dest.is_file() {
                download_file(&client, &url, &dest, &spec.id, cancel.clone(), |u| {
                    on_progress(u)
                })
                .await?;
            }
            if main_path.is_none() {
                main_path = Some(dest);
            }
        }

        main_path.ok_or_else(|| "No se descargó ningún modelo principal".to_string())
    }
}

/// Recorre `models_dir` buscando modelos `.gguf` instalados (excluye `mmproj*` y `*.part`).
pub fn list_installed_models(models_dir: &Path) -> Vec<InstalledModel> {
    let mut models = Vec::new();
    if !models_dir.exists() {
        return models;
    }

    for entry in WalkDir::new(models_dir).max_depth(3).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let lower = name.to_lowercase();
        if !lower.ends_with(".gguf") || lower.starts_with("mmproj") {
            continue;
        }
        let meta = match fs::metadata(path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        let size_bytes = meta.len();
        let modified_at = meta
            .modified()
            .ok()
            .map(|st| {
                let dt: DateTime<Local> = st.into();
                dt.format("%Y-%m-%d %H:%M").to_string()
            })
            .unwrap_or_else(|| "-".to_string());

        let has_mmproj = path
            .parent()
            .and_then(|dir| fs::read_dir(dir).ok())
            .map(|entries| {
                entries.flatten().any(|e| {
                    let n = e.file_name().to_string_lossy().to_lowercase();
                    n.starts_with("mmproj") && n.ends_with(".gguf")
                })
            })
            .unwrap_or(false);

        models.push(InstalledModel {
            name: name.to_string(),
            path: path.to_string_lossy().to_string(),
            size_bytes,
            size_human: FileManager::human_size(size_bytes),
            has_mmproj,
            modified_at,
        });
    }

    models.sort_by(|a, b| a.name.cmp(&b.name));
    models
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        http::{header, HeaderMap, StatusCode},
        response::Response,
        routing::get,
        Router,
    };

    #[test]
    fn select_gguf_picks_quant_and_optional_mmproj() {
        let siblings = vec![
            "README.md".to_string(),
            "Model-BF16.gguf".to_string(),
            "Model-Q4_K_M.gguf".to_string(),
            "Model-Q8_0.gguf".to_string(),
            "mmproj-Model-BF16.gguf".to_string(),
        ];

        let no_mm = select_gguf_files(&siblings, "Q4_K_M", false).unwrap();
        assert_eq!(no_mm, vec!["Model-Q4_K_M.gguf"]);

        let with_mm = select_gguf_files(&siblings, "Q4_K_M", true).unwrap();
        assert_eq!(with_mm, vec!["Model-Q4_K_M.gguf", "mmproj-Model-BF16.gguf"]);
    }

    #[tokio::test]
    async fn download_resumes_with_http_range() {
        let payload = b"0123456789ABCDEFGH";
        let app = Router::new().route(
            "/file.gguf",
            get(move |headers: HeaderMap| async move {
                if let Some(range) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
                    if let Some(rest) = range.strip_prefix("bytes=") {
                        if let Some(start_str) = rest.strip_suffix('-') {
                            let start: usize = start_str.parse().unwrap();
                            let slice = payload[start..].to_vec();
                            return Response::builder()
                                .status(StatusCode::PARTIAL_CONTENT)
                                .header(
                                    header::CONTENT_RANGE,
                                    format!("bytes {}-{}/{}", start, payload.len() - 1, payload.len()),
                                )
                                .header(header::CONTENT_LENGTH, slice.len().to_string())
                                .body(axum::body::Body::from(slice))
                                .unwrap();
                        }
                    }
                }
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_LENGTH, payload.len().to_string())
                    .body(axum::body::Body::from(payload.to_vec()))
                    .unwrap()
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let tmp = std::env::temp_dir().join(format!("kiru_dl_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let dest = tmp.join("file.gguf");
        let part = tmp.join("file.gguf.part");
        fs::write(&part, &payload[..6]).unwrap();

        let client = Client::new();
        download_file(
            &client,
            &format!("http://{}/file.gguf", addr),
            &dest,
            "test",
            CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap();

        assert_eq!(fs::read(&dest).unwrap(), payload);
        assert!(!part.exists());

        let _ = fs::remove_dir_all(&tmp);
        server.abort();
    }
}
