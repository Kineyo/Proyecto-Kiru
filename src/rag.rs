use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use walkdir::WalkDir;

#[derive(Debug, Clone)]
pub struct RagChunk {
    pub source: String,
    pub source_lower: String,
    pub chunk_id: usize,
    pub content: String,
}

#[derive(Clone, Default)]
pub struct RagEngine {
    docs_dir: String,
    chunks: Vec<RagChunk>,
    inverted_index: HashMap<String, Vec<usize>>,
}

impl RagEngine {
    pub fn new(docs_dir: &str) -> Self {
        let mut engine = Self {
            docs_dir: docs_dir.to_string(),
            chunks: Vec::new(),
            inverted_index: HashMap::new(),
        };
        engine.index_markdown();
        engine
    }

    fn tokenize(text: &str) -> HashSet<String> {
        text.to_lowercase()
            .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
            .filter(|w| w.len() >= 3)
            .map(|w| w.to_string())
            .collect()
    }

    pub fn index_markdown(&mut self) -> usize {
        self.chunks.clear();
        self.inverted_index.clear();

        let path = Path::new(&self.docs_dir);
        if !path.exists() {
            return 0;
        }

        for entry in WalkDir::new(path).into_iter().flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            if entry
                .path()
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("md"))
                != Some(true)
            {
                continue;
            }

            if let Ok(content) = fs::read_to_string(entry.path()) {
                let source = entry.file_name().to_string_lossy().to_string();
                let source_lower = source.to_lowercase();
                let words: Vec<&str> = content.split_whitespace().collect();
                let chunk_size = 350;
                let overlap = 50;

                let mut i = 0;
                let mut chunk_id = 0;
                while i < words.len() {
                    let end = (i + chunk_size).min(words.len());
                    let chunk_text = words[i..end].join(" ");
                    let terms = Self::tokenize(&chunk_text);
                    let idx = self.chunks.len();

                    for term in terms {
                        self.inverted_index.entry(term).or_default().push(idx);
                    }

                    self.chunks.push(RagChunk {
                        source: source.clone(),
                        source_lower: source_lower.clone(),
                        chunk_id,
                        content: chunk_text,
                    });

                    chunk_id += 1;
                    if end == words.len() {
                        break;
                    }
                    i += chunk_size.saturating_sub(overlap).max(1);
                }
            }
        }

        self.chunks.len()
    }

    pub fn query(&self, query_text: &str, top_k: usize) -> Option<String> {
        if self.chunks.is_empty() || top_k == 0 {
            return None;
        }

        let query_terms = Self::tokenize(query_text);
        if query_terms.is_empty() {
            return None;
        }

        let mut scores: HashMap<usize, f32> = HashMap::new();

        for q in &query_terms {
            if let Some(postings) = self.inverted_index.get(q) {
                for &chunk_idx in postings {
                    let ch = &self.chunks[chunk_idx];
                    let entry = scores.entry(chunk_idx).or_insert(0.0);
                    *entry += 1.0;
                    if ch.source_lower.contains(q.as_str()) {
                        *entry += 2.5;
                    }
                }
            }
        }

        if scores.is_empty() {
            return None;
        }

        let mut ranked: Vec<(usize, f32)> = scores.into_iter().collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        let top_results: Vec<String> = ranked
            .into_iter()
            .take(top_k)
            .map(|(idx, score)| {
                let ch = &self.chunks[idx];
                format!(
                    "--- [Fuente: {} (Chunk #{}, Relevancia: {:.1})] ---\n{}",
                    ch.source, ch.chunk_id, score, ch.content
                )
            })
            .collect();

        Some(top_results.join("\n\n"))
    }

    pub fn total_chunks(&self) -> usize {
        self.chunks.len()
    }
}
