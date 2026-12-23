use axum::{
    http::{header, StatusCode},
    response::{Html, IntoResponse, Response},
};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "frontend/"]
pub struct FrontendAssets;

/// Genera `index.html` con el `<meta name="kiru-token">` inyectado una sola vez en memoria.
pub fn render_index_html(token: &str) -> String {
    let raw = FrontendAssets::get("templates/index.html")
        .map(|f| String::from_utf8_lossy(&f.data).to_string())
        .unwrap_or_else(|| "<h1>Error: index.html embebido no encontrado</h1>".to_string());

    let meta = format!(r#"<meta name="kiru-token" content="{}">"#, token);
    if raw.contains("</head>") {
        raw.replacen("</head>", &format!("    {}\n</head>", meta), 1)
    } else {
        format!("{}\n{}", meta, raw)
    }
}

pub fn serve_embedded_static(path: &str) -> Response {
    let clean = path.trim_start_matches('/');
    // Mapear /assets/apariencia.jpeg a static/img/apariencia.jpeg para no duplicar 2.6 MB.
    let asset_key = if clean == "assets/apariencia.jpeg" {
        "static/img/apariencia.jpeg"
    } else {
        clean
    };

    if let Some(content) = FrontendAssets::get(asset_key) {
        let mime = mime_guess::from_path(asset_key).first_or_octet_stream();
        return (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, mime.as_ref().to_string()),
                (
                    header::CACHE_CONTROL,
                    "public, max-age=3600".to_string(),
                ),
            ],
            content.data.into_owned(),
        )
            .into_response();
    }

    (StatusCode::NOT_FOUND, Html("Not Found")).into_response()
}
