# AGENTS.md — Guía para Agentes y Contribuidores de Kiru v3.0

## Resumen de Arquitectura

Kiru v3.0 es un asistente de IA **100% portable en Rust** con cuatro interfaces sobre un mismo núcleo (`src/core/engine.rs` + `src/core/protocol.rs`):

- **GUI nativa (`--gui`, por defecto)**: `src/gui/iced_app.rs` (Iced, sin WebView).
- **CLI TUI (`--cli`)**: `src/cli/repl.rs` (Ratatui + Crossterm, arquitectura Elm, logo de nodos y comandos `/help`, `/model`, `/server`, `/sandbox`, `/config`).
- **Modo Headless (`--headless` / `kiru headless`)**: `src/gui/server.rs` (Axum HTTP + WebSocket full-duplex con token CSRF `X-Kiru-Token` y validación de `Host`/`Origin`).
- **Subcomandos de utilidad**: `audit`, `models`, `pull`, `plugins`, `setup-llama`, `run`, `ask`, `config`, `files`, `rag`, `version`.

## Reglas de Desarrollo

1. **Verificación obligatoria**: tras cualquier cambio en Rust, ejecutar `cargo test` (todos los tests deben pasar sin warnings).
2. **Protocolo único**: toda comunicación entre núcleo y UI pasa por `ClientAction` y `ServerEvent` en `src/core/protocol.rs`.
3. **Seguridad**:
   - No reintroducir `CorsLayer::permissive()`.
   - Mantener `X-Kiru-Token` en `/api/*` y `auth` en `/ws`.
   - Mantener `FileManager::resolve_in_output` para evitar *path traversal*.
   - El Sandbox en Linux usa `bubblewrap` (`bwrap`) + `rlimits` (`RLIMIT_CPU`, `RLIMIT_FSIZE`) + normalización previa; `sudo` nunca corre dentro de `bwrap`.
4. **Plugins Lua 5.4 (`src/plugins/mod.rs`)**: entorno aislado (`StdLib::TABLE | STRING | MATH | UTF8`, sin `os`, `io`, `package` ni `debug`), límite de 16 MB de RAM y 500 000 instrucciones por llamada.

## Uso del Modo Headless (`--headless`)

El modo `--headless` levanta el servidor API/WebSocket sin abrir ventana ni navegador, ideal para automatización, contenedores o clientes remotos:

```bash
# Headless con llama.cpp y modelo específico
kiru --headless --llama --model ~/kiru/models/qwen3.5-4b.gguf --port 5000

# Headless con Ollama y modo sandbox estricto sin red
kiru --headless --ollama --model qwen3:4b --sandbox --no-sandbox-net --port 5050

# Headless con ruta portable personalizada y sin plugins
KIRU_HOME=/opt/kiru kiru --headless --home /opt/kiru --no-plugins --ctx-size 16384
```

Todas las flags globales (`--model`, `--llama`, `--ollama`, `--sandbox`, `--no-sandbox`, `--port`, `--host`, `--ctx-size`, `--temp`, `--output-dir`, etc.) aplican directamente al iniciar `--headless`.
