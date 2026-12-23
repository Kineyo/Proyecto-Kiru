use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

static BLOCK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)```([a-zA-Z0-9_#\+\.\-]*)\r?\n(.*?)\r?\n```").unwrap());

static FILENAME_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r#"(?i)(?:#|//|--|/\*|<!--)\s*filename:\s*([^\r\n\*<>]+)"#,
        r#"(?i)(?:#|//|--)\s*(?:file|archivo):\s*([^\r\n\*<>]+)"#,
        r#"(?i)(?:#|//|--)\s*([a-zA-Z0-9_\-]+\.[a-zA-Z0-9]{1,5})\b"#,
    ]
    .into_iter()
    .filter_map(|p| Regex::new(p).ok())
    .collect()
});

const MAX_FILENAME_LEN: usize = 120;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedCode {
    pub filename: String,
    pub language: String,
    pub extension: String,
    pub code: String,
    pub path: Option<String>,
}

#[derive(Clone)]
pub struct CodeExtractor {
    lang_extensions: HashMap<&'static str, &'static str>,
}

impl Default for CodeExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl CodeExtractor {
    pub fn new() -> Self {
        let mut m = HashMap::new();
        // C / C++ / Rust
        m.insert("rust", "rs");
        m.insert("rs", "rs");
        m.insert("c", "c");
        m.insert("cpp", "cpp");
        m.insert("c++", "cpp");
        m.insert("cxx", "cpp");
        m.insert("h", "h");
        m.insert("hpp", "hpp");

        // Python / Ruby / Perl / Lua
        m.insert("python", "py");
        m.insert("py", "py");
        m.insert("ruby", "rb");
        m.insert("rb", "rb");
        m.insert("perl", "pl");
        m.insert("lua", "lua");

        // JavaScript / TypeScript / Web
        m.insert("javascript", "js");
        m.insert("js", "js");
        m.insert("typescript", "ts");
        m.insert("ts", "ts");
        m.insert("jsx", "jsx");
        m.insert("tsx", "tsx");
        m.insert("html", "html");
        m.insert("htm", "html");
        m.insert("css", "css");
        m.insert("scss", "scss");
        m.insert("vue", "vue");
        m.insert("svelte", "svelte");

        // Systems & Backend
        m.insert("go", "go");
        m.insert("golang", "go");
        m.insert("csharp", "cs");
        m.insert("cs", "cs");
        m.insert("java", "java");
        m.insert("kotlin", "kt");
        m.insert("kt", "kt");
        m.insert("scala", "scala");
        m.insert("swift", "swift");
        m.insert("zig", "zig");
        m.insert("nim", "nim");

        // Shell & Scripts
        m.insert("bash", "sh");
        m.insert("sh", "sh");
        m.insert("zsh", "sh");
        m.insert("shell", "sh");
        m.insert("powershell", "ps1");
        m.insert("ps1", "ps1");
        m.insert("batch", "bat");
        m.insert("bat", "bat");
        m.insert("cmd", "bat");

        // Data & Config
        m.insert("json", "json");
        m.insert("yaml", "yaml");
        m.insert("yml", "yml");
        m.insert("toml", "toml");
        m.insert("xml", "xml");
        m.insert("sql", "sql");
        m.insert("dockerfile", "Dockerfile");
        m.insert("docker", "Dockerfile");
        m.insert("make", "Makefile");
        m.insert("makefile", "Makefile");
        m.insert("cmake", "cmake");
        m.insert("markdown", "md");
        m.insert("md", "md");
        m.insert("text", "txt");
        m.insert("txt", "txt");

        Self {
            lang_extensions: m,
        }
    }

    pub fn get_extension(&self, lang: &str) -> String {
        let clean = lang.trim().to_lowercase();
        self.lang_extensions
            .get(clean.as_str())
            .unwrap_or(&"txt")
            .to_string()
    }

    /// Sanea un nombre de archivo: solo `[A-Za-z0-9._-]`, sin `..`, sin archivos ocultos,
    /// y longitud acotada.
    pub fn sanitize_filename(raw: &str, default_ext: &str) -> String {
        let base = raw
            .trim()
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("")
            .trim();

        let filtered: String = base
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_' || *c == '-')
            .collect();

        let mut cleaned = filtered;
        while cleaned.contains("..") {
            cleaned = cleaned.replace("..", ".");
        }
        cleaned = cleaned.trim_start_matches('.').to_string();
        cleaned = cleaned.trim_end_matches('.').to_string();

        if cleaned.len() > MAX_FILENAME_LEN {
            cleaned.truncate(MAX_FILENAME_LEN);
        }

        if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
            return format!("snippet.{}", default_ext);
        }
        cleaned
    }

    pub fn extract_filename(&self, code: &str, default_ext: &str) -> String {
        for re in FILENAME_PATTERNS.iter() {
            for line in code.lines().take(5) {
                if let Some(caps) = re.captures(line) {
                    if let Some(matched) = caps.get(1) {
                        let candidate = matched.as_str().trim();
                        if candidate.starts_with('.') {
                            continue;
                        }
                        let sanitized = Self::sanitize_filename(candidate, default_ext);
                        if !sanitized.is_empty() && sanitized != format!("snippet.{}", default_ext) {
                            return sanitized;
                        }
                    }
                }
            }
        }

        // Hash de respaldo de 32 bits
        let mut hasher = DefaultHasher::new();
        code.hash(&mut hasher);
        let hash_val = (hasher.finish() & 0xFFFF_FFFF) as u32;
        format!("snippet_{:08x}.{}", hash_val, default_ext)
    }

    pub fn extract_blocks(&self, text: &str) -> Vec<ExtractedCode> {
        let mut results = Vec::new();

        for cap in BLOCK_RE.captures_iter(text) {
            let raw_lang = cap.get(1).map_or("", |m| m.as_str()).trim();
            let code = cap.get(2).map_or("", |m| m.as_str()).to_string();

            if code.trim().is_empty() {
                continue;
            }

            let ext = self.get_extension(raw_lang);
            let filename = self.extract_filename(&code, &ext);

            results.push(ExtractedCode {
                filename,
                language: if raw_lang.is_empty() {
                    ext.clone()
                } else {
                    raw_lang.to_string()
                },
                extension: ext,
                code,
                path: None,
            });
        }

        results
    }

    fn unique_target_path(output_dir: &Path, filename: &str) -> PathBuf {
        let initial = output_dir.join(filename);
        if !initial.exists() {
            return initial;
        }
        let p = Path::new(filename);
        let stem = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("snippet");
        let ext = p.extension().and_then(|e| e.to_str());

        for idx in 1..10_000 {
            let candidate_name = match ext {
                Some(e) if !e.is_empty() => format!("{}-{}.{}", stem, idx, e),
                _ => format!("{}-{}", stem, idx),
            };
            let candidate = output_dir.join(candidate_name);
            if !candidate.exists() {
                return candidate;
            }
        }
        initial
    }

    pub fn save_all(&self, blocks: &mut [ExtractedCode], output_dir: &str) -> std::io::Result<()> {
        let out_path = Path::new(output_dir);
        fs::create_dir_all(out_path)?;
        for block in blocks.iter_mut() {
            let safe_name = Self::sanitize_filename(&block.filename, &block.extension);
            let target_path = Self::unique_target_path(out_path, &safe_name);
            fs::write(&target_path, &block.code)?;
            if let Some(final_name) = target_path.file_name().and_then(|s| s.to_str()) {
                block.filename = final_name.to_string();
            }
            block.path = Some(target_path.to_string_lossy().to_string());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_traversal_and_dotfiles() {
        assert_eq!(CodeExtractor::sanitize_filename("../../etc/passwd", "txt"), "passwd");
        assert_eq!(CodeExtractor::sanitize_filename(".bashrc", "sh"), "bashrc");
        assert_eq!(CodeExtractor::sanitize_filename("..hidden..rs", "rs"), "hidden.rs");
        assert_eq!(CodeExtractor::sanitize_filename("main.rs", "rs"), "main.rs");
    }

    #[test]
    fn avoids_overwriting_collisions() {
        let tmp = std::env::temp_dir().join(format!("kiru_ext_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let ext = CodeExtractor::new();
        let mut blocks = vec![
            ExtractedCode {
                filename: "main.rs".into(),
                language: "rust".into(),
                extension: "rs".into(),
                code: "fn main() {}".into(),
                path: None,
            },
            ExtractedCode {
                filename: "main.rs".into(),
                language: "rust".into(),
                extension: "rs".into(),
                code: "fn main() { println!(\"2\"); }".into(),
                path: None,
            },
        ];

        ext.save_all(&mut blocks, tmp.to_str().unwrap()).unwrap();
        assert_eq!(blocks[0].filename, "main.rs");
        assert_eq!(blocks[1].filename, "main-1.rs");

        let _ = fs::remove_dir_all(&tmp);
    }
}
