<h1 align="center">Proyecto Kiru v3.0 — Portable AI Studio</h1>

<p align="center">
  <img src="assets/banner.jpeg" alt="Proyecto Kiru Banner" width="80%" style="border-radius: 15px;">
</p>

<p align="center">
  <a href="https://github.com/Kineyo/Proyecto-Kiru/actions/workflows/ci.yml"><img src="https://github.com/Kineyo/Proyecto-Kiru/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/Kineyo/Proyecto-Kiru/actions/workflows/release.yml"><img src="https://github.com/Kineyo/Proyecto-Kiru/actions/workflows/release.yml/badge.svg" alt="Release"></a>
  <img src="https://img.shields.io/badge/Rust-2021-orange?logo=rust&logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/GUI-Iced_(No_WebView)-00b4d8" alt="Iced GUI">
  <img src="https://img.shields.io/badge/TUI-Ratatui-9b5de5" alt="Ratatui TUI">
  <img src="https://img.shields.io/badge/Plugins-Lua_5.4-2C2D72?logo=lua&logoColor=white" alt="Lua 5.4">
  <img src="https://img.shields.io/badge/LLM-llama.cpp_%7C_Ollama-10b981" alt="llama.cpp & Ollama">
  <img src="https://img.shields.io/badge/Platform-Linux_%7C_Windows-334155?logo=linux&logoColor=white" alt="Linux & Windows">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue" alt="MIT License"></a>
</p>

<p align="center">
  Asistente de Inteligencia Artificial 100% portable en un solo ejecutable <b>Rust</b> con tres modos (<b>GUI nativa con Iced</b>, <b>TUI con Ratatui</b> y <b>Headless API/WebSocket</b>), inferencia local con <b>llama.cpp (<code>llama-server</code>)</b> u <b>Ollama</b>, plugins y políticas en <b>Lua 5.4</b> embebido, y <b>Sandbox aislado</b> (<code>bubblewrap</code> + <code>rlimits</code> en Linux, modo básico en Windows).
</p>

---

## Características de la v3.0

- **Un solo núcleo en Rust**: se unificaron y retiraron los backends legados (C++20, Node.js `quick_backend.mjs` y el servidor anterior) en un único binario portable con los assets web embebidos (`rust-embed`).
- **Tres interfaces sobre el mismo protocolo (`src/core/protocol.rs`)**:
  - **GUI nativa (`--gui`, por defecto)**: ventana **Iced** ligera sin WebView.
  - **CLI TUI (`--cli`)**: interfaz de terminal **Ratatui + Crossterm** (arquitectura Elm) con logo ASCII de nodos interconectados y comandos con `/`.
  - **Headless / Web (`--headless` / `serve`)**: servidor HTTP + WebSocket full-duplex con token CSRF `X-Kiru-Token`.
- **Doble backend LLM (`--llama` por defecto / `--ollama`)**:
  - `llama.cpp` (`llama-server`): cliente OpenAI SSE (`/v1/chat/completions`) con parser seguro sobre bytes (sin corrupción UTF-8 en streaming), gestión automática del proceso y descarga directa de modelos **GGUF** de [HauhauCS](https://huggingface.co/HauhauCS) hacia `~/kiru/models/` con reanudación HTTP `Range`.
  - `Ollama`: conexión directa a `/api/chat` y `/api/tags` mediante `--ollama --model <tag>`.
- **Plugins y políticas en Lua 5.4 embebido** (`mlua` vendored): entorno seguro sin `os`, `io`, `package` ni `debug`, con límite de memoria (16 MB) e instrucciones (500 000 por llamada).
- **Sandbox endurecido**: aislamiento real con `bubblewrap` (`bwrap`) + `rlimits` (`RLIMIT_CPU`, `RLIMIT_FSIZE`) + eliminación por grupo de procesos en Linux, normalización anti-evasión antes del firewall, salida acotada (`max_output_bytes`), soporte `--no-sandbox` / `--no-sandbox-net` y confirmación explícita para `sudo` (contraseña nunca guardada).
- **Seguridad local en modo servidor**: token CSRF aleatorio por arranque (`X-Kiru-Token` y `auth` en WS), validación de `Host` contra DNS rebinding, verificación de `Origin` en WebSocket, sin CORS permisivo, anti *path traversal* y sanitización de `marked` v15 contra XSS.

---

## Rutas portables

Kiru resuelve su carpeta de datos en este orden:

1. Flag `--home <DIR>` o variable de entorno `KIRU_HOME`
2. `<directorio_del_ejecutable>/kiru-data/` (si existe — modo USB portable)
3. `~/kiru/` (`HOME` en Linux/macOS, `USERPROFILE` en Windows)

Subdirectorios creados automáticamente: `models/`, `bin/`, `output/`, `sandbox/`, `rag/`, `plugins/`, `logs/` y `config.json`.

---

## Compilación portable

### Linux (`x86_64`)

```bash
chmod +x scripts/build-portable.sh
./scripts/build-portable.sh
# Resultado: dist/kiru
```

### Windows (`x86_64`)

```powershell
.\scripts\build-portable.ps1
# Resultado: dist\kiru.exe
```

---

## Uso rápido

```bash
# Modo GUI nativo (Iced, por defecto)
./dist/kiru
./dist/kiru --gui

# Modo CLI interactivo (TUI Ratatui con comandos /)
./dist/kiru --cli

# Modo Headless (API + WebSocket sin abrir ventana ni navegador)
./dist/kiru --headless --port 5000

# Utilidades
./dist/kiru setup-llama         # Descarga llama-server a ~/kiru/bin/
./dist/kiru models              # Lista GGUF instalados y catálogo HauhauCS
./dist/kiru pull qwen3.5-4b     # Descarga (y reanuda) un GGUF en ~/kiru/models/
./dist/kiru plugins             # Lista plugins Lua y estado de policy.lua
./dist/kiru audit --json        # Auditoría local de privilegios, kernel y red
```

### Comandos dentro del modo TUI (`--cli`)

`/help`, `/model [idx|ruta]`, `/pull <id>`, `/server [status|stop]`, `/sandbox <cmd>`, `/thermal [objetivo]`, `/sudo <on|off>`, `/config [clave valor]`, `/mode <code|docs|general|sandbox>`, `/audit`, `/plugins`, `/clear`, `/exit`.

### Arquitectura de Calor (Triaje + Verificación)

1. **Etapa 1 — Scout (`gemma-3-270m-it` u otro `.gguf` 270M abliterado/fine-tuneado)**: realiza un triaje rápido del objetivo/auditoría local, asigna el nivel `HEAT: COLD | WARM | HOT | CRITICAL` y genera un reporte estructurado.
2. **Etapa 2 — Analista (modelo `4B`/`7B`/`9B`)**: revisa el reporte del Scout y genera un script de comprobación seguro (solo lectura / diagnóstico), validado por el Firewall y `policy.lua`.
3. **Etapa 3 — Confirmación humana + Sandbox (`bwrap`)**: revisas el script y confirmas antes de ejecutarlo aislado en el Sandbox.

```bash
kiru --scout-model ~/kiru/models/gemma-3-270m-it-Q8_0.gguf \
     --analyst-model ~/kiru/models/Qwen3.5-4B-Uncensored-Q4_K_M.gguf \
     thermal "Revisar configuración y binarios SUID"
```

---

## Plugins y políticas en Lua 5.4

Copia los ejemplos de `examples/plugins/`:

- `examples/plugins/policy.example.lua` → `~/kiru/policy.lua` (reglas personalizadas de bloqueo en el Sandbox).
- `examples/plugins/quick_notes.lua` → `~/kiru/plugins/quick_notes.lua` (hooks `on_user_message`, `on_assistant_response` y comando rápido `run(args)`).

---

## Modelo de seguridad del Sandbox

- En **Linux con `bwrap`**, los comandos sin `sudo` se ejecutan con `/usr` y `/etc` en solo lectura, `/work` vinculado únicamente a `~/kiru/sandbox/`, `/tmp` privado, namespaces de PID/IPC/UTS y sin visibilidad del `HOME` real del usuario. Si `bwrap` no está disponible o los *user namespaces* están restringidos, degrada limpiamente a modo **básico**.
- Los comandos con **`sudo`** se ejecutan **fuera** de `bwrap`, solo cuando **Sudo Controlado** está activo y con confirmación por comando. La contraseña se envía por `stdin` y se descarta.
- En **Windows**, el Sandbox opera en modo **básico** con reglas anti-destructivas, timeout y límite de salida.
- `--no-sandbox` desactiva explícitamente la ejecución de comandos.

---

## Referencia Completa de Comandos y Flags (55+)

### 1. Modos y Backends

| Flag / Comando | Descripción |
| :--- | :--- |
| `--gui` / `gui` | Inicia la interfaz gráfica nativa con **Iced** (por defecto, sin WebView). |
| `--cli` / `cli` | Inicia la consola interactiva **TUI** (Ratatui) con logo de nodos y comandos `/`. |
| `--headless` / `headless` | Inicia el servidor HTTP/WebSocket sin abrir ventana ni navegador. |
| `serve` | Inicia el servidor web/API (respeta `--no-browser`). |
| `--llama` | Usa **llama.cpp (`llama-server`)** como backend (por defecto). |
| `--ollama` | Usa **Ollama** como backend (`/api/chat`). |
| `--model <RUTA\|NOMBRE>` | Define el modelo activo (ruta `.gguf` en `llama.cpp` o tag en `ollama`). |
| `--scout-model <RUTA\|NOMBRE>` | Modelo ligero Etapa 1 en Arquitectura de Calor (ej. `gemma-3-270m-it`). |
| `--analyst-model <RUTA\|NOMBRE>` | Modelo Analista Etapa 2 en Arquitectura de Calor (`4B`/`7B`/`9B`). |
| `--ollama-url <URL>` | URL del servidor Ollama (por defecto `http://127.0.0.1:11434`). |
| `--llama-url <URL>` | URL externa de `llama-server` (desactiva la gestión automática). |
| `--llama-bin <RUTA>` | Ruta personalizada al binario `llama-server`. |
| `--llama-port <PUERTO>` | Puerto interno para `llama-server` (por defecto `8089`). |

### 2. Servidor Headless y Red

| Flag | Descripción |
| :--- | :--- |
| `--port <PUERTO>` | Puerto HTTP para `--headless` / `serve` (por defecto `5000`). |
| `--host <HOST>` | Dirección de escucha (por defecto `127.0.0.1`). |
| `--i-know-what-im-doing` | Permite enlazar `--host` fuera de loopback. |
| `--no-browser` | Evita abrir el navegador automáticamente en `serve`. |

### 3. Sandbox y Seguridad

| Flag | Descripción |
| :--- | :--- |
| `--sandbox` | Activa el Sandbox y fuerza el modo `sandbox` al iniciar. |
| `--no-sandbox` | Desactiva la ejecución de comandos en Sandbox. |
| `--sandbox-dir <DIR>` | Directorio de trabajo del Sandbox (por defecto `~/kiru/sandbox`). |
| `--sandbox-net` | Habilita red dentro del Sandbox (por defecto activo). |
| `--no-sandbox-net` | Bloquea la red dentro del Sandbox (`--unshare-net` en `bwrap`). |
| `--sandbox-timeout <SECS>` | Timeout en segundos para comandos del Sandbox (por defecto `30`). |
| `--allow-sudo` | Habilita Sudo Controlado al iniciar. |
| `--max-output-bytes <BYTES>` | Límite de salida por stream en Sandbox (por defecto `1048576`). |

### 4. Parámetros del Modelo (Inferencia)

| Flag | Descripción |
| :--- | :--- |
| `--mode <MODO>` | Modo inicial: `code`, `docs`, `general` o `sandbox`. |
| `--ctx-size <TOKENS>` | Tamaño de contexto (`num_ctx` / `-c`, por defecto `8192`). |
| `--gpu-layers <VAL>` | Capas en GPU (`-ngl`: `auto`, `all` o entero). |
| `--threads <N>` | Número de hilos de CPU para `llama-server` (`-t`). |
| `--temp <FLOAT>` | Temperatura de muestreo (`0.0` - `2.0`). |
| `--top-p <FLOAT>` | Top-P de muestreo (`0.0` - `1.0`). |
| `--top-k <INT>` | Top-K de muestreo. |
| `--repeat-penalty <FLOAT>` | Penalización por repetición. |
| `--max-history <N>` | Máximo de turnos guardados en el historial de sesión. |

### 5. Rutas, Plugins, RAG y Salida

| Flag | Descripción |
| :--- | :--- |
| `--home <DIR>` | Sobrescribe `KIRU_HOME` para usar otra carpeta portable. |
| `--output-dir <DIR>` | Carpeta de salida para código extraído. |
| `--rag-dir <DIR>` | Carpeta de documentos `.md` para RAG. |
| `--plugins-dir <DIR>` | Carpeta de plugins Lua 5.4. |
| `--no-plugins` | Omite la carga de plugins Lua y `policy.lua` al iniciar. |
| `--no-rag` | Omite la indexación RAG al iniciar. |
| `-v`, `--verbose` | Salida detallada en consola. |
| `-q`, `--quiet` | Salida mínima en consola. |
| `--json` | Formato JSON en subcomandos compatibles (`audit`, `models`, `plugins`, `run`, `files`, `rag`, `version`). |

### 6. Subcomandos CLI

| Subcomando | Descripción |
| :--- | :--- |
| `audit` | Ejecuta auditoría local de privilegios, SUID, kernel y red (soporta `--json`). |
| `models` | Lista modelos `.gguf` instalados y el catálogo HauhauCS (soporta `--json`). |
| `pull <ID>` | Descarga (con reanudación) un modelo HauhauCS a `~/kiru/models/`. |
| `plugins` | Lista plugins Lua cargados y estado de `policy.lua` (soporta `--json`). |
| `setup-llama` | Descarga e instala `llama-server` en `~/kiru/bin/`. |
| `run <CMD>` | Ejecuta un comando único en el Sandbox y sale (soporta `--json`). |
| `ask <PROMPT>` | Envía una consulta única al modelo activo en streaming y sale. |
| `thermal [OBJETIVO]` | Ejecuta la Arquitectura de Calor (`Scout 270M → Analista 4B/7B+ → confirmación Sandbox`). |
| `config` | Imprime la configuración resuelta actual en JSON. |
| `files` | Lista los archivos generados en `output/` (soporta `--json`). |
| `rag` | Muestra estadísticas de la base de conocimiento RAG (soporta `--json`). |
| `version` | Muestra la versión, sistema operativo y arquitectura (soporta `--json`). |
| `help` | Muestra la ayuda completa de flags y subcomandos. |

### Ejemplos de Uso en Modo Headless

```bash
# 1. Headless con llama.cpp, modelo GGUF y puerto personalizado
kiru --headless --llama --model ~/kiru/models/qwen3.5-4b.gguf --port 5000

# 2. Headless con Ollama, modo sandbox sin red y timeout de 15s
kiru --headless --ollama --model qwen3:4b --sandbox --no-sandbox-net --sandbox-timeout 15

# 3. Headless con directorio portable personalizado y contexto de 16K
kiru --headless --home /mnt/usb/kiru-data --ctx-size 16384 --gpu-layers all

# 4. Ejecución directa de comandos sin levantar servidor
kiru --no-sandbox-net run "uname -a"
kiru --ollama --model qwen3:4b ask "Resume este proyecto en 3 líneas"
```

---

## Licencia

Distribuido bajo la [Licencia MIT](LICENSE).
