/**
 * Kiru AI v3.0 — Controller unificado (Rust + Lua 5.4 + llama.cpp)
 * Protocolo único WebSocket (core/protocol.rs) + token CSRF + marked v15 seguro.
 */

document.addEventListener('DOMContentLoaded', () => {
    const tokenMeta = document.querySelector('meta[name="kiru-token"]');
    const KIRU_TOKEN = tokenMeta ? tokenMeta.content : '';

    function apiFetch(url, options = {}) {
        const headers = new Headers(options.headers || {});
        if (KIRU_TOKEN) headers.set('X-Kiru-Token', KIRU_TOKEN);
        if (options.body && !headers.has('Content-Type')) {
            headers.set('Content-Type', 'application/json');
        }
        return fetch(url, { ...options, headers });
    }

    const state = {
        currentView: 'chat',
        currentMode: 'code',
        activeModel: null,
        models: [],
        catalog: [],
        plugins: [],
        isolation: 'basic',
        isGenerating: false,
        rawTokens: '',
        renderScheduled: false,
        currentMsgEl: null,
        currentBubbleEl: null,
        cmdHistory: [],
        cmdHistoryIdx: -1,
        ws: null,
        wsAuthed: false,
        reconnectDelay: 1000,
        autoExecSandbox: false,
        allowSudo: false,
        activePullId: null,
        pendingConfirmCmd: null,
        pendingConfirmRequiresSudo: false,
    };

    // ===== DOM =====
    const navTabs = document.querySelectorAll('.nav-tab');
    const views = document.querySelectorAll('.workspace-view');
    const viewTitle = document.getElementById('view-title');
    const viewModeBadge = document.getElementById('view-mode-badge');
    const statusDot = document.getElementById('status-dot');
    const statusText = document.getElementById('status-text');
    const llmStatePill = document.getElementById('llm-state-pill');
    const isolationPill = document.getElementById('isolation-pill');
    const embeddedIsolationPill = document.getElementById('embedded-isolation-pill');
    const modelSelect = document.getElementById('model-select');
    const modelNameDisplay = document.getElementById('model-name-display');
    const modelsBadgeCount = document.getElementById('models-badge-count');
    const openModelsHubBtn = document.getElementById('open-models-hub-btn');
    const quickOpenModelsLink = document.getElementById('quick-open-models-link');
    const modePills = document.querySelectorAll('.mode-pill');
    const newChatBtn = document.getElementById('new-chat-btn');
    const clearChatTopBtn = document.getElementById('clear-chat-top-btn');

    const autoExecToggle = document.getElementById('auto-exec-toggle');
    const sudoControlToggle = document.getElementById('sudo-control-toggle');
    const sudoActiveBanner = document.getElementById('sudo-active-banner');
    const disableSudoBannerBtn = document.getElementById('disable-sudo-banner-btn');
    const sudoModal = document.getElementById('sudo-modal');
    const sudoModalCloseBtn = document.getElementById('sudo-modal-close-btn');
    const sudoCancelBtn = document.getElementById('sudo-cancel-btn');
    const sudoConfirmBtn = document.getElementById('sudo-confirm-btn');

    const cmdConfirmModal = document.getElementById('cmd-confirm-modal');
    const cmdConfirmText = document.getElementById('cmd-confirm-text');
    const cmdConfirmSudoGroup = document.getElementById('cmd-confirm-sudo-group');
    const cmdConfirmPassword = document.getElementById('cmd-confirm-password');
    const cmdConfirmCloseBtn = document.getElementById('cmd-confirm-close-btn');
    const cmdConfirmCancelBtn = document.getElementById('cmd-confirm-cancel-btn');
    const cmdConfirmOkBtn = document.getElementById('cmd-confirm-ok-btn');

    const embeddedDrawer = document.getElementById('embedded-console-drawer');
    const toggleEmbeddedConsoleBtn = document.getElementById('toggle-embedded-console-btn');
    const embeddedCloseBtn = document.getElementById('embedded-close-btn');
    const embeddedClearBtn = document.getElementById('embedded-clear-btn');
    const embeddedPlanBody = document.getElementById('embedded-plan-body');
    const embeddedTerminalOutput = document.getElementById('embedded-terminal-output');
    const embeddedCmdInput = document.getElementById('embedded-cmd-input');
    const embeddedRunBtn = document.getElementById('embedded-run-btn');
    const embeddedSudoPill = document.getElementById('embedded-sudo-pill');
    const sandboxSudoIndicator = document.getElementById('sandbox-sudo-indicator');

    const refreshModelsBtn = document.getElementById('refresh-models-btn');
    const hauhauModelSelect = document.getElementById('hauhau-model-select');
    const specRecBadge = document.getElementById('spec-rec-badge');
    const specModelName = document.getElementById('spec-model-name');
    const specOllamaTag = document.getElementById('spec-ollama-tag');
    const specHfLink = document.getElementById('spec-hf-link');
    const specModelDesc = document.getElementById('spec-model-desc');
    const specSsd = document.getElementById('spec-ssd');
    const specRam = document.getElementById('spec-ram');
    const specVram = document.getElementById('spec-vram');
    const specCpu = document.getElementById('spec-cpu');
    const specHardware = document.getElementById('spec-hardware');
    const installHauhauBtn = document.getElementById('install-hauhau-btn');
    const cancelPullBtn = document.getElementById('cancel-pull-btn');
    const copyCliCmdBtn = document.getElementById('copy-cli-cmd-btn');
    const pullProgressContainer = document.getElementById('pull-progress-container');
    const pullStatusText = document.getElementById('pull-status-text');
    const pullPercentText = document.getElementById('pull-percent-text');
    const pullProgressBarFill = document.getElementById('pull-progress-bar-fill');
    const installedCountPill = document.getElementById('installed-count-pill');
    const installedModelsList = document.getElementById('installed-models-list');
    const hauhauComparisonTbody = document.getElementById('hauhau-comparison-tbody');

    const messagesContainer = document.getElementById('messages');
    const welcomeScreen = document.getElementById('welcome-screen');
    const messageInput = document.getElementById('message-input');
    const sendBtn = document.getElementById('send-btn');
    const stopBtn = document.getElementById('stop-btn');
    const charCount = document.getElementById('char-count');
    const promptChips = document.querySelectorAll('.prompt-chip');

    const runAuditBtn = document.getElementById('run-audit-btn');
    const metricEuidVal = document.getElementById('metric-euid-val');
    const metricEuidDesc = document.getElementById('metric-euid-desc');
    const metricSudoVal = document.getElementById('metric-sudo-val');
    const metricSudoDesc = document.getElementById('metric-sudo-desc');
    const metricSuidVal = document.getElementById('metric-suid-val');
    const metricKernelVal = document.getElementById('metric-kernel-val');
    const metricKernelDesc = document.getElementById('metric-kernel-desc');
    const suidTableBody = document.getElementById('suid-table-body');
    const suidSearch = document.getElementById('suid-search');
    const interfacesList = document.getElementById('interfaces-list');

    const artifactsTableBody = document.getElementById('artifacts-table-body');
    const refreshFilesBtn = document.getElementById('refresh-files-btn');
    const statTotalFiles = document.getElementById('stat-total-files');
    const statTotalSize = document.getElementById('stat-total-size');
    const statLangChips = document.getElementById('stat-lang-chips');
    const filesBadgeCount = document.getElementById('files-badge-count');

    const terminalScreen = document.getElementById('terminal-screen');
    const terminalCmdInput = document.getElementById('terminal-cmd-input');
    const terminalRunBtn = document.getElementById('terminal-run-btn');
    const clearTerminalBtn = document.getElementById('clear-terminal-btn');
    const terminalWorkingDir = document.getElementById('terminal-working-dir');
    const headerWorkspaceLabel = document.getElementById('header-workspace-label');
    const cmdChips = document.querySelectorAll('.cmd-chip');

    const kiruHomeLabel = document.getElementById('kiru-home-label');
    const settingOutputDir = document.getElementById('setting-output-dir');
    const settingSandboxDir = document.getElementById('setting-sandbox-dir');
    const settingRagDir = document.getElementById('setting-rag-dir');
    const settingLlamaBin = document.getElementById('setting-llama-bin');
    const settingLlamaUrl = document.getElementById('setting-llama-url');
    const settingLlamaPort = document.getElementById('setting-llama-port');
    const settingGpuLayers = document.getElementById('setting-gpu-layers');
    const settingCtxSize = document.getElementById('setting-ctx-size');
    const saveSettingBtns = document.querySelectorAll('.save-setting-btn');
    const testConnectionBtn = document.getElementById('test-connection-btn');
    const testConnectionStatus = document.getElementById('test-connection-status');
    const reloadPluginsBtn = document.getElementById('reload-plugins-btn');
    const pluginsListContainer = document.getElementById('plugins-list-container');

    const codeModal = document.getElementById('code-modal');
    const modalFilename = document.getElementById('modal-filename');
    const modalCodeBody = document.getElementById('modal-code-body');
    const modalCopyBtn = document.getElementById('modal-copy-btn');
    const modalCloseBtn = document.getElementById('modal-close-btn');

    const sidebar = document.getElementById('sidebar');
    const toggleSidebarBtn = document.getElementById('toggle-sidebar');
    const openSidebarBtn = document.getElementById('open-sidebar');

    // ===== Utilidades seguras =====
    function escapeHtml(str) {
        if (str === null || str === undefined) return '';
        return String(str)
            .replace(/&/g, '&amp;')
            .replace(/</g, '&lt;')
            .replace(/>/g, '&gt;')
            .replace(/"/g, '&quot;')
            .replace(/'/g, '&#039;');
    }

    function escapeAttr(str) {
        return escapeHtml(str);
    }

    function isSafeHref(href) {
        if (!href) return false;
        const lower = String(href).trim().toLowerCase();
        return (
            lower.startsWith('http://') ||
            lower.startsWith('https://') ||
            lower.startsWith('#') ||
            lower.startsWith('/')
        );
    }

    // ===== Marked v15 + Highlight.js seguro (sin XSS, API de token-object) =====
    const hasMarked = typeof marked !== 'undefined';
    const hasHljs = typeof hljs !== 'undefined';
    const highlightCache = new Map();

    if (hasMarked) {
        const renderer = {
            code(token) {
                const rawCode = typeof token === 'object' && token !== null ? (token.text || '') : String(token || '');
                const rawLang = typeof token === 'object' && token !== null ? (token.lang || 'text') : 'text';
                const lang = rawLang.trim().split(/\s+/)[0].toLowerCase() || 'text';
                const safeLang = lang.replace(/[^a-z0-9_+-]/g, '') || 'text';

                const cacheKey = `${safeLang}:${rawCode.length}:${rawCode.slice(0, 64)}`;
                let highlighted = highlightCache.get(cacheKey);
                if (!highlighted) {
                    try {
                        if (hasHljs && hljs.getLanguage(safeLang)) {
                            highlighted = hljs.highlight(rawCode, { language: safeLang }).value;
                        } else if (hasHljs) {
                            highlighted = hljs.highlightAuto(rawCode).value;
                        } else {
                            highlighted = escapeHtml(rawCode);
                        }
                    } catch (_) {
                        highlighted = escapeHtml(rawCode);
                    }
                    if (highlightCache.size > 200) highlightCache.clear();
                    highlightCache.set(cacheKey, highlighted);
                }

                let filename = '';
                const firstLine = rawCode.split('\n')[0] || '';
                const match = firstLine.trim().match(/(?:#|\/\/|--|\/\*|<!--)\s*filename:\s*([a-zA-Z0-9_\-./]+)/i);
                if (match) filename = match[1];

                const encodedCode = encodeURIComponent(rawCode);
                const isShell = ['bash', 'sh', 'zsh', 'shell', 'powershell', 'ps1'].includes(safeLang);

                return `<div class="code-block-wrapper">
                    <div class="code-block-header">
                        <div class="code-header-left">
                            <span class="code-lang-tag">${escapeHtml(safeLang)}</span>
                            ${filename ? `<span class="code-filename-tag"><i class="fas fa-file-code"></i> ${escapeHtml(filename)}</span>` : ''}
                        </div>
                        <div class="code-header-actions">
                            <button class="code-action-btn" data-action="copy-code" data-arg="${escapeAttr(encodedCode)}">
                                <i class="fas fa-copy"></i> Copiar
                            </button>
                            ${isShell ? `<button class="code-action-btn run-btn" data-action="run-code" data-arg="${escapeAttr(encodedCode)}">
                                <i class="fas fa-bolt"></i> Ejecutar en Sandbox
                            </button>` : ''}
                        </div>
                    </div>
                    <pre><code class="hljs language-${escapeAttr(safeLang)}">${highlighted}</code></pre>
                </div>`;
            },
            html(token) {
                const raw = typeof token === 'object' && token !== null ? (token.text || '') : String(token || '');
                return escapeHtml(raw);
            },
            link(token) {
                const href = typeof token === 'object' && token !== null ? (token.href || '') : '';
                const text = typeof token === 'object' && token !== null ? (token.text || '') : '';
                const title = typeof token === 'object' && token !== null && token.title ? ` title="${escapeAttr(token.title)}"` : '';
                if (!isSafeHref(href)) {
                    return escapeHtml(text);
                }
                return `<a href="${escapeAttr(href)}"${title} target="_blank" rel="noopener noreferrer">${escapeHtml(text)}</a>`;
            },
        };

        marked.use({
            breaks: true,
            gfm: true,
            renderer,
        });
    }

    // ===== Delegación global de eventos (sin onclick inline) =====
    document.addEventListener('click', (e) => {
        const btn = e.target.closest('[data-action]');
        if (!btn) return;
        const action = btn.dataset.action;
        const arg = btn.dataset.arg || '';

        switch (action) {
            case 'copy-code': {
                const code = decodeURIComponent(arg);
                navigator.clipboard.writeText(code).then(() => {
                    const orig = btn.innerHTML;
                    btn.innerHTML = '<i class="fas fa-check text-cyan"></i> Copiado!';
                    setTimeout(() => { btn.innerHTML = orig; }, 1600);
                    showToast('Código copiado al portapapeles', 'success');
                });
                break;
            }
            case 'run-code': {
                const code = decodeURIComponent(arg).trim();
                openCommandConfirm(code);
                break;
            }
            case 'run-proposed': {
                openCommandConfirm(decodeURIComponent(arg));
                break;
            }
            case 'activate-model': {
                const path = decodeURIComponent(arg);
                sendWs({ action: 'use_model', path });
                showToast('Solicitando cambio de modelo en llama-server...', 'info');
                break;
            }
            case 'install-model': {
                const id = arg;
                if (hauhauModelSelect) {
                    hauhauModelSelect.value = id;
                    updateSelectedHauhauCard(id);
                }
                startPull(id);
                break;
            }
            case 'preview-file': {
                previewFile(arg);
                break;
            }
            case 'delete-file': {
                deleteFile(arg);
                break;
            }
            case 'ask-binary': {
                const binPath = decodeURIComponent(arg);
                switchView('chat');
                messageInput.value = `Prepara un Plan de Ejecución para analizar el binario SUID '${binPath}' en el Sandbox.`;
                sendMessage();
                break;
            }
            case 'run-plugin': {
                const name = decodeURIComponent(arg);
                sendWs({ action: 'run_plugin', name, args: '' });
                break;
            }
        }
    });

    // ===== Navegación =====
    navTabs.forEach((tab) => tab.addEventListener('click', () => switchView(tab.dataset.view)));
    openModelsHubBtn?.addEventListener('click', () => switchView('models'));
    quickOpenModelsLink?.addEventListener('click', (e) => {
        e.preventDefault();
        switchView('models');
    });

    function switchView(viewName) {
        state.currentView = viewName;
        navTabs.forEach((t) => t.classList.toggle('active', t.dataset.view === viewName));
        views.forEach((v) => v.classList.toggle('active', v.id === `view-${viewName}`));

        const titles = {
            chat: 'Asistente AI',
            models: 'Modelos GGUF & HauhauCS',
            sandbox: 'Sandbox Terminal',
            pentest: 'Auditoría & Pentest',
            files: 'Archivos Generados',
            settings: 'Configuración',
        };
        viewTitle.textContent = titles[viewName] || 'Kiru Studio';

        if (viewName === 'files') loadFilesList();
        if (viewName === 'models') loadCatalogRest();
        if (viewName === 'pentest' && metricEuidVal.textContent === 'Verificando...') executeFullAudit();
        if (viewName === 'settings') {
            loadConfigData();
            loadPlugins();
        }
        if (window.innerWidth <= 900) sidebar.classList.remove('open');
    }

    toggleSidebarBtn?.addEventListener('click', () => sidebar.classList.toggle('collapsed'));
    openSidebarBtn?.addEventListener('click', () => sidebar.classList.add('open'));

    // ===== Consola Incrustada & Sudo =====
    toggleEmbeddedConsoleBtn?.addEventListener('click', () => {
        if (state.currentView !== 'chat') switchView('chat');
        embeddedDrawer?.classList.toggle('open');
    });
    embeddedCloseBtn?.addEventListener('click', () => embeddedDrawer?.classList.remove('open'));
    embeddedClearBtn?.addEventListener('click', () => {
        if (embeddedTerminalOutput) {
            embeddedTerminalOutput.innerHTML = '<div class="terminal-line system-msg">[Consola limpia]</div>';
        }
    });

    autoExecToggle?.addEventListener('change', () => {
        state.autoExecSandbox = autoExecToggle.checked;
        if (state.autoExecSandbox && state.isolation !== 'bwrap') {
            showToast('Auto-ejecución solo aplica cuando el aislamiento bwrap está activo.', 'info');
        } else {
            showToast(
                state.autoExecSandbox
                    ? 'Auto-ejecución segura activada (solo bwrap + safe)'
                    : 'Confirmación manual activada',
                'info'
            );
        }
    });

    sudoControlToggle?.addEventListener('change', () => {
        if (sudoControlToggle.checked) {
            sudoControlToggle.checked = false;
            sudoModal?.classList.add('open');
        } else {
            sendWs({ action: 'set_sudo', allow_sudo: false });
        }
    });
    sudoModalCloseBtn?.addEventListener('click', () => sudoModal?.classList.remove('open'));
    sudoCancelBtn?.addEventListener('click', () => sudoModal?.classList.remove('open'));
    sudoConfirmBtn?.addEventListener('click', () => {
        sudoModal?.classList.remove('open');
        sendWs({ action: 'set_sudo', allow_sudo: true });
    });
    disableSudoBannerBtn?.addEventListener('click', () => sendWs({ action: 'set_sudo', allow_sudo: false }));

    function applySudoState(enabled) {
        state.allowSudo = Boolean(enabled);
        if (sudoControlToggle) sudoControlToggle.checked = state.allowSudo;
        if (sudoActiveBanner) sudoActiveBanner.style.display = state.allowSudo ? 'flex' : 'none';
        if (embeddedSudoPill) {
            embeddedSudoPill.className = `policy-pill ${state.allowSudo ? 'sudo-on' : 'sudo-off'}`;
            embeddedSudoPill.innerHTML = state.allowSudo
                ? '<i class="fas fa-unlock"></i> Sudo: CONTROLADO'
                : '<i class="fas fa-lock"></i> Sudo: OFF';
        }
        if (sandboxSudoIndicator) {
            sandboxSudoIndicator.className = `policy-pill ${state.allowSudo ? 'sudo-on' : 'sudo-off'}`;
            sandboxSudoIndicator.textContent = state.allowSudo ? 'Sudo Controlado: ACTIVO' : 'Sudo: Desactivado';
        }
    }

    function applyIsolation(level) {
        state.isolation = level || 'basic';
        const label = state.isolation === 'bwrap' ? 'bwrap' : 'básico';
        if (isolationPill) isolationPill.textContent = `Aislamiento: ${label}`;
        if (embeddedIsolationPill) {
            embeddedIsolationPill.innerHTML = `<i class="fas fa-shield-halved"></i> ${escapeHtml(label)}`;
        }
    }

    // ===== Confirmación por comando (y contraseña sudo descartable) =====
    async function openCommandConfirm(command) {
        const clean = (command || '').trim();
        if (!clean) return;

        let requiresSudo = false;
        try {
            const resp = await apiFetch('/api/sandbox/validate', {
                method: 'POST',
                body: JSON.stringify({ command: clean, allow_sudo: state.allowSudo }),
            });
            if (resp.ok) {
                const verdict = await resp.json();
                requiresSudo = Boolean(verdict.requires_sudo);
                if (!verdict.allowed) {
                    appendEmbeddedTerminalLine(`🛡️ [BLOQUEADO] $ ${clean}`, 'error-msg');
                    appendEmbeddedTerminalLine(verdict.reason, 'error-msg');
                    showToast(verdict.reason, 'error');
                    return;
                }
            }
        } catch (_) {}

        state.pendingConfirmCmd = clean;
        state.pendingConfirmRequiresSudo = requiresSudo;
        if (cmdConfirmText) cmdConfirmText.textContent = clean;
        if (cmdConfirmSudoGroup) cmdConfirmSudoGroup.style.display = requiresSudo ? 'block' : 'none';
        if (cmdConfirmPassword) cmdConfirmPassword.value = '';
        cmdConfirmModal?.classList.add('open');
    }

    function closeCmdConfirm() {
        state.pendingConfirmCmd = null;
        state.pendingConfirmRequiresSudo = false;
        if (cmdConfirmPassword) cmdConfirmPassword.value = '';
        cmdConfirmModal?.classList.remove('open');
    }

    cmdConfirmCloseBtn?.addEventListener('click', closeCmdConfirm);
    cmdConfirmCancelBtn?.addEventListener('click', closeCmdConfirm);
    cmdConfirmOkBtn?.addEventListener('click', () => {
        const cmd = state.pendingConfirmCmd;
        const pass = state.pendingConfirmRequiresSudo && cmdConfirmPassword?.value
            ? cmdConfirmPassword.value
            : null;
        closeCmdConfirm();
        if (cmd) {
            embeddedDrawer?.classList.add('open');
            appendEmbeddedTerminalLine(`kiru@sandbox:~$ ${cmd}`, 'cmd-echo');
            sendWs({
                action: 'run_command',
                command: cmd,
                sudo_password: pass,
                confirmed: true,
            });
        }
    });

    // ===== WebSocket Full-Duplex con token + backoff exponencial =====
    function initConnection() {
        const protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
        const wsUrl = `${protocol}//${window.location.host}/ws`;

        try {
            const ws = new WebSocket(wsUrl);
            ws.onopen = () => {
                state.ws = ws;
                state.wsAuthed = false;
                state.reconnectDelay = 1000;
                ws.send(JSON.stringify({ action: 'auth', token: KIRU_TOKEN }));
            };

            ws.onmessage = (event) => {
                try {
                    const ev = JSON.parse(event.data);
                    handleServerEvent(ev);
                } catch (e) {
                    console.error('Error parseando evento WS:', e);
                }
            };

            ws.onclose = () => {
                state.ws = null;
                state.wsAuthed = false;
                updateOnlineStatus(false, 'Reconectando...');
                const delay = state.reconnectDelay;
                state.reconnectDelay = Math.min(delay * 2, 15000);
                setTimeout(initConnection, delay);
            };

            ws.onerror = () => {
                updateOnlineStatus(false, 'Error WS');
            };
        } catch (e) {
            console.error('Error iniciando WS:', e);
        }
    }

    function sendWs(payload) {
        if (!state.ws || state.ws.readyState !== WebSocket.OPEN || !state.wsAuthed) return false;
        state.ws.send(JSON.stringify(payload));
        return true;
    }

    function updateOnlineStatus(isOnline, msg = '') {
        if (isOnline) {
            statusDot.className = 'pulsing-dot online';
            statusText.textContent = 'En línea';
        } else {
            statusDot.className = 'pulsing-dot offline';
            statusText.textContent = msg || 'Desconectado';
        }
    }

    function applyLlmStatus(llm) {
        if (!llm) return;
        const labels = {
            ready: 'LLM: listo',
            loading: 'LLM: cargando...',
            stopped: 'LLM: detenido',
            error: 'LLM: error',
        };
        if (llmStatePill) llmStatePill.textContent = labels[llm.state] || `LLM: ${llm.state}`;
        if (modelNameDisplay) {
            if (llm.active_model) {
                modelNameDisplay.textContent = llm.active_model.split(/[\\/]/).pop();
            } else if (llm.external_url) {
                modelNameDisplay.textContent = llm.external_url;
            } else {
                modelNameDisplay.textContent = 'Sin modelo';
            }
        }
        statusDot.className = llm.state === 'ready' ? 'pulsing-dot online' : 'pulsing-dot offline';
        statusText.textContent = llm.message || (llm.state === 'ready' ? 'Listo' : 'Sin modelo');
    }

    function handleServerEvent(ev) {
        switch (ev.event) {
            case 'auth_ok':
                state.wsAuthed = true;
                updateOnlineStatus(true);
                loadCatalogRest();
                loadFilesList();
                break;

            case 'state':
                applyLlmStatus(ev.llm);
                applyIsolation(ev.isolation);
                applySudoState(ev.allow_sudo);
                setModeActive(ev.mode);
                state.models = ev.models || [];
                state.activeModel = ev.active_model || null;
                state.plugins = ev.plugins || [];
                if (ev.sandbox_dir) {
                    if (terminalWorkingDir) terminalWorkingDir.textContent = ev.sandbox_dir;
                    if (headerWorkspaceLabel) headerWorkspaceLabel.textContent = ev.sandbox_dir;
                }
                renderModelsDropdown();
                renderInstalledModels();
                renderPluginsList();
                break;

            case 'llm_status':
                applyLlmStatus(ev);
                loadCatalogRest();
                break;

            case 'thinking':
                if (state.currentBubbleEl) {
                    state.currentBubbleEl.innerHTML = `<span class="thinking-badge"><i class="fas fa-brain text-cyan"></i> ${escapeHtml(ev.content)}</span>`;
                    scrollToBottom();
                }
                break;

            case 'token':
                if (!state.currentBubbleEl) break;
                state.rawTokens += ev.content;
                scheduleMarkdownRender();
                break;

            case 'done':
                flushMarkdownRender();
                setGenerating(false);
                break;

            case 'error':
                setGenerating(false);
                if (state.currentBubbleEl) {
                    const div = document.createElement('div');
                    div.className = 'terminal-line error-msg';
                    div.textContent = ev.message;
                    state.currentBubbleEl.appendChild(div);
                }
                showToast(ev.message, 'error');
                break;

            case 'code_saved':
                if (ev.files && ev.files.length > 0) {
                    showToast(`💾 ${ev.files.length} archivo(s) guardado(s) en output/`, 'success');
                }
                break;

            case 'files_changed':
                loadFilesList();
                break;

            case 'command_proposed':
                handleCommandProposed(ev);
                break;

            case 'sandbox_result':
                renderSandboxResult(ev);
                break;

            case 'sudo_changed':
                applySudoState(ev.allow_sudo);
                break;

            case 'pull_progress':
                state.activePullId = ev.id;
                if (pullProgressContainer) pullProgressContainer.style.display = 'block';
                if (cancelPullBtn) cancelPullBtn.style.display = 'inline-flex';
                if (installHauhauBtn) installHauhauBtn.disabled = true;
                if (pullStatusText) pullStatusText.textContent = ev.status || `Descargando ${ev.file}...`;
                if (pullPercentText) pullPercentText.textContent = `${ev.percent || 0}%`;
                if (pullProgressBarFill) pullProgressBarFill.style.width = `${Math.max(2, ev.percent || 0)}%`;
                break;

            case 'pull_done':
                state.activePullId = null;
                if (installHauhauBtn) installHauhauBtn.disabled = false;
                if (cancelPullBtn) cancelPullBtn.style.display = 'none';
                if (ev.ok) {
                    if (pullPercentText) pullPercentText.textContent = '100%';
                    if (pullProgressBarFill) pullProgressBarFill.style.width = '100%';
                    if (pullStatusText) pullStatusText.textContent = `✅ Modelo ${ev.id} descargado y activándose...`;
                    showToast(`Modelo '${ev.id}' descargado correctamente`, 'success');
                    loadCatalogRest();
                } else {
                    if (pullStatusText) pullStatusText.textContent = `❌ ${ev.error || 'Error en descarga'}`;
                    showToast(ev.error || 'Error descargando modelo', 'error');
                }
                break;

            case 'plugin_output':
                showToast(`[${ev.name}] ${ev.output}`, ev.ok ? 'success' : 'error');
                break;

            case 'plugins_list':
                state.plugins = ev.plugins || [];
                renderPluginsList();
                break;
        }
    }

    // ===== Render throttled con requestAnimationFrame =====
    function scheduleMarkdownRender() {
        if (state.renderScheduled) return;
        state.renderScheduled = true;
        requestAnimationFrame(() => {
            state.renderScheduled = false;
            flushMarkdownRender();
        });
    }

    function flushMarkdownRender() {
        if (!state.currentBubbleEl || !state.rawTokens) return;
        state.currentBubbleEl.innerHTML = hasMarked
            ? marked.parse(state.rawTokens)
            : `<pre style="white-space:pre-wrap;">${escapeHtml(state.rawTokens)}</pre>`;
        scrollToBottom();
    }

    function setGenerating(active) {
        state.isGenerating = active;
        if (stopBtn) stopBtn.style.display = active ? 'inline-flex' : 'none';
        if (sendBtn) sendBtn.disabled = active || messageInput.value.trim().length === 0;
    }

    // ===== Propuestas y resultados del Sandbox =====
    function handleCommandProposed(ev) {
        const { command, verdict, plan } = ev;
        const canAutoRun =
            state.autoExecSandbox &&
            state.isolation === 'bwrap' &&
            verdict.allowed &&
            !verdict.requires_sudo &&
            verdict.risk_level === 'safe';

        if (embeddedPlanBody) {
            const badge = verdict.allowed
                ? (verdict.requires_sudo
                    ? '<span class="policy-pill sudo-on">⚠️ SUDO</span>'
                    : '<span class="policy-pill safe">✅ VALIDADO</span>')
                : '<span class="policy-pill sudo-on">🛡️ BLOQUEADO</span>';

            embeddedPlanBody.innerHTML = `
                <div style="display:flex; justify-content:space-between; align-items:center;">
                    <strong>Propuesta de Comando</strong>
                    ${badge}
                </div>
                ${plan ? `<div><span class="text-cyan">🎯 Fin:</span> ${escapeHtml(plan.objective)}</div>
                <div><span class="text-purple">🛠️ Herramientas:</span> <code>${escapeHtml(plan.tools)}</code></div>` : ''}
                <div><span class="text-green">⚡ Comando:</span> <code>${escapeHtml(command.split('\n')[0])}</code></div>
                ${!verdict.allowed
                    ? `<div class="text-red" style="margin-top:4px;">${escapeHtml(verdict.reason)}</div>`
                    : `<button class="glass-btn-sm text-cyan" style="margin-top:6px;" data-action="run-proposed" data-arg="${escapeAttr(encodeURIComponent(command))}">
                        <i class="fas fa-play"></i> Confirmar y Ejecutar
                    </button>`}
            `;
        }

        if (state.currentBubbleEl) {
            const card = document.createElement('div');
            card.className = `inline-sandbox-card ${verdict.allowed ? '' : 'blocked'}`;
            card.innerHTML = `
                <div class="inline-sandbox-header">
                    <span><i class="fas ${verdict.allowed ? 'fa-terminal' : 'fa-ban'}"></i> ${verdict.allowed ? 'Comando propuesto para Sandbox' : 'Bloqueado por Firewall'}</span>
                    <span>${escapeHtml(verdict.policy_source || 'builtin')}</span>
                </div>
                <div class="inline-sandbox-body">${escapeHtml(verdict.allowed ? command : verdict.reason)}</div>
                ${verdict.allowed && !canAutoRun ? `<div style="padding:8px 12px;">
                    <button class="glass-btn-sm text-cyan" data-action="run-proposed" data-arg="${escapeAttr(encodeURIComponent(command))}">
                        <i class="fas fa-play"></i> Confirmar y ejecutar en Sandbox
                    </button>
                </div>` : ''}
            `;
            state.currentBubbleEl.appendChild(card);
            scrollToBottom();
        }

        if (canAutoRun) {
            embeddedDrawer?.classList.add('open');
            appendEmbeddedTerminalLine(`kiru@sandbox:~$ ${command}`, 'cmd-echo');
            sendWs({ action: 'run_command', command, confirmed: true });
        }
    }

    function renderSandboxResult(res) {
        const target = state.currentView === 'sandbox' ? terminalScreen : embeddedTerminalOutput;
        const append = (txt, cls = '') => {
            if (!target) return;
            const line = document.createElement('div');
            line.className = `terminal-line ${cls}`;
            line.textContent = txt;
            target.appendChild(line);
            target.scrollTop = target.scrollHeight;
        };

        if (res.stdout) append(res.stdout);
        if (res.stderr) append(res.stderr, 'error-msg');
        append(
            `[Exit: ${res.exit_code ?? -1} · ${res.execution_time_ms ?? 0}ms · aislamiento: ${res.isolation}${res.truncated ? ' · truncado' : ''}]`,
            'system-msg'
        );
    }

    function appendEmbeddedTerminalLine(text, className = '') {
        if (!embeddedTerminalOutput) return;
        const line = document.createElement('div');
        line.className = `terminal-line ${className}`;
        line.textContent = text;
        embeddedTerminalOutput.appendChild(line);
        embeddedTerminalOutput.scrollTop = embeddedTerminalOutput.scrollHeight;
    }

    embeddedRunBtn?.addEventListener('click', () => {
        const cmd = embeddedCmdInput?.value.trim();
        if (cmd) {
            embeddedCmdInput.value = '';
            openCommandConfirm(cmd);
        }
    });
    embeddedCmdInput?.addEventListener('keydown', (e) => {
        if (e.key === 'Enter') {
            const cmd = embeddedCmdInput.value.trim();
            if (cmd) {
                embeddedCmdInput.value = '';
                openCommandConfirm(cmd);
            }
        }
    });

    // ===== Chat =====
    function sendMessage() {
        const text = messageInput.value.trim();
        if (!text || state.isGenerating) return;
        if (!state.wsAuthed) {
            showToast('WebSocket aún no conectado.', 'error');
            return;
        }
        if (welcomeScreen) welcomeScreen.style.display = 'none';

        appendUserMessage(text);
        messageInput.value = '';
        messageInput.style.height = 'auto';
        charCount.textContent = '0 chars';

        initAssistantMessage();
        setGenerating(true);
        sendWs({ action: 'send_message', message: text });
    }

    sendBtn?.addEventListener('click', sendMessage);
    stopBtn?.addEventListener('click', () => {
        sendWs({ action: 'stop_generation' });
        setGenerating(false);
    });

    messageInput?.addEventListener('keydown', (e) => {
        if (e.key === 'Enter' && !e.shiftKey) {
            e.preventDefault();
            sendMessage();
        }
    });
    messageInput?.addEventListener('input', () => {
        messageInput.style.height = 'auto';
        messageInput.style.height = Math.min(messageInput.scrollHeight, 200) + 'px';
        const len = messageInput.value.length;
        charCount.textContent = `${len} chars`;
        sendBtn.disabled = len === 0 || state.isGenerating;
    });
    promptChips.forEach((chip) => {
        chip.addEventListener('click', () => {
            messageInput.value = chip.dataset.prompt;
            messageInput.dispatchEvent(new Event('input'));
            messageInput.focus();
        });
    });

    function resetChatUI() {
        messagesContainer.innerHTML = '';
        if (welcomeScreen) {
            welcomeScreen.style.display = 'flex';
            messagesContainer.appendChild(welcomeScreen);
        }
        state.rawTokens = '';
        state.currentMsgEl = null;
        state.currentBubbleEl = null;
        setGenerating(false);
    }

    newChatBtn?.addEventListener('click', () => {
        sendWs({ action: 'clear_chat' });
        resetChatUI();
    });
    clearChatTopBtn?.addEventListener('click', () => {
        sendWs({ action: 'clear_chat' });
        resetChatUI();
    });

    function appendUserMessage(text) {
        const msgDiv = document.createElement('div');
        msgDiv.className = 'chat-msg user';
        msgDiv.innerHTML = `
            <div class="msg-avatar"><i class="fas fa-user"></i></div>
            <div class="msg-body">
                <div class="msg-bubble">${escapeHtml(text)}</div>
            </div>
        `;
        messagesContainer.appendChild(msgDiv);
        scrollToBottom();
    }

    function initAssistantMessage() {
        state.rawTokens = '';
        const msgDiv = document.createElement('div');
        msgDiv.className = 'chat-msg assistant';
        msgDiv.innerHTML = `
            <div class="msg-avatar"><img src="static/img/apariencia.jpeg" alt="Kiru" style="width:100%;height:100%;border-radius:50%;object-fit:cover;"></div>
            <div class="msg-body">
                <div class="msg-bubble"><span class="thinking-badge"><i class="fas fa-spinner fa-spin"></i> Pensando...</span></div>
            </div>
        `;
        messagesContainer.appendChild(msgDiv);
        state.currentMsgEl = msgDiv;
        state.currentBubbleEl = msgDiv.querySelector('.msg-bubble');
        scrollToBottom();
    }

    function scrollToBottom() {
        messagesContainer.scrollTop = messagesContainer.scrollHeight;
    }

    // ===== Modos y Modelos =====
    modePills.forEach((pill) => {
        pill.addEventListener('click', () => {
            const mode = pill.dataset.mode;
            setModeActive(mode);
            sendWs({ action: 'set_mode', mode });
        });
    });

    function setModeActive(mode) {
        state.currentMode = mode;
        modePills.forEach((p) => p.classList.toggle('active', p.dataset.mode === mode));
        if (viewModeBadge) viewModeBadge.textContent = `MODO ${String(mode).toUpperCase()}`;
    }

    function renderModelsDropdown() {
        if (!modelSelect) return;
        modelSelect.innerHTML = '';
        if (state.models.length === 0) {
            const opt = document.createElement('option');
            opt.value = '';
            opt.textContent = 'Sin modelos GGUF (Descarga en HauhauCS)';
            modelSelect.appendChild(opt);
            return;
        }
        state.models.forEach((m) => {
            const opt = document.createElement('option');
            opt.value = m.path;
            opt.textContent = m.name;
            if (state.activeModel === m.path) opt.selected = true;
            modelSelect.appendChild(opt);
        });
    }

    modelSelect?.addEventListener('change', () => {
        if (modelSelect.value) {
            sendWs({ action: 'use_model', path: modelSelect.value });
        }
    });

    async function loadCatalogRest() {
        try {
            const resp = await apiFetch('/api/catalog');
            if (!resp.ok) return;
            const data = await resp.json();
            state.catalog = data.catalog || [];
            state.models = data.installed || [];
            renderHauhauCatalog();
            renderInstalledModels();
            renderModelsDropdown();
        } catch (_) {}
    }

    function renderHauhauCatalog() {
        if (!hauhauModelSelect) return;
        const recommended = state.catalog.filter((m) => m.recommended);
        const others = state.catalog.filter((m) => !m.recommended);

        hauhauModelSelect.innerHTML = '';
        const appendGroup = (label, list) => {
            if (!list.length) return;
            const grp = document.createElement('optgroup');
            grp.label = label;
            list.forEach((m) => {
                const opt = document.createElement('option');
                opt.value = m.id;
                opt.textContent = `${m.recommended ? '⭐ ' : ''}${m.name} [${m.ssd_size} | ${m.ram_req}]`;
                grp.appendChild(opt);
            });
            hauhauModelSelect.appendChild(grp);
        };

        appendGroup('⭐ RECOMENDADOS (HauhauCS)', recommended);
        appendGroup('📦 OTROS MODELOS HAUHAUCS', others);

        if (state.catalog.length > 0) {
            hauhauModelSelect.value = state.catalog[0].id;
            updateSelectedHauhauCard(state.catalog[0].id);
        }

        if (hauhauComparisonTbody) {
            const sorted = [...recommended, ...others];
            hauhauComparisonTbody.innerHTML = sorted.map((m) => `
                <tr>
                    <td>
                        ${m.recommended ? '<span class="rec-badge" style="margin-right:6px;">⭐ TOP</span>' : ''}
                        <strong>${escapeHtml(m.name)}</strong>
                        <div style="font-size:11px; color:var(--text-dim); font-family:var(--font-mono);">${escapeHtml(m.repo)}</div>
                    </td>
                    <td><span class="lang-pill">${escapeHtml(m.parameters)}</span></td>
                    <td><strong class="text-cyan">${escapeHtml(m.ssd_size)}</strong></td>
                    <td>${escapeHtml(m.ram_req)}</td>
                    <td>${escapeHtml(m.vram_req)}</td>
                    <td>${escapeHtml(m.cpu_req)}</td>
                    <td style="font-size:12px; color:var(--text-muted); max-width:240px;">${escapeHtml(m.target_hardware)}</td>
                    <td>
                        <button class="glass-btn-sm text-cyan" data-action="install-model" data-arg="${escapeAttr(m.id)}">
                            <i class="fas fa-download"></i> Descargar
                        </button>
                    </td>
                </tr>
            `).join('');
        }
    }

    function updateSelectedHauhauCard(id) {
        const spec = state.catalog.find((m) => m.id === id) || state.catalog[0];
        if (!spec) return;
        if (specRecBadge) specRecBadge.style.display = spec.recommended ? 'inline-block' : 'none';
        if (specModelName) specModelName.textContent = spec.name;
        if (specOllamaTag) specOllamaTag.textContent = `${spec.repo} (${spec.quant})`;
        if (specHfLink) specHfLink.href = isSafeHref(spec.hf_url) ? spec.hf_url : 'https://huggingface.co/HauhauCS';
        if (specModelDesc) specModelDesc.textContent = spec.description;
        if (specSsd) specSsd.textContent = spec.ssd_size;
        if (specRam) specRam.textContent = spec.ram_req;
        if (specVram) specVram.textContent = spec.vram_req;
        if (specCpu) specCpu.textContent = spec.cpu_req;
        if (specHardware) specHardware.textContent = spec.target_hardware;
    }

    function renderInstalledModels() {
        if (!installedModelsList) return;
        const count = state.models.length;
        if (modelsBadgeCount) modelsBadgeCount.textContent = String(count);
        if (installedCountPill) installedCountPill.textContent = `${count} detectado(s)`;

        if (count === 0) {
            installedModelsList.innerHTML = `<div class="text-center text-muted" style="padding:20px;">
                No hay archivos <code>.gguf</code> en <code>~/kiru/models/</code>. Descarga uno desde la izquierda.
            </div>`;
            return;
        }

        installedModelsList.innerHTML = state.models.map((m) => {
            const active = state.activeModel === m.path;
            return `<div class="installed-model-card ${active ? 'active-model' : ''}">
                <div class="installed-model-info">
                    <strong>${escapeHtml(m.name)}</strong>
                    <div class="installed-model-meta">
                        <span class="lang-pill"><i class="fas fa-hard-drive text-cyan"></i> ${escapeHtml(m.size_human)}</span>
                        ${m.has_mmproj ? '<span class="lang-pill">mmproj</span>' : ''}
                    </div>
                </div>
                <div>
                    ${active
                        ? '<span class="iface-badge up"><i class="fas fa-bolt"></i> EN USO</span>'
                        : `<button class="glass-btn-sm text-cyan" data-action="activate-model" data-arg="${escapeAttr(encodeURIComponent(m.path))}"><i class="fas fa-plug"></i> Activar</button>`}
                </div>
            </div>`;
        }).join('');
    }

    function startPull(id) {
        if (!id) return;
        sendWs({ action: 'pull_model', id });
        showToast(`Iniciando descarga de ${id}...`, 'info');
    }

    hauhauModelSelect?.addEventListener('change', () => updateSelectedHauhauCard(hauhauModelSelect.value));
    installHauhauBtn?.addEventListener('click', () => startPull(hauhauModelSelect?.value));
    cancelPullBtn?.addEventListener('click', () => {
        if (state.activePullId) sendWs({ action: 'cancel_pull', id: state.activePullId });
    });
    copyCliCmdBtn?.addEventListener('click', () => {
        const id = hauhauModelSelect?.value || '';
        const cmd = `kiru pull ${id}`;
        navigator.clipboard.writeText(cmd).then(() => showToast(`Copiado: ${cmd}`, 'success'));
    });
    refreshModelsBtn?.addEventListener('click', loadCatalogRest);

    // ===== Auditoría =====
    runAuditBtn?.addEventListener('click', executeFullAudit);

    async function executeFullAudit() {
        runAuditBtn.disabled = true;
        try {
            const resp = await apiFetch('/api/audit');
            if (!resp.ok) throw new Error('Error consultando /api/audit');
            const data = await resp.json();

            const priv = data.privileges;
            metricEuidVal.textContent = priv.is_root ? 'ROOT / ADMIN' : `Estándar (EUID: ${priv.euid})`;
            metricEuidVal.style.color = priv.is_root ? 'var(--accent-red)' : 'var(--accent-green)';
            metricEuidDesc.textContent = priv.sudo_status;

            metricSudoVal.textContent = priv.sudo_possible ? 'ELEVADO' : 'CONTROLADO';
            metricSudoDesc.textContent = priv.sudo_status;

            metricSuidVal.textContent = String(priv.suid_binaries_count);
            renderSuidTable(priv.suid_samples || []);

            const kern = data.kernel;
            metricKernelVal.textContent = kern.release;
            metricKernelDesc.textContent = kern.warning || `Arquitectura ${kern.arch}`;

            renderInterfaces(data.network_interfaces || []);
            showToast('Auditoría completada', 'success');
        } catch (e) {
            showToast(`Error en auditoría: ${e.message}`, 'error');
        } finally {
            runAuditBtn.disabled = false;
        }
    }

    function renderSuidTable(samples) {
        if (!samples.length) {
            suidTableBody.innerHTML = '<tr><td colspan="4" class="text-center text-muted">Sin binarios SUID reportados</td></tr>';
            return;
        }
        const lolbas = ['bash', 'sh', 'find', 'awk', 'less', 'more', 'vi', 'vim', 'nano', 'python', 'perl', 'ruby', 'nmap', 'env', 'pkexec'];
        suidTableBody.innerHTML = samples.map((p) => {
            const name = p.split('/').pop().toLowerCase();
            const risky = lolbas.includes(name);
            return `<tr>
                <td><code>${escapeHtml(p)}</code></td>
                <td><span class="iface-badge down">rwsr-xr-x</span></td>
                <td>${risky ? '<span class="iface-badge down">ALTO (LOLBAS)</span>' : '<span class="iface-badge up">Normal</span>'}</td>
                <td><button class="glass-btn-sm" data-action="ask-binary" data-arg="${escapeAttr(encodeURIComponent(p))}"><i class="fas fa-sparkles"></i> Analizar</button></td>
            </tr>`;
        }).join('');
    }

    suidSearch?.addEventListener('input', (e) => {
        const filter = e.target.value.toLowerCase();
        suidTableBody.querySelectorAll('tr').forEach((row) => {
            row.style.display = row.textContent.toLowerCase().includes(filter) ? '' : 'none';
        });
    });

    function renderInterfaces(ifaces) {
        if (!ifaces.length) {
            interfacesList.innerHTML = '<p class="text-muted">No hay interfaces</p>';
            return;
        }
        interfacesList.innerHTML = ifaces.map((i) => `
            <div class="iface-card">
                <div>
                    <strong>${escapeHtml(i.name)}</strong>
                    <div style="font-size:11px; color:var(--text-dim);">${escapeHtml(i.mac || 'Sin MAC')}</div>
                </div>
                <span class="iface-badge ${i.is_up ? 'up' : 'down'}">${i.is_up ? 'UP' : 'DOWN'}</span>
            </div>
        `).join('');
    }

    // ===== Archivos (una sola llamada /api/files) =====
    refreshFilesBtn?.addEventListener('click', loadFilesList);

    async function loadFilesList() {
        try {
            const resp = await apiFetch('/api/files');
            if (!resp.ok) return;
            const data = await resp.json();
            const files = data.files || [];
            const stats = data.stats || {};

            if (statTotalFiles) statTotalFiles.textContent = String(stats.total_files || 0);
            if (statTotalSize) statTotalSize.textContent = stats.total_size_human || '0 B';
            if (filesBadgeCount) filesBadgeCount.textContent = String(stats.total_files || 0);

            if (statLangChips) {
                statLangChips.innerHTML = Object.entries(stats.languages || {})
                    .map(([lang, count]) => `<span class="lang-pill">${escapeHtml(lang)}: ${escapeHtml(count)}</span>`)
                    .join('') || '<span class="lang-pill">Sin datos</span>';
            }

            if (!files.length) {
                artifactsTableBody.innerHTML = '<tr><td colspan="5" class="text-center text-muted">No hay archivos generados aún</td></tr>';
                return;
            }

            artifactsTableBody.innerHTML = files.map((f) => {
                const enc = encodeURIComponent(f.name);
                return `<tr>
                    <td><strong>${escapeHtml(f.name)}</strong></td>
                    <td><span class="lang-pill">${escapeHtml(f.extension || 'txt')}</span></td>
                    <td>${escapeHtml(f.size_human)}</td>
                    <td>${escapeHtml(f.modified)}</td>
                    <td>
                        <div style="display:flex; gap:6px;">
                            <button class="glass-btn-sm" data-action="preview-file" data-arg="${escapeAttr(enc)}" title="Ver"><i class="fas fa-eye"></i></button>
                            <button class="glass-btn-sm" style="color:var(--accent-red);" data-action="delete-file" data-arg="${escapeAttr(enc)}" title="Eliminar"><i class="fas fa-trash"></i></button>
                        </div>
                    </td>
                </tr>`;
            }).join('');
        } catch (_) {}
    }

    async function previewFile(encodedName) {
        try {
            const resp = await apiFetch(`/api/files/${encodedName}`);
            if (!resp.ok) throw new Error('No se pudo abrir');
            const content = await resp.text();
            modalFilename.textContent = decodeURIComponent(encodedName);
            modalCodeBody.textContent = content;
            delete modalCodeBody.dataset.highlighted;
            if (hasHljs) hljs.highlightElement(modalCodeBody);
            codeModal.classList.add('open');
        } catch (e) {
            showToast(e.message, 'error');
        }
    }

    async function deleteFile(encodedName) {
        const name = decodeURIComponent(encodedName);
        if (!confirm(`¿Eliminar ${name}?`)) return;
        try {
            const resp = await apiFetch(`/api/files/${encodedName}`, { method: 'DELETE' });
            if (resp.ok) {
                showToast('Archivo eliminado', 'info');
                loadFilesList();
            }
        } catch (_) {
            showToast('Error eliminando archivo', 'error');
        }
    }

    modalCloseBtn?.addEventListener('click', () => codeModal.classList.remove('open'));
    codeModal?.addEventListener('click', (e) => {
        if (e.target === codeModal) codeModal.classList.remove('open');
    });
    modalCopyBtn?.addEventListener('click', () => {
        navigator.clipboard.writeText(modalCodeBody.textContent).then(() => {
            showToast('Código copiado', 'success');
        });
    });

    // ===== Vista Terminal Sandbox =====
    function runTerminalCommand(cmd) {
        const cleanCmd = (cmd || terminalCmdInput.value).trim();
        if (!cleanCmd) return;
        state.cmdHistory.push(cleanCmd);
        state.cmdHistoryIdx = state.cmdHistory.length;
        terminalCmdInput.value = '';
        openCommandConfirm(cleanCmd);
    }

    terminalRunBtn?.addEventListener('click', () => runTerminalCommand());
    terminalCmdInput?.addEventListener('keydown', (e) => {
        if (e.key === 'Enter') runTerminalCommand();
        else if (e.key === 'ArrowUp' && state.cmdHistoryIdx > 0) {
            state.cmdHistoryIdx--;
            terminalCmdInput.value = state.cmdHistory[state.cmdHistoryIdx];
        } else if (e.key === 'ArrowDown') {
            if (state.cmdHistoryIdx < state.cmdHistory.length - 1) {
                state.cmdHistoryIdx++;
                terminalCmdInput.value = state.cmdHistory[state.cmdHistoryIdx];
            } else {
                state.cmdHistoryIdx = state.cmdHistory.length;
                terminalCmdInput.value = '';
            }
        }
    });
    clearTerminalBtn?.addEventListener('click', () => {
        terminalScreen.innerHTML = '<div class="terminal-line system-msg">[Consola limpia]</div>';
    });
    cmdChips.forEach((chip) => {
        chip.addEventListener('click', () => runTerminalCommand(chip.dataset.cmd));
    });

    // ===== Configuración & Plugins =====
    async function loadConfigData() {
        try {
            const resp = await apiFetch('/api/config');
            if (!resp.ok) return;
            const data = await resp.json();
            const cfg = data.config || {};
            if (kiruHomeLabel && data.kiru_home) kiruHomeLabel.textContent = data.kiru_home;
            if (settingOutputDir && cfg.output_dir) settingOutputDir.value = cfg.output_dir;
            if (settingSandboxDir && cfg.sandbox_dir) {
                settingSandboxDir.value = cfg.sandbox_dir;
                if (terminalWorkingDir) terminalWorkingDir.textContent = cfg.sandbox_dir;
                if (headerWorkspaceLabel) headerWorkspaceLabel.textContent = cfg.sandbox_dir;
            }
            if (settingRagDir && cfg.rag_docs_dir) settingRagDir.value = cfg.rag_docs_dir;
            if (settingLlamaBin) settingLlamaBin.value = cfg.llama_server_bin || '';
            if (settingLlamaUrl) settingLlamaUrl.value = cfg.llama_url || '';
            if (settingLlamaPort && cfg.llama_port) settingLlamaPort.value = String(cfg.llama_port);
            if (settingGpuLayers && cfg.gpu_layers) settingGpuLayers.value = cfg.gpu_layers;
            if (settingCtxSize && cfg.ctx_size) settingCtxSize.value = String(cfg.ctx_size);
            applyIsolation(data.isolation);
            applySudoState(data.allow_sudo);
        } catch (_) {}
    }

    saveSettingBtns.forEach((btn) => {
        btn.addEventListener('click', async () => {
            const key = btn.dataset.key;
            const inputEl = document.getElementById(btn.dataset.input);
            const value = inputEl ? inputEl.value.trim() : '';
            try {
                const resp = await apiFetch('/api/config', {
                    method: 'POST',
                    body: JSON.stringify({ key, value }),
                });
                const data = await resp.json();
                if (!resp.ok) throw new Error(data.error || 'Error guardando ajuste');
                showToast(`Ajuste ${key} guardado`, 'success');
                if (key === 'sandbox_dir') {
                    terminalWorkingDir.textContent = value;
                    headerWorkspaceLabel.textContent = value;
                }
            } catch (e) {
                showToast(e.message, 'error');
            }
        });
    });

    testConnectionBtn?.addEventListener('click', async () => {
        testConnectionStatus.textContent = 'Verificando...';
        try {
            const resp = await apiFetch('/api/health');
            const data = await resp.json();
            applyLlmStatus(data.llm);
            testConnectionStatus.textContent = data.llm?.message || (data.ok ? 'Conectado' : 'Sin conexión');
            testConnectionStatus.style.color = data.ok ? 'var(--accent-green)' : 'var(--accent-amber)';
        } catch (e) {
            testConnectionStatus.textContent = `Error: ${e.message}`;
            testConnectionStatus.style.color = 'var(--accent-red)';
        }
    });

    async function loadPlugins() {
        try {
            const resp = await apiFetch('/api/plugins');
            if (!resp.ok) return;
            const data = await resp.json();
            state.plugins = data.plugins || [];
            renderPluginsList(data.errors || [], data.policy_lua_active);
        } catch (_) {}
    }

    reloadPluginsBtn?.addEventListener('click', async () => {
        try {
            const resp = await apiFetch('/api/plugins/reload', { method: 'POST' });
            const data = await resp.json();
            state.plugins = data.plugins || [];
            renderPluginsList(data.errors || [], data.policy_lua_active);
            showToast(data.ok ? 'Plugins recargados' : 'Recargado con advertencias', data.ok ? 'success' : 'info');
        } catch (e) {
            showToast(e.message, 'error');
        }
    });

    function renderPluginsList(errors = [], policyActive = false) {
        if (!pluginsListContainer) return;
        const parts = [];
        parts.push(`<div class="installed-model-card">
            <div class="installed-model-info">
                <strong>policy.lua</strong>
                <div class="installed-model-meta"><span class="lang-pill">Firewall personalizado</span></div>
            </div>
            <span class="iface-badge ${policyActive ? 'up' : 'down'}">${policyActive ? 'ACTIVA' : 'No presente'}</span>
        </div>`);

        state.plugins.forEach((p) => {
            parts.push(`<div class="installed-model-card">
                <div class="installed-model-info">
                    <strong>${escapeHtml(p.name)} <span style="color:var(--text-dim); font-size:11px;">v${escapeHtml(p.version)}</span></strong>
                    <div class="installed-model-meta">
                        <span class="lang-pill">${escapeHtml(p.file)}</span>
                        ${p.description ? `<span style="font-size:12px; color:var(--text-muted);">${escapeHtml(p.description)}</span>` : ''}
                    </div>
                </div>
                ${p.has_run ? `<button class="glass-btn-sm text-cyan" data-action="run-plugin" data-arg="${escapeAttr(encodeURIComponent(p.name))}"><i class="fas fa-play"></i> Ejecutar</button>` : ''}
            </div>`);
        });

        errors.forEach((err) => {
            parts.push(`<div class="terminal-line error-msg">${escapeHtml(err)}</div>`);
        });

        pluginsListContainer.innerHTML = parts.join('');
    }

    function showToast(message, type = 'info') {
        const container = document.getElementById('toast-container');
        if (!container) return;
        const toast = document.createElement('div');
        toast.className = `toast ${type}`;
        const icons = {
            success: 'fa-circle-check',
            error: 'fa-circle-xmark',
            info: 'fa-circle-info',
        };
        toast.innerHTML = `<i class="fas ${icons[type] || 'fa-info'}"></i> <span>${escapeHtml(message)}</span>`;
        container.appendChild(toast);
        setTimeout(() => {
            toast.style.opacity = '0';
            toast.style.transform = 'translateX(100%)';
            toast.style.transition = 'all 0.3s ease';
            setTimeout(() => toast.remove(), 300);
        }, 3500);
    }

    initConnection();
});
